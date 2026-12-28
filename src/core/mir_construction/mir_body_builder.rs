use std::collections::HashMap;

use crate::core::common::handle_collections::Handle;
use crate::core::common::handle_collections::handle_map::SideHandleMap;
use crate::core::mir_construction::mir::{
    BlockHandle, Instruction, InstructionHandle, MirBody, SsaValueHandle,
};
use crate::core::semantic_analysis::ast_lowering::nodes::{
    self, ExpressionHandle, LocalBindingHandle,
};
use crate::core::semantic_analysis::keys::{ConstantKey, FunctionKey};
use crate::core::semantic_analysis::type_checking::types::Ty;

/// SSA construction, following Braun et al., "Simple and Efficient Construction of Static Single
/// Assignment Form" (2013), with block parameters instead of phi nodes.
pub(crate) trait SsaConstruction<'db> {
    /// Records the type of `variable_handle`, which every later read of it needs.
    fn declare_variable(&mut self, variable_handle: LocalBindingHandle, ty: Ty<'db>);

    /// Assigns `value_handle` to `variable_handle` in the current block.
    fn write_variable(&mut self, variable_handle: LocalBindingHandle, value_handle: SsaValueHandle);

    /// Returns the value `variable_handle` has in the current block.
    fn read_variable(&mut self, variable_handle: LocalBindingHandle) -> SsaValueHandle;

    /// Records that `instruction_handle`, a jump or branch, leads into `block_handle`.
    fn declare_predecessor(
        &mut self,
        block_handle: BlockHandle,
        instruction_handle: InstructionHandle,
    );

    /// Declares that `block_handle` has no more predecessors, and completes the placeholders
    /// created while it might still have had more.
    fn seal_block(&mut self, block_handle: BlockHandle);

    fn read_variable_in_block(
        &mut self,
        variable_handle: LocalBindingHandle,
        ty: Ty<'db>,
        block_handle: BlockHandle,
    ) -> SsaValueHandle;

    fn read_variable_recursive(
        &mut self,
        variable_handle: LocalBindingHandle,
        ty: Ty<'db>,
        block_handle: BlockHandle,
    ) -> SsaValueHandle;

    fn collect_block_arguments(
        &mut self,
        variable_handle: LocalBindingHandle,
        ty: Ty<'db>,
        block_handle: BlockHandle,
    ) -> Vec<(InstructionHandle, SsaValueHandle)>;

    fn finalize_block_parameter(
        &mut self,
        block_parameter_handle: SsaValueHandle,
        block_handle: BlockHandle,
        block_args: &[(InstructionHandle, SsaValueHandle)],
    ) -> SsaValueHandle;
}

pub(crate) struct MirBodyBuilder<'db> {
    body: MirBody<'db>,
    current_block: Option<BlockHandle>,
    variable_types: HashMap<LocalBindingHandle, Ty<'db>>,
    /// The value each variable has in each block that defines or has already looked it up.
    current_values: HashMap<(LocalBindingHandle, BlockHandle), SsaValueHandle>,
    /// Block parameters created while their block was unsealed, completed by `seal_block`.
    incomplete_placeholders: HashMap<BlockHandle, Vec<(LocalBindingHandle, SsaValueHandle)>>,
    ssa_blocks: SideHandleMap<BlockHandle, SsaBlockState>,
}

#[derive(Clone, Default)] // Clone is required by `SideHandleMap::add` for resize padding
struct SsaBlockState {
    predecessors: Vec<InstructionHandle>,
    sealed: bool,
}

impl<'db> SsaConstruction<'db> for MirBodyBuilder<'db> {
    fn declare_variable(&mut self, variable_handle: LocalBindingHandle, ty: Ty<'db>) {
        self.variable_types.insert(variable_handle, ty);
    }

    fn write_variable(
        &mut self,
        variable_handle: LocalBindingHandle,
        value_handle: SsaValueHandle,
    ) {
        let block_handle = self.current_block.unwrap();
        self.current_values
            .insert((variable_handle, block_handle), value_handle);
    }

    fn read_variable(&mut self, variable_handle: LocalBindingHandle) -> SsaValueHandle {
        let ty = self.variable_types[&variable_handle];
        let block_handle = self.current_block.unwrap();
        self.read_variable_in_block(variable_handle, ty, block_handle)
    }

    fn declare_predecessor(
        &mut self,
        block_handle: BlockHandle,
        instruction_handle: InstructionHandle,
    ) {
        assert!(
            !self.ssa_blocks[block_handle].sealed,
            "cannot add a predecessor to an already-sealed block"
        );
        self.ssa_blocks[block_handle]
            .predecessors
            .push(instruction_handle);
    }

    fn seal_block(&mut self, block_handle: BlockHandle) {
        assert!(
            !self.ssa_blocks[block_handle].sealed,
            "block {block_handle:?} is already sealed"
        );

        if let Some(placeholders) = self.incomplete_placeholders.remove(&block_handle) {
            for (variable_handle, block_parameter_handle) in placeholders {
                let ty = self.body.value(block_parameter_handle).ty();
                let block_args = self.collect_block_arguments(variable_handle, ty, block_handle);
                self.finalize_block_parameter(block_parameter_handle, block_handle, &block_args);
            }
        }

        self.ssa_blocks[block_handle].sealed = true;
    }

    fn read_variable_in_block(
        &mut self,
        variable_handle: LocalBindingHandle,
        ty: Ty<'db>,
        block_handle: BlockHandle,
    ) -> SsaValueHandle {
        if let Some(&value_handle) = self.current_values.get(&(variable_handle, block_handle)) {
            return value_handle;
        }
        self.read_variable_recursive(variable_handle, ty, block_handle)
    }

    fn read_variable_recursive(
        &mut self,
        variable_handle: LocalBindingHandle,
        ty: Ty<'db>,
        block_handle: BlockHandle,
    ) -> SsaValueHandle {
        let value_handle = if !self.ssa_blocks[block_handle].sealed {
            // case 1: incomplete CFG
            let block_parameter_handle = self.body.block_mut(block_handle).append_parameter(ty);
            self.incomplete_placeholders
                .entry(block_handle)
                .or_default()
                .push((variable_handle, block_parameter_handle));
            block_parameter_handle
        } else if self.ssa_blocks[block_handle].predecessors.len() == 1 {
            // case 2: common case of one predecessor (no block parameter needed)
            let instruction_handle = self.ssa_blocks[block_handle].predecessors[0];
            let predecessor_handle = self.body.instruction(instruction_handle).containing_block();
            self.read_variable_in_block(variable_handle, ty, predecessor_handle)
        } else {
            // case 3: general case with predecessors
            let block_parameter_handle = self.body.block_mut(block_handle).append_parameter(ty);
            self.current_values
                .insert((variable_handle, block_handle), block_parameter_handle);
            let block_args = self.collect_block_arguments(variable_handle, ty, block_handle);
            self.finalize_block_parameter(block_parameter_handle, block_handle, &block_args)
        };
        self.current_values
            .insert((variable_handle, block_handle), value_handle);
        value_handle
    }

    fn collect_block_arguments(
        &mut self,
        variable_handle: LocalBindingHandle,
        ty: Ty<'db>,
        block_handle: BlockHandle,
    ) -> Vec<(InstructionHandle, SsaValueHandle)> {
        let mut block_args = Vec::new();
        let predecessor_edges = self.ssa_blocks[block_handle].predecessors.clone();

        for instruction_handle in predecessor_edges {
            let predecessor = self.body.instruction(instruction_handle).containing_block();
            let value = self.read_variable_in_block(variable_handle, ty, predecessor);
            block_args.push((instruction_handle, value));
        }

        block_args
    }

    fn finalize_block_parameter(
        &mut self,
        block_parameter_handle: SsaValueHandle,
        block_handle: BlockHandle,
        block_args: &[(InstructionHandle, SsaValueHandle)],
    ) -> SsaValueHandle {
        let mut common_value_handle: Option<SsaValueHandle> = None;

        for &(_, block_arg) in block_args {
            let resolved_block_arg = self.body.value(block_arg).resolved_handle();

            // self-reference via the cycle-breaking placeholder
            if resolved_block_arg == block_parameter_handle {
                continue;
            }

            if common_value_handle.is_none() {
                common_value_handle = Some(resolved_block_arg); // set to the first real value seen so far
                continue;
            }

            // not trivial: commit every argument and keep the block parameter
            if common_value_handle != Some(resolved_block_arg) {
                for &(instruction_handle, value) in block_args {
                    self.body
                        .instruction_mut(instruction_handle)
                        .append_block_argument(block_handle, value);
                }
                return block_parameter_handle;
            }
        }

        // trivial: converges to a common value, which always exists because every local is
        // defined before it's read
        let replacement_value = common_value_handle.unwrap();

        // remove the block parameter
        self.body
            .block_mut(block_handle)
            .remove_parameter(block_parameter_handle);

        // alias to replacement_value; stale references are fixed up later by `flush_aliases`, not now
        self.body
            .value_mut(block_parameter_handle)
            .mark_as_alias_of(replacement_value);

        replacement_value
    }
}

impl<'db> MirBodyBuilder<'db> {
    pub(crate) fn new() -> Self {
        Self {
            body: MirBody::new(),
            current_block: None,
            variable_types: HashMap::new(),
            current_values: HashMap::new(),
            incomplete_placeholders: HashMap::new(),
            ssa_blocks: SideHandleMap::new(),
        }
    }

    pub(crate) fn finish(self) -> MirBody<'db> {
        let mut body = self.body;
        body.flush_aliases();
        body
    }

    pub(crate) fn append_block_parameter(
        &mut self,
        block_handle: BlockHandle,
        ty: Ty<'db>,
    ) -> SsaValueHandle {
        self.body.block_mut(block_handle).append_parameter(ty)
    }

    pub(crate) fn create_block(&mut self) -> BlockHandle {
        let block_handle = self.body.create_block();
        assert_eq!(
            block_handle.index(),
            self.ssa_blocks.count(),
            "blocks must be tracked in the order they're allocated"
        );
        self.ssa_blocks.add(block_handle, SsaBlockState::default());
        block_handle
    }

    pub(crate) fn add_block(&mut self, block_handle: BlockHandle) {
        self.body.append_block(block_handle);
        self.current_block = Some(block_handle);
    }

    pub(crate) fn emit_binary(
        &mut self,
        operator: nodes::BinaryOperator,
        lhs_handle: SsaValueHandle,
        rhs_handle: SsaValueHandle,
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::Binary {
            operator,
            operand_handles: [lhs_handle, rhs_handle],
        };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_unary(
        &mut self,
        operator: nodes::UnaryOperator,
        operand_handle: SsaValueHandle,
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::Unary {
            operator,
            operand_handle,
        };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_integer_literal(
        &mut self,
        value: i128,
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::IntegerLiteral { value };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_boolean_literal(
        &mut self,
        value: bool,
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::BooleanLiteral { value };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_tuple(
        &mut self,
        element_handles: &[SsaValueHandle],
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::Tuple {
            element_handles: self.body.allocate_value_list(element_handles),
        };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_extract_field(
        &mut self,
        operand_handle: SsaValueHandle,
        index: u32,
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::ExtractField {
            operand_handle,
            index,
        };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_insert_field(
        &mut self,
        tuple_handle: SsaValueHandle,
        value_handle: SsaValueHandle,
        index: u32,
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::InsertField {
            operand_handles: [tuple_handle, value_handle],
            index,
        };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_constant(
        &mut self,
        constant: ConstantKey<'db>,
        result_type: Option<Ty<'db>>,
        source_handle: ExpressionHandle,
    ) -> Option<SsaValueHandle> {
        let instruction = Instruction::Constant { constant };
        let instruction_handle =
            self.add_instruction(instruction, result_type.as_slice(), source_handle);
        self.body.instruction(instruction_handle).first_result()
    }

    pub(crate) fn emit_function_address(
        &mut self,
        function: FunctionKey<'db>,
        ty: Ty<'db>,
        source_handle: ExpressionHandle,
    ) -> SsaValueHandle {
        let instruction = Instruction::FunctionAddress { function };
        let instruction_handle = self.add_instruction(instruction, &[ty], source_handle);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }

    pub(crate) fn emit_call(
        &mut self,
        function: FunctionKey<'db>,
        argument_handles: &[SsaValueHandle],
        result_type: Option<Ty<'db>>,
        source_handle: ExpressionHandle,
    ) -> Option<SsaValueHandle> {
        let instruction = Instruction::Call {
            function,
            argument_handles: self.body.allocate_value_list(argument_handles),
        };
        let instruction_handle =
            self.add_instruction(instruction, result_type.as_slice(), source_handle);
        self.body.instruction(instruction_handle).first_result()
    }

    pub(crate) fn emit_indirect_call(
        &mut self,
        callee_and_argument_handles: &[SsaValueHandle],
        result_type: Option<Ty<'db>>,
        source_handle: ExpressionHandle,
    ) -> Option<SsaValueHandle> {
        let instruction = Instruction::IndirectCall {
            callee_and_argument_handles: self.body.allocate_value_list(callee_and_argument_handles),
        };
        let instruction_handle =
            self.add_instruction(instruction, result_type.as_slice(), source_handle);
        self.body.instruction(instruction_handle).first_result()
    }

    pub(crate) fn emit_jump(
        &mut self,
        destination_handle: BlockHandle,
        block_argument_handles: &[SsaValueHandle],
        source_handle: ExpressionHandle,
    ) {
        let instruction = Instruction::Jump {
            destination_handle,
            block_argument_handles: self.body.allocate_value_list(block_argument_handles),
        };
        let instruction_handle = self.add_instruction(instruction, &[], source_handle);
        self.declare_predecessor(destination_handle, instruction_handle);
    }

    pub(crate) fn emit_conditional_branch(
        &mut self,
        operand_handle: SsaValueHandle,
        true_block_handle: BlockHandle,
        true_block_argument_handles: &[SsaValueHandle],
        false_block_handle: BlockHandle,
        false_block_argument_handles: &[SsaValueHandle],
        source_handle: ExpressionHandle,
    ) {
        let instruction = Instruction::ConditionalBranch {
            operand_handle,
            true_block_handle,
            true_block_argument_handles: self.body.allocate_value_list(true_block_argument_handles),
            false_block_handle,
            false_block_argument_handles: self
                .body
                .allocate_value_list(false_block_argument_handles),
        };
        let instruction_handle = self.add_instruction(instruction, &[], source_handle);
        self.declare_predecessor(true_block_handle, instruction_handle);
        self.declare_predecessor(false_block_handle, instruction_handle);
    }

    pub(crate) fn emit_return(
        &mut self,
        output_handles: &[SsaValueHandle],
        source_handle: ExpressionHandle,
    ) {
        let instruction = Instruction::Return {
            output_handles: self.body.allocate_value_list(output_handles),
        };
        self.add_instruction(instruction, &[], source_handle);
    }

    pub(crate) fn emit_unreachable(&mut self, source_handle: ExpressionHandle) {
        self.add_instruction(Instruction::Unreachable, &[], source_handle);
    }

    fn add_instruction(
        &mut self,
        instruction: Instruction<'db>,
        result_types: &[Ty<'db>],
        source_handle: ExpressionHandle,
    ) -> InstructionHandle {
        let Some(block_handle) = self.current_block else {
            panic!("cannot add an instruction before adding a block");
        };
        assert!(
            !self.body.block(block_handle).is_terminated(),
            "cannot append to a block that already ends in a terminator"
        );
        self.body.block_mut(block_handle).append_instruction(
            instruction,
            result_types,
            source_handle,
        )
    }
}
