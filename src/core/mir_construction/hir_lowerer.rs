use crate::core::mir_construction::mir::{BlockHandle, MirBody, SsaValueHandle};
use crate::core::mir_construction::mir_body_builder::{MirBodyBuilder, SsaConstruction};
use crate::core::semantic_analysis::ast_lowering::nodes::{
    self, ExpressionHandle, StatementHandle,
};
use crate::core::semantic_analysis::name_resolution::resolver::Resolution;
use crate::core::semantic_analysis::type_checking::type_checker::BodySemantics;
use crate::core::semantic_analysis::type_checking::types::{Ty, TyKind};

pub(crate) struct HirLowerer<'a, 'db> {
    db: &'db dyn crate::Db,
    hir: &'a nodes::Body<'db>,
    semantics: &'a BodySemantics<'db>,
    builder: MirBodyBuilder<'db>,
    loop_frames: Vec<LoopFrame>,
}

struct LoopFrame {
    /// the block `continue` jumps to
    header_handle: BlockHandle,
    /// the block `break` jumps to. Also carries the break value as a block parameter.
    exit_handle: BlockHandle,
    /// whether any `break` jumps to the exit block. If none does, the exit block is never
    /// added, and the loop produces no value.
    exit_is_reachable: bool,
}

/// The value an expression lowered to, or `None` if it's zero-sized.
type Lowered = Result<Option<SsaValueHandle>, Diverged>;

/// Control flow ended while lowering an expression, so the code after it never runs.
struct Diverged;

impl<'a, 'db> HirLowerer<'a, 'db> {
    pub(crate) fn new(
        db: &'db dyn crate::Db,
        hir: &'a nodes::Body<'db>,
        semantics: &'a BodySemantics<'db>,
    ) -> Self {
        Self {
            db,
            hir,
            semantics,
            builder: MirBodyBuilder::new(),
            loop_frames: Vec::new(),
        }
    }

    pub(crate) fn lower(mut self) -> MirBody<'db> {
        let entry_block_handle = self.builder.create_block();
        self.builder.add_block(entry_block_handle);
        self.builder.seal_block(entry_block_handle);

        for &parameter_handle in self.hir.parameters() {
            let ty = self.semantics.local_binding_type(parameter_handle);
            if ty.is_zero_sized(self.db) {
                continue;
            }
            self.builder.declare_variable(parameter_handle, ty);
            let block_parameter_handle =
                self.builder.append_block_parameter(entry_block_handle, ty);
            self.builder
                .write_variable(parameter_handle, block_parameter_handle);
        }

        if let Ok(tail_ssa_handle) = self.lower_expression(self.hir.root()) {
            self.builder
                .emit_return(tail_ssa_handle.as_slice(), self.hir.root());
        }

        self.builder.finish()
    }

    fn lower_statement(&mut self, statement_handle: StatementHandle) -> Result<(), Diverged> {
        match self.hir.store().statement(statement_handle) {
            nodes::Statement::Expression {
                expression_handle, ..
            } => {
                self.lower_expression(*expression_handle)?;
            }
            nodes::Statement::Let {
                name_handle,
                initializer_handle,
                ..
            } => {
                let ty = self.semantics.local_binding_type(*name_handle);
                self.builder.declare_variable(*name_handle, ty);
                let initializer_ssa_handle = self.lower_expression(*initializer_handle)?;
                if let Some(initializer_ssa_handle) = initializer_ssa_handle {
                    self.builder
                        .write_variable(*name_handle, initializer_ssa_handle); // from here on, the name stands for the initializer's value
                }
            }
            nodes::Statement::Definition => {
                // nested definitions are lowered as separate MIR bodies
            }
        }
        Ok(())
    }

    fn lower_expression(&mut self, expression_handle: ExpressionHandle) -> Lowered {
        let ty = self.semantics.expression_type(expression_handle);
        match self.hir.store().expression(expression_handle) {
            nodes::Expression::Error => {
                unreachable!("MIR is only built for bodies without errors")
            }
            nodes::Expression::Tuple { element_run } => self.lower_tuple(
                expression_handle,
                self.hir.store().expression_handles(*element_run),
                ty,
            ),
            nodes::Expression::Field {
                receiver_handle,
                name,
            } => self.lower_field(
                expression_handle,
                *receiver_handle,
                name.unwrap().as_tuple_index(self.db).unwrap(),
                ty,
            ),
            nodes::Expression::Boolean(value) => Ok(Some(self.builder.emit_boolean_literal(
                *value,
                ty,
                expression_handle,
            ))),
            nodes::Expression::Integer { magnitude } => Ok(Some(
                self.builder
                    .emit_integer_literal(magnitude.unwrap(), ty, expression_handle),
            )),
            nodes::Expression::UnaryOperation {
                operator,
                operand_handle,
            } => self.lower_unary_operation(expression_handle, *operator, *operand_handle, ty),
            nodes::Expression::BinaryOperation {
                lhs_handle,
                operator,
                rhs_handle,
            } => {
                let operator = operator.unwrap();
                self.lower_binary_operation(
                    expression_handle,
                    operator,
                    *lhs_handle,
                    *rhs_handle,
                    ty,
                )
            }
            nodes::Expression::Path(_) => self.lower_path(expression_handle, ty),
            nodes::Expression::Assignment {
                target_handle,
                value_handle,
            } => self.lower_assign(expression_handle, *target_handle, *value_handle),
            nodes::Expression::Return { value_handle } => {
                self.lower_return(expression_handle, *value_handle)
            }
            nodes::Expression::Call {
                callee_handle,
                argument_run,
            } => self.lower_call(
                expression_handle,
                *callee_handle,
                self.hir.store().expression_handles(*argument_run),
                ty,
            ),
            nodes::Expression::Block {
                statement_run,
                tail_handle,
                ..
            } => self.lower_block(
                self.hir.store().statement_handles(*statement_run),
                *tail_handle,
            ),
            nodes::Expression::If {
                condition_handle,
                then_branch_handle,
                else_branch_handle,
            } => self.lower_if_expression(
                expression_handle,
                *condition_handle,
                *then_branch_handle,
                *else_branch_handle,
                ty,
            ),
            nodes::Expression::Loop { body_handle, .. } => {
                self.lower_loop(expression_handle, *body_handle, ty)
            }
            nodes::Expression::Break { value_handle } => {
                self.lower_break(expression_handle, *value_handle)
            }
            nodes::Expression::Continue => self.lower_continue(expression_handle),
        }
    }

    fn lower_optional_expression(
        &mut self,
        expression_handle: Option<ExpressionHandle>,
    ) -> Lowered {
        match expression_handle {
            Some(expression_handle) => self.lower_expression(expression_handle),
            None => Ok(None),
        }
    }

    fn lower_tuple(
        &mut self,
        expression_handle: ExpressionHandle,
        element_handles: &[ExpressionHandle],
        ty: Ty<'db>,
    ) -> Lowered {
        let mut element_ssa_handles = Vec::with_capacity(element_handles.len());
        for &element_handle in element_handles {
            element_ssa_handles.extend(self.lower_expression(element_handle)?);
        }
        if ty.is_zero_sized(self.db) {
            return Ok(None);
        }
        Ok(Some(self.builder.emit_tuple(
            &element_ssa_handles,
            ty,
            expression_handle,
        )))
    }

    fn lower_field(
        &mut self,
        expression_handle: ExpressionHandle,
        receiver_handle: ExpressionHandle,
        index: u32,
        ty: Ty<'db>,
    ) -> Lowered {
        let receiver_ssa_handle = self.lower_expression(receiver_handle)?;
        if ty.is_zero_sized(self.db) {
            return Ok(None);
        }
        Ok(Some(self.builder.emit_extract_field(
            receiver_ssa_handle.unwrap(),
            index,
            ty,
            expression_handle,
        )))
    }

    fn lower_unary_operation(
        &mut self,
        expression_handle: ExpressionHandle,
        operator: nodes::UnaryOperator,
        operand_handle: ExpressionHandle,
        ty: Ty<'db>,
    ) -> Lowered {
        let operand_ssa_handle = self.lower_expression(operand_handle)?.unwrap();
        Ok(Some(self.builder.emit_unary(
            operator,
            operand_ssa_handle,
            ty,
            expression_handle,
        )))
    }

    fn lower_binary_operation(
        &mut self,
        expression_handle: ExpressionHandle,
        operator: nodes::BinaryOperator,
        lhs_handle: ExpressionHandle,
        rhs_handle: ExpressionHandle,
        ty: Ty<'db>,
    ) -> Lowered {
        match operator {
            nodes::BinaryOperator::And | nodes::BinaryOperator::Or => self
                .lower_short_circuiting_expression(
                    expression_handle,
                    operator,
                    lhs_handle,
                    rhs_handle,
                    ty,
                ),
            _ => {
                let lhs_ssa_handle = self.lower_expression(lhs_handle)?;
                let rhs_ssa_handle = self.lower_expression(rhs_handle)?;
                match (lhs_ssa_handle, rhs_ssa_handle) {
                    (Some(lhs_ssa_handle), Some(rhs_ssa_handle)) => {
                        Ok(Some(self.builder.emit_binary(
                            operator,
                            lhs_ssa_handle,
                            rhs_ssa_handle,
                            ty,
                            expression_handle,
                        )))
                    }
                    // both operands are zero-sized, so they're always equal, and the operators that
                    // accept equality are true
                    (None, None) => {
                        let value = matches!(
                            operator,
                            nodes::BinaryOperator::Eq
                                | nodes::BinaryOperator::Le
                                | nodes::BinaryOperator::Ge
                        );
                        Ok(Some(self.builder.emit_boolean_literal(
                            value,
                            ty,
                            expression_handle,
                        )))
                    }
                    _ => unreachable!(
                        "semantic analysis already rejects operands of different types"
                    ),
                }
            }
        }
    }

    fn lower_path(&mut self, expression_handle: ExpressionHandle, ty: Ty<'db>) -> Lowered {
        match self.semantics.path_resolution(expression_handle).unwrap() {
            Resolution::Local(binding_handle) => {
                if ty.is_zero_sized(self.db) {
                    return Ok(None);
                }
                Ok(Some(self.builder.read_variable(binding_handle)))
            }
            Resolution::Constant(constant) => {
                if ty.is_zero_sized(self.db) {
                    return Ok(None);
                }
                Ok(Some(self.builder.emit_constant(
                    constant,
                    ty,
                    expression_handle,
                )))
            }
            Resolution::Function(function) => Ok(Some(self.builder.emit_function_address(
                function,
                ty,
                expression_handle,
            ))),
            Resolution::Module(_) => {
                unreachable!("semantic analysis already rejects modules used as values")
            }
            Resolution::Error => {
                unreachable!("semantic analysis already rejects paths through a failed import")
            }
        }
    }

    fn lower_assign(
        &mut self,
        expression_handle: ExpressionHandle,
        target_handle: ExpressionHandle,
        value_handle: ExpressionHandle,
    ) -> Lowered {
        let mut indices = Vec::new();
        let mut base_handle = target_handle;
        while let nodes::Expression::Field {
            receiver_handle,
            name,
        } = self.hir.store().expression(base_handle)
        {
            indices.push(name.unwrap().as_tuple_index(self.db).unwrap());
            base_handle = *receiver_handle;
        }
        indices.reverse();

        let Some(Resolution::Local(binding_handle)) = self.semantics.path_resolution(base_handle)
        else {
            unreachable!(
                "semantic analysis already rejects assignments whose target isn't a local binding"
            );
        };
        let Some(value_ssa_handle) = self.lower_expression(value_handle)? else {
            return Ok(None);
        };

        let base_ty = self.semantics.expression_type(base_handle);
        let base_ssa_handle = self.builder.read_variable(binding_handle);
        let new_base_ssa_handle = self.insert_field(
            expression_handle,
            base_ssa_handle,
            base_ty,
            &indices,
            value_ssa_handle,
        );
        self.builder
            .write_variable(binding_handle, new_base_ssa_handle);
        Ok(None)
    }

    fn insert_field(
        &mut self,
        expression_handle: ExpressionHandle,
        tuple_ssa_handle: SsaValueHandle,
        tuple_ty: Ty<'db>,
        indices: &[u32],
        value_ssa_handle: SsaValueHandle,
    ) -> SsaValueHandle {
        let Some((&index, rest)) = indices.split_first() else {
            return value_ssa_handle;
        };
        let TyKind::Tuple(elements) = tuple_ty.kind(self.db) else {
            unreachable!("semantic analysis already rejects fields of non-tuples");
        };
        let element_ty = elements[index as usize];
        let element_ssa_handle = if rest.is_empty() {
            value_ssa_handle
        } else {
            let element_ssa_handle = self.builder.emit_extract_field(
                tuple_ssa_handle,
                index,
                element_ty,
                expression_handle,
            );
            self.insert_field(
                expression_handle,
                element_ssa_handle,
                element_ty,
                rest,
                value_ssa_handle,
            )
        };
        self.builder.emit_insert_field(
            tuple_ssa_handle,
            element_ssa_handle,
            index,
            tuple_ty,
            expression_handle,
        )
    }

    fn lower_return(
        &mut self,
        expression_handle: ExpressionHandle,
        value_handle: Option<ExpressionHandle>,
    ) -> Lowered {
        let value_ssa_handle = self.lower_optional_expression(value_handle)?;
        self.builder
            .emit_return(value_ssa_handle.as_slice(), expression_handle);
        Err(Diverged)
    }

    fn lower_call(
        &mut self,
        expression_handle: ExpressionHandle,
        callee_handle: ExpressionHandle,
        argument_handles: &[ExpressionHandle],
        ty: Ty<'db>,
    ) -> Lowered {
        let function = match self.hir.store().expression(callee_handle) {
            nodes::Expression::Path(_) => {
                match self.semantics.path_resolution(callee_handle).unwrap() {
                    Resolution::Function(function) => Some(function),
                    Resolution::Local(_)
                    | Resolution::Constant(_)
                    | Resolution::Module(_)
                    | Resolution::Error => None,
                }
            }
            _ => None,
        };

        let mut operand_ssa_handles = Vec::new();
        if function.is_none() {
            operand_ssa_handles.push(self.lower_expression(callee_handle)?.unwrap());
        }
        for &argument_handle in argument_handles {
            operand_ssa_handles.extend(self.lower_expression(argument_handle)?);
        }

        let result_type = if ty.is_zero_sized(self.db) || ty.is_bottom(self.db) {
            None
        } else {
            Some(ty)
        };
        let result_handle = match function {
            Some(function) => self.builder.emit_call(
                function,
                &operand_ssa_handles,
                result_type,
                expression_handle,
            ),
            None => self.builder.emit_call_indirect(
                &operand_ssa_handles,
                result_type,
                expression_handle,
            ),
        };

        if ty.is_bottom(self.db) {
            self.builder.emit_unreachable(expression_handle);
            return Err(Diverged);
        }

        Ok(result_handle)
    }

    fn lower_block(
        &mut self,
        statement_handles: &[StatementHandle],
        tail_handle: Option<ExpressionHandle>,
    ) -> Lowered {
        for &statement_handle in statement_handles {
            self.lower_statement(statement_handle)?;
        }
        self.lower_optional_expression(tail_handle)
    }

    // If with else:
    //             [condition block]
    //     cond. branch /        \
    //                 /          \
    //         [then block]   [else block]
    //             \               /
    //         jump \             / jump
    //             [merge block]
    //
    // If without else:
    //                 [condition block]
    //        cond. branch /        \
    //                    /          \
    //           [then block]        /  cond. branch
    //                \             /
    //            jump \           /
    //                 [merge block]
    fn lower_if_expression(
        &mut self,
        expression_handle: ExpressionHandle,
        condition_handle: ExpressionHandle,
        then_branch_handle: ExpressionHandle,
        else_branch_handle: Option<ExpressionHandle>,
        ty: Ty<'db>,
    ) -> Lowered {
        let condition_ssa_handle = self.lower_expression(condition_handle)?.unwrap();

        let produces_value = !ty.is_zero_sized(self.db) && !ty.is_bottom(self.db);

        let then_block_handle = self.builder.create_block();
        let else_block_handle = else_branch_handle.map(|_| self.builder.create_block());
        let merge_block_handle = self.builder.create_block();

        let block_parameter_handle =
            produces_value.then(|| self.builder.append_block_parameter(merge_block_handle, ty));

        self.builder.emit_conditional_branch(
            condition_ssa_handle,
            then_block_handle,
            &[],
            else_block_handle.unwrap_or(merge_block_handle),
            &[],
            expression_handle,
        );

        self.builder.add_block(then_block_handle);
        self.builder.seal_block(then_block_handle);

        let mut merge_has_predecessor = false;
        if let Ok(then_ssa_handle) = self.lower_expression(then_branch_handle) {
            let block_argument_handles = match then_ssa_handle {
                Some(then_ssa_handle) if produces_value => vec![then_ssa_handle],
                _ => vec![],
            };
            self.builder.emit_jump(
                merge_block_handle,
                &block_argument_handles,
                expression_handle,
            );
            merge_has_predecessor = true;
        }

        if let (Some(else_block_handle), Some(else_branch_handle)) =
            (else_block_handle, else_branch_handle)
        {
            self.builder.add_block(else_block_handle);
            self.builder.seal_block(else_block_handle);

            if let Ok(else_ssa_handle) = self.lower_expression(else_branch_handle) {
                match else_ssa_handle {
                    Some(else_ssa_handle) if produces_value => self.builder.emit_jump(
                        merge_block_handle,
                        &[else_ssa_handle],
                        expression_handle,
                    ),
                    _ => self
                        .builder
                        .emit_jump(merge_block_handle, &[], expression_handle),
                };
                merge_has_predecessor = true;
            }
        } else {
            merge_has_predecessor = true;
        }

        // both branches diverged
        if !merge_has_predecessor {
            return Err(Diverged);
        }

        self.builder.add_block(merge_block_handle);
        self.builder.seal_block(merge_block_handle);

        Ok(block_parameter_handle)
    }

    //             [lhs block]
    // cond. branch /        \
    //             /          \
    //      [rhs block]       /  cond. branch
    //           \           /
    //       jump \         /
    //           [merge block]
    fn lower_short_circuiting_expression(
        &mut self,
        expression_handle: ExpressionHandle,
        operator: nodes::BinaryOperator,
        lhs_handle: ExpressionHandle,
        rhs_handle: ExpressionHandle,
        ty: Ty<'db>,
    ) -> Lowered {
        let lhs_ssa_handle = self.lower_expression(lhs_handle)?.unwrap();

        let rhs_block_handle = self.builder.create_block();
        let merge_block_handle = self.builder.create_block();

        let block_parameter_handle = self.builder.append_block_parameter(merge_block_handle, ty);

        match operator {
            // `lhs and rhs` desugars to `if lhs { rhs } else { lhs }`
            nodes::BinaryOperator::And => self.builder.emit_conditional_branch(
                lhs_ssa_handle,
                rhs_block_handle,
                &[],
                merge_block_handle,
                &[lhs_ssa_handle],
                expression_handle,
            ),
            // `lhs or rhs` desugars to `if lhs { lhs } else { rhs }`
            nodes::BinaryOperator::Or => self.builder.emit_conditional_branch(
                lhs_ssa_handle,
                merge_block_handle,
                &[lhs_ssa_handle],
                rhs_block_handle,
                &[],
                expression_handle,
            ),
            _ => unreachable!("short-circuit expressions can only contain `and` or `or` operators"),
        };

        self.builder.add_block(rhs_block_handle);
        self.builder.seal_block(rhs_block_handle);

        if let Ok(rhs_ssa_handle) = self.lower_expression(rhs_handle) {
            let rhs_ssa_handle = rhs_ssa_handle.unwrap();
            self.builder
                .emit_jump(merge_block_handle, &[rhs_ssa_handle], expression_handle);
        }

        self.builder.add_block(merge_block_handle);
        self.builder.seal_block(merge_block_handle);

        Ok(Some(block_parameter_handle))
    }

    // [pre-loop block]
    //                |
    //              jump
    //                v
    //         [body block] <---------+
    //           |          \         |
    //      (break; N times)  \    back-edge
    //           |              \     |
    //           v                +---+
    //      [exit block]
    fn lower_loop(
        &mut self,
        expression_handle: ExpressionHandle,
        body_handle: ExpressionHandle,
        ty: Ty<'db>,
    ) -> Lowered {
        let body_block_handle = self.builder.create_block();
        let exit_block_handle = self.builder.create_block();

        // jump into the body from the preceding block, then switch into the body itself
        // must happen in this order, since emitting the jump moves nothing, so emitting it
        // after switching would append it as body_block_handle's own first instruction (a
        // self-jump) instead of the preceding block's terminator
        self.builder
            .emit_jump(body_block_handle, &[], expression_handle);
        self.builder.add_block(body_block_handle);

        // do NOT seal body_block_handle here, as the back-edge hasn't been emitted yet

        let produces_value = !ty.is_zero_sized(self.db) && !ty.is_bottom(self.db);

        let result_parameter_handle =
            produces_value.then(|| self.builder.append_block_parameter(exit_block_handle, ty));

        self.loop_frames.push(LoopFrame {
            header_handle: body_block_handle,
            exit_handle: exit_block_handle,
            exit_is_reachable: false, // only a `break` can make exit reachable
        });

        // back-edge (only if the body doesn't diverge, e.g. by ending in a `return`)
        if self.lower_expression(body_handle).is_ok() {
            self.builder
                .emit_jump(body_block_handle, &[], expression_handle);
        }

        self.builder.seal_block(body_block_handle);

        let frame = self.loop_frames.pop().unwrap();

        if !frame.exit_is_reachable {
            return Err(Diverged);
        }

        self.builder.add_block(exit_block_handle);
        self.builder.seal_block(exit_block_handle);

        Ok(result_parameter_handle)
    }

    fn lower_break(
        &mut self,
        expression_handle: ExpressionHandle,
        value_handle: Option<ExpressionHandle>,
    ) -> Lowered {
        let value_ssa_handle = self.lower_optional_expression(value_handle)?;

        let frame = self.loop_frames.last_mut().unwrap();
        let exit_handle = frame.exit_handle;
        frame.exit_is_reachable = true;

        self.builder
            .emit_jump(exit_handle, value_ssa_handle.as_slice(), expression_handle);

        Err(Diverged)
    }

    fn lower_continue(&mut self, expression_handle: ExpressionHandle) -> Lowered {
        let header_handle = self.loop_frames.last().unwrap().header_handle;

        self.builder
            .emit_jump(header_handle, &[], expression_handle);

        Err(Diverged)
    }
}
