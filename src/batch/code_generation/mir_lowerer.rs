use std::collections::HashMap;

use inkwell::basic_block::BasicBlock;
use inkwell::builder::{Builder, BuilderError};
use inkwell::context::Context;
use inkwell::intrinsics::Intrinsic;
use inkwell::module::Module;
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, FunctionType};
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue, IntValue, PhiValue};
use inkwell::{AddressSpace, IntPredicate};

use crate::core::mir_construction::mir::{
    BlockHandle, InstructionHandle, InstructionRef, MirBody, SsaValueHandle,
};
use crate::core::mir_construction::{mir_body_of, mir_signature_of};
use crate::core::module_map::ModuleMap;
use crate::core::semantic_analysis;
use crate::core::semantic_analysis::ast_lowering::nodes::{BinaryOperator, UnaryOperator};
use crate::core::semantic_analysis::keys::FunctionKey;
use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
use crate::core::semantic_analysis::type_checking::types::{
    SignedIntTy, Ty, TyKind, UnsignedIntTy,
};
use crate::core::source_file_key::SourceFileKey;

/// Lowers the MIR of a whole program, i.e., the root file and every file it imports, into one LLVM
/// module.
pub(crate) struct MirLowerer<'ctx, 'db> {
    db: &'db dyn crate::Db,
    context: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    functions: HashMap<Definition<'db>, FunctionValue<'ctx>>,

    // these are about the definition being lowered
    blocks: HashMap<BlockHandle, BasicBlock<'ctx>>,
    /// the phi nodes at the top of each block, one per block parameter
    phi_nodes: HashMap<BlockHandle, Vec<PhiValue<'ctx>>>,
    values: HashMap<SsaValueHandle, BasicValueEnum<'ctx>>,
}

impl<'ctx, 'db> MirLowerer<'ctx, 'db> {
    pub(crate) fn new(db: &'db dyn crate::Db, context: &'ctx Context, module_name: &str) -> Self {
        Self {
            db,
            context,
            module: context.create_module(module_name),
            builder: context.create_builder(),
            functions: HashMap::new(),
            blocks: HashMap::new(),
            phi_nodes: HashMap::new(),
            values: HashMap::new(),
        }
    }

    /// Lowers `files`, which are the root file and every file it imports, directly or not.
    pub(crate) fn lower(mut self, files: &[SourceFileKey]) -> Module<'ctx> {
        let definitions: Vec<Definition> = files
            .iter()
            .flat_map(|&file| semantic_analysis::all_definitions_of(self.db, file))
            .collect();

        // declare every function first, so calls can target later functions
        for &definition in &definitions {
            self.declare_definition(definition);
        }
        for &definition in &definitions {
            self.lower_definition(definition);
        }
        self.generate_entry_point();

        self.module
    }

    /// Adds a definition's function to the module, without a body.
    fn declare_definition(&mut self, definition: Definition<'db>) {
        let name = self.qualified_name(definition);
        let signature = mir_signature_of(self.db, definition);
        let function_type =
            self.lower_function_type(signature.parameter_types(), signature.return_type());
        let function = self.module.add_function(&name, function_type, None);
        self.functions.insert(definition, function);
    }

    /// Returns a definition's name, prefixed with its module's path and the names of the
    /// definitions it's nested in (e.g., `shapes.circle.area.helper`), so that definitions from
    /// different places don't share a name, and none is called `main`, which is the entry point's
    /// name.
    fn qualified_name(&self, definition: Definition<'db>) -> String {
        let name = definition.name(self.db).text(self.db);
        if let Some(block_key) = definition.source(self.db).block() {
            let owner_name = self.qualified_name(block_key.owner(self.db));
            format!("{owner_name}.{name}")
        } else {
            let modules = ModuleMap::try_get(self.db).unwrap();
            let module_path = modules.path(self.db, definition.file(self.db)).unwrap();
            format!("{}.{}", module_path.segments().join("."), name)
        }
    }

    /// Generates the function that the operating system starts. It calls the root file's `main`,
    /// and returns the program's exit code, which is `main`'s result, or 0 if it returns `()`.
    fn generate_entry_point(&self) {
        let Some(main) = semantic_analysis::main_function_of(self.db) else {
            return;
        };
        let main = Definition::Function(main);

        let i32_type = self.context.i32_type();
        let entry_point = self
            .module
            .add_function("main", i32_type.fn_type(&[], false), None);
        let entry_block = self.context.append_basic_block(entry_point, "entry");
        self.builder.position_at_end(entry_block);

        let call = self
            .builder
            .build_call(self.functions[&main], &[], "exit_code")
            .unwrap();
        // semantic analysis only lets `main` return an `I32` or nothing
        let exit_code = match call.try_as_basic_value().basic() {
            Some(exit_code) => exit_code.into_int_value(),
            None => i32_type.const_zero(),
        };

        self.builder.build_return(Some(&exit_code)).unwrap();
    }

    fn lower_definition(&mut self, definition: Definition<'db>) {
        let Ok(mir) = mir_body_of(self.db, definition) else {
            unreachable!("code generation only runs on error-free programs");
        };
        let function = self.functions[&definition];

        // block and value handles restart at 0 in every body
        self.blocks.clear();
        self.phi_nodes.clear();
        self.values.clear();

        // the entry block's parameters are the function's parameters
        let parameter_handles = mir.block(mir.entry_block_handle()).parameters();
        for (&parameter_handle, parameter) in
            parameter_handles.iter().zip(function.get_param_iter())
        {
            self.values.insert(parameter_handle, parameter);
        }

        // create every block first, so jumps can target later blocks
        for &block_handle in mir.block_handles() {
            let block = self
                .context
                .append_basic_block(function, &block_handle.name());
            self.blocks.insert(block_handle, block);
            if block_handle != mir.entry_block_handle() {
                self.create_phi_nodes(mir, block_handle);
            }
        }

        for &block_handle in mir.block_handles() {
            self.builder.position_at_end(self.blocks[&block_handle]);
            for &instruction_handle in mir.block(block_handle).instructions() {
                self.lower_instruction(mir, instruction_handle);
            }
        }
    }

    fn lower_instruction(&mut self, mir: &MirBody<'db>, instruction_handle: InstructionHandle) {
        let instruction = mir.instruction(instruction_handle);
        match instruction.kind() {
            InstructionRef::IntegerLiteral { value } => {
                self.lower_integer_literal(mir, instruction.first_result().unwrap(), value);
            }
            InstructionRef::BooleanLiteral { value } => {
                self.lower_boolean_literal(instruction.first_result().unwrap(), value);
            }
            InstructionRef::Unary {
                operator,
                operand_handle,
            } => self.lower_unary(
                mir,
                instruction.first_result().unwrap(),
                operator,
                operand_handle,
            ),
            InstructionRef::Binary {
                operator,
                operand_handles: [lhs_handle, rhs_handle],
            } => self.lower_binary(
                mir,
                instruction.first_result().unwrap(),
                operator,
                lhs_handle,
                rhs_handle,
            ),
            InstructionRef::Tuple { element_handles } => {
                self.lower_tuple(mir, instruction.first_result().unwrap(), element_handles);
            }
            InstructionRef::ExtractField {
                operand_handle,
                index,
            } => self.lower_extract_field(
                mir,
                instruction.first_result().unwrap(),
                operand_handle,
                index,
            ),
            InstructionRef::InsertField {
                operand_handles: [tuple_handle, value_handle],
                index,
            } => self.lower_insert_field(
                mir,
                instruction.first_result().unwrap(),
                tuple_handle,
                value_handle,
                index,
            ),
            // a constant is a function with no parameters, so using one calls it
            InstructionRef::Constant { constant } => self.lower_call(
                instruction.first_result(),
                Definition::Constant(constant),
                &[],
            ),
            InstructionRef::Call {
                function,
                argument_handles,
            } => self.lower_call(
                instruction.first_result(),
                Definition::Function(function),
                argument_handles,
            ),
            InstructionRef::FunctionAddress { function } => {
                self.lower_function_address(instruction.first_result().unwrap(), function);
            }
            InstructionRef::IndirectCall {
                callee_and_argument_handles: [callee_handle, argument_handles @ ..],
            } => self.lower_indirect_call(
                mir,
                instruction.first_result(),
                *callee_handle,
                argument_handles,
            ),
            InstructionRef::Jump {
                destination_handle,
                block_argument_handles,
            } => self.lower_jump(destination_handle, block_argument_handles),
            InstructionRef::ConditionalBranch {
                operand_handle,
                true_block_handle,
                true_block_argument_handles,
                false_block_handle,
                false_block_argument_handles,
            } => self.lower_conditional_branch(
                operand_handle,
                true_block_handle,
                true_block_argument_handles,
                false_block_handle,
                false_block_argument_handles,
            ),
            InstructionRef::Unreachable => {
                self.builder.build_unreachable().unwrap();
            }
            InstructionRef::Return { output_handles } => {
                self.lower_return(output_handles.first().copied());
            }
            InstructionRef::IndirectCall {
                callee_and_argument_handles: [],
            } => unreachable!("an indirect call's first operand is always its callee"),
        }
    }

    fn lower_integer_literal(
        &mut self,
        mir: &MirBody<'db>,
        result_handle: SsaValueHandle,
        value: i128,
    ) {
        let llvm_type = self.lower_type(mir.value(result_handle).ty());
        // `as u64` keeps a negative number's bits, but not its sign, so the second argument tells
        // LLVM to read them as a signed number
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let constant = llvm_type.into_int_type().const_int(value as u64, value < 0);
        self.values.insert(result_handle, constant.into());
    }

    fn lower_boolean_literal(&mut self, result_handle: SsaValueHandle, value: bool) {
        let constant = self.context.bool_type().const_int(u64::from(value), false);
        self.values.insert(result_handle, constant.into());
    }

    fn lower_unary(
        &mut self,
        mir: &MirBody<'db>,
        result_handle: SsaValueHandle,
        operator: UnaryOperator,
        operand_handle: SsaValueHandle,
    ) {
        let operand = self.values[&operand_handle].into_int_value();
        let result = match operator {
            // Lower `-x` as `0 - x`, and trap if `-x` doesn't fit into `x`'s type. For example, if
            // `x` is an `I8` holding -128, `-x` would be 128, but the largest `I8` is 127.
            UnaryOperator::Negation => self.lower_checked_arithmetic(
                BinaryOperator::Sub,
                mir.value(operand_handle).ty(),
                operand.get_type().const_zero(),
                operand,
            ),
            UnaryOperator::Not => self.builder.build_not(operand, "not"),
        }
        .unwrap();
        self.values.insert(result_handle, result.into());
    }

    fn lower_binary(
        &mut self,
        mir: &MirBody<'db>,
        result_handle: SsaValueHandle,
        operator: BinaryOperator,
        lhs_handle: SsaValueHandle,
        rhs_handle: SsaValueHandle,
    ) {
        let operand_ty = mir.value(lhs_handle).ty(); // can also be rhs_handle
        let lhs = self.values[&lhs_handle].into_int_value();
        let rhs = self.values[&rhs_handle].into_int_value();
        let result = match operator {
            BinaryOperator::Add | BinaryOperator::Sub | BinaryOperator::Mul => {
                self.lower_checked_arithmetic(operator, operand_ty, lhs, rhs)
            }
            BinaryOperator::Div | BinaryOperator::Mod => {
                self.lower_division(operator, operand_ty, lhs, rhs)
            }
            BinaryOperator::Lt
            | BinaryOperator::Gt
            | BinaryOperator::Le
            | BinaryOperator::Ge
            | BinaryOperator::Eq
            | BinaryOperator::Ne => self.lower_comparison(operator, operand_ty, lhs, rhs),
            BinaryOperator::And | BinaryOperator::Or => {
                unreachable!("MIR construction lowers `and` and `or` to branches")
            }
        }
        .unwrap();
        self.values.insert(result_handle, result.into());
    }

    fn lower_tuple(
        &mut self,
        mir: &MirBody<'db>,
        result_handle: SsaValueHandle,
        element_handles: &[SsaValueHandle],
    ) {
        let struct_type = self
            .lower_type(mir.value(result_handle).ty())
            .into_struct_type();

        // start with a struct whose fields aren't set, then set them one at a time
        let mut tuple = struct_type.get_poison();
        for (index, element_handle) in element_handles.iter().enumerate() {
            let element = self.values[element_handle];
            tuple = self
                .builder
                .build_insert_value(tuple, element, u32::try_from(index).unwrap(), "tuple")
                .unwrap()
                .into_struct_value();
        }

        self.values.insert(result_handle, tuple.into());
    }

    fn lower_extract_field(
        &mut self,
        mir: &MirBody<'db>,
        result_handle: SsaValueHandle,
        tuple_handle: SsaValueHandle,
        index: u32,
    ) {
        let tuple = self.values[&tuple_handle].into_struct_value();

        let llvm_struct_index = self.llvm_struct_index(mir.value(tuple_handle).ty(), index);
        let field = self
            .builder
            .build_extract_value(tuple, llvm_struct_index, "field")
            .unwrap();

        self.values.insert(result_handle, field);
    }

    fn lower_insert_field(
        &mut self,
        mir: &MirBody<'db>,
        result_handle: SsaValueHandle,
        tuple_handle: SsaValueHandle,
        value_handle: SsaValueHandle,
        index: u32,
    ) {
        let tuple = self.values[&tuple_handle].into_struct_value();
        let value = self.values[&value_handle];

        let llvm_struct_index = self.llvm_struct_index(mir.value(tuple_handle).ty(), index);
        let updated_tuple = self
            .builder
            .build_insert_value(tuple, value, llvm_struct_index, "updated_tuple")
            .unwrap()
            .into_struct_value();

        self.values.insert(result_handle, updated_tuple.into());
    }

    /// Returns where a tuple's field is in its LLVM struct, which leaves out zero-sized fields
    /// (e.g., field 1 of `((), I32)` is at index 0). It has to leave out the same fields as
    /// [`Self::lower_type`].
    fn llvm_struct_index(&self, tuple_ty: Ty<'db>, index: u32) -> u32 {
        let TyKind::Tuple(element_types) = tuple_ty.kind(self.db) else {
            unreachable!("only tuples have fields");
        };
        let struct_index = element_types[..index as usize]
            .iter()
            .filter(|element_ty| !element_ty.is_zero_sized(self.db))
            .count();
        u32::try_from(struct_index).unwrap()
    }

    fn lower_call(
        &mut self,
        result_handle: Option<SsaValueHandle>, // `None` if the result is zero-sized
        callee: Definition<'db>,
        argument_handles: &[SsaValueHandle],
    ) {
        let function = self.functions[&callee];
        let arguments: Vec<BasicMetadataValueEnum> = argument_handles
            .iter()
            .map(|argument_handle| self.values[argument_handle].into())
            .collect();
        let call = self
            .builder
            .build_call(function, &arguments, "call")
            .unwrap();
        if let Some(result_handle) = result_handle {
            let result = call.try_as_basic_value().unwrap_basic();
            self.values.insert(result_handle, result);
        }
    }

    fn lower_function_address(
        &mut self,
        result_handle: SsaValueHandle,
        function: FunctionKey<'db>,
    ) {
        let function = self.functions[&Definition::Function(function)];
        let address = function.as_global_value().as_pointer_value();
        self.values.insert(result_handle, address.into());
    }

    fn lower_indirect_call(
        &mut self,
        mir: &MirBody<'db>,
        result_handle: Option<SsaValueHandle>, // `None` if the result is zero-sized
        callee_handle: SsaValueHandle,
        argument_handles: &[SsaValueHandle],
    ) {
        // an address doesn't say what it points to, so LLVM needs the function's type too
        let TyKind::Function {
            parameters,
            r#return,
        } = mir.value(callee_handle).ty().kind(self.db)
        else {
            unreachable!("only functions can be called");
        };
        let function_type = self.lower_function_type(parameters, *r#return);
        let address = self.values[&callee_handle].into_pointer_value();
        let arguments: Vec<BasicMetadataValueEnum> = argument_handles
            .iter()
            .map(|argument_handle| self.values[argument_handle].into())
            .collect();
        let call = self
            .builder
            .build_indirect_call(function_type, address, &arguments, "call")
            .unwrap();
        if let Some(result_handle) = result_handle {
            let result = call.try_as_basic_value().unwrap_basic();
            self.values.insert(result_handle, result);
        }
    }

    fn lower_jump(
        &self,
        destination_handle: BlockHandle,
        block_argument_handles: &[SsaValueHandle],
    ) {
        self.add_phi_operands(destination_handle, block_argument_handles);
        let destination_block = self.blocks[&destination_handle];
        self.builder
            .build_unconditional_branch(destination_block)
            .unwrap();
    }

    fn lower_conditional_branch(
        &self,
        condition_handle: SsaValueHandle,
        true_block_handle: BlockHandle,
        true_block_argument_handles: &[SsaValueHandle],
        false_block_handle: BlockHandle,
        false_block_argument_handles: &[SsaValueHandle],
    ) {
        self.add_phi_operands(true_block_handle, true_block_argument_handles);
        self.add_phi_operands(false_block_handle, false_block_argument_handles);
        let condition = self.values[&condition_handle].into_int_value();
        let true_block = self.blocks[&true_block_handle];
        let false_block = self.blocks[&false_block_handle];
        self.builder
            .build_conditional_branch(condition, true_block, false_block)
            .unwrap();
    }

    /// Creates an empty phi node for each of a block's parameters. The jumps to the block fill them
    /// in (see [`Self::add_phi_operands`]).
    fn create_phi_nodes(&mut self, mir: &MirBody<'db>, block_handle: BlockHandle) {
        self.builder.position_at_end(self.blocks[&block_handle]);
        let mut phi_nodes = Vec::new();
        for &parameter_handle in mir.block(block_handle).parameters() {
            let llvm_type = self.lower_type(mir.value(parameter_handle).ty());
            let phi_node = self.builder.build_phi(llvm_type, "phi").unwrap();
            self.values
                .insert(parameter_handle, phi_node.as_basic_value());
            phi_nodes.push(phi_node);
        }
        self.phi_nodes.insert(block_handle, phi_nodes);
    }

    /// Adds a jump's block arguments to the destination's phi nodes.
    fn add_phi_operands(
        &self,
        destination_handle: BlockHandle,
        block_argument_handles: &[SsaValueHandle],
    ) {
        // The block the jump is in. We can't look it up in `self.blocks`, because that gives the
        // block the MIR block started in, and arithmetic may have moved us to a new one since (see
        // `trap_if`).
        let current_block = self.builder.get_insert_block().unwrap();
        let phi_nodes = &self.phi_nodes[&destination_handle];
        assert_eq!(phi_nodes.len(), block_argument_handles.len());
        for (phi_node, argument_handle) in phi_nodes.iter().zip(block_argument_handles) {
            let argument = self.values[argument_handle];
            phi_node.add_incoming(&[(&argument, current_block)]);
        }
    }

    fn lower_return(&self, output_handle: Option<SsaValueHandle>) {
        match output_handle {
            Some(output_handle) => {
                let output = self.values[&output_handle];
                self.builder.build_return(Some(&output)).unwrap();
            }
            None => {
                self.builder.build_return(None).unwrap();
            }
        }
    }

    fn lower_comparison(
        &self,
        operator: BinaryOperator,
        operand_ty: Ty<'db>,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let predicate = match (operator, operand_ty.is_signed(self.db)) {
            (BinaryOperator::Eq, _) => IntPredicate::EQ,
            (BinaryOperator::Ne, _) => IntPredicate::NE,
            (BinaryOperator::Lt, true) => IntPredicate::SLT,
            (BinaryOperator::Lt, false) => IntPredicate::ULT,
            (BinaryOperator::Le, true) => IntPredicate::SLE,
            (BinaryOperator::Le, false) => IntPredicate::ULE,
            (BinaryOperator::Gt, true) => IntPredicate::SGT,
            (BinaryOperator::Gt, false) => IntPredicate::UGT,
            (BinaryOperator::Ge, true) => IntPredicate::SGE,
            (BinaryOperator::Ge, false) => IntPredicate::UGE,
            _ => unreachable!("only comparison operators have a predicate"),
        };
        self.builder
            .build_int_compare(predicate, lhs, rhs, "compare")
    }

    /// Lowers `+`, `-` or `*`, trapping if the exact answer doesn't fit in the operands' type.
    fn lower_checked_arithmetic(
        &self,
        operator: BinaryOperator,
        operand_ty: Ty<'db>,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let (intrinsic_name, result_name) = match (operator, operand_ty.is_signed(self.db)) {
            (BinaryOperator::Add, true) => ("llvm.sadd.with.overflow", "add"),
            (BinaryOperator::Add, false) => ("llvm.uadd.with.overflow", "add"),
            (BinaryOperator::Sub, true) => ("llvm.ssub.with.overflow", "sub"),
            (BinaryOperator::Sub, false) => ("llvm.usub.with.overflow", "sub"),
            (BinaryOperator::Mul, true) => ("llvm.smul.with.overflow", "mul"),
            (BinaryOperator::Mul, false) => ("llvm.umul.with.overflow", "mul"),
            _ => unreachable!("only `+`, `-` and `*` are lowered here"),
        };
        let intrinsic = Intrinsic::find(intrinsic_name)
            .unwrap()
            .get_declaration(&self.module, &[lhs.get_type().into()])
            .unwrap();

        // the intrinsic returns a struct: the result, and whether it overflowed
        let checked_result = self
            .builder
            .build_call(intrinsic, &[lhs.into(), rhs.into()], "checked")?
            .try_as_basic_value()
            .unwrap_basic()
            .into_struct_value();
        let result = self
            .builder
            .build_extract_value(checked_result, 0, result_name)?
            .into_int_value();
        let overflows = self
            .builder
            .build_extract_value(checked_result, 1, "overflows")?
            .into_int_value();
        self.trap_if(overflows)?;

        Ok(result)
    }

    /// Lowers a `div` or `mod`, which round the quotient down (floor division).
    fn lower_division(
        &self,
        operator: BinaryOperator,
        operand_ty: Ty<'db>,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let operand_llvm_type = rhs.get_type(); // can also be lhs.get_type()

        // case 1: divisor is 0
        let is_zero = self.builder.build_int_compare(
            IntPredicate::EQ,
            rhs,
            operand_llvm_type.const_zero(),
            "is_zero",
        )?;
        self.trap_if(is_zero)?;

        if operand_ty.is_signed(self.db) {
            let smallest_int =
                operand_llvm_type.const_int(1 << (operand_llvm_type.get_bit_width() - 1), false);
            let is_smallest = self.builder.build_int_compare(
                IntPredicate::EQ,
                lhs,
                smallest_int,
                "is_smallest",
            )?;

            let is_minus_one = self.builder.build_int_compare(
                IntPredicate::EQ,
                rhs,
                operand_llvm_type.const_all_ones(),
                "is_minus_one",
            )?;

            // case 2: the dividend is the type's smallest number, and the divisor is `-1`
            let overflows = self
                .builder
                .build_and(is_smallest, is_minus_one, "overflows")?;
            self.trap_if(overflows)?;
        }

        // case 3: happy path division and mod
        match (operator, operand_ty.is_signed(self.db)) {
            (BinaryOperator::Div, false) => self.builder.build_int_unsigned_div(lhs, rhs, "div"),
            (BinaryOperator::Mod, false) => self.builder.build_int_unsigned_rem(lhs, rhs, "mod"),
            (BinaryOperator::Div, true) => {
                let quotient = self.builder.build_int_signed_div(lhs, rhs, "quotient")?;

                // LLVM truncates, but we want to round down. They differ only when the exact answer
                // is a negative fraction. If it isn't, we just end up subtracting 0.
                let remainder = self.builder.build_int_signed_rem(lhs, rhs, "remainder")?;
                let raw_correction = self.is_negative_fraction(remainder, rhs)?;
                let extended_correction = self.builder.build_int_z_extend(
                    raw_correction,
                    operand_llvm_type,
                    "correction",
                )?;

                self.builder
                    .build_int_sub(quotient, extended_correction, "div")
            }
            (BinaryOperator::Mod, true) => {
                let remainder = self.builder.build_int_signed_rem(lhs, rhs, "remainder")?;

                // LLVM truncates, but we want to round down. They differ only when the exact answer
                // is a negative fraction. If it isn't, we just end up adding 0.
                let raw_correction = self.is_negative_fraction(remainder, rhs)?;
                let extended_correction = self
                    .builder
                    .build_select(
                        raw_correction,
                        rhs,
                        operand_llvm_type.const_zero(),
                        "correction",
                    )?
                    .into_int_value();
                self.builder
                    .build_int_add(remainder, extended_correction, "mod")
            }
            _ => unreachable!("only `div` and `mod` are divisions"),
        }
    }

    /// Returns whether the exact quotient is a negative fraction, which LLVM rounds up, while we
    /// want to round it down (e.g., LLVM rounds -3.5 to -3, and we want -4). It is one if the
    /// remainder is nonzero, and its sign differs from the divisor's.
    fn is_negative_fraction(
        &self,
        remainder: IntValue<'ctx>,
        divisor: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let zero = divisor.get_type().const_zero();

        let is_inexact =
            self.builder
                .build_int_compare(IntPredicate::NE, remainder, zero, "is_inexact")?;

        let differing_bits = self
            .builder
            .build_xor(remainder, divisor, "differing_bits")?;
        let signs_differ = self.builder.build_int_compare(
            IntPredicate::SLT,
            differing_bits,
            zero,
            "signs_differ",
        )?;

        self.builder
            .build_and(is_inexact, signs_differ, "is_negative_fraction")
    }

    /// Stops the program if `condition` is true, and moves the builder to a new block that runs
    /// otherwise.
    fn trap_if(&self, condition: IntValue<'ctx>) -> Result<(), BuilderError> {
        let current_block = self.builder.get_insert_block().unwrap();
        let function = current_block.get_parent().unwrap();
        let trap_block = self.context.append_basic_block(function, "trap");
        let continue_block = self.context.append_basic_block(function, "continue");
        self.builder
            .build_conditional_branch(condition, trap_block, continue_block)?;

        self.builder.position_at_end(trap_block);
        let trap = Intrinsic::find("llvm.trap")
            .unwrap()
            .get_declaration(&self.module, &[])
            .unwrap();
        self.builder.build_call(trap, &[], "")?;
        self.builder.build_unreachable()?;

        self.builder.position_at_end(continue_block);

        Ok(())
    }

    fn lower_function_type(
        &self,
        parameter_types: &[Ty<'db>],
        return_type: Ty<'db>,
    ) -> FunctionType<'ctx> {
        let parameter_llvm_types: Vec<BasicMetadataTypeEnum> = parameter_types
            .iter()
            .filter(|parameter_ty| !parameter_ty.is_zero_sized(self.db))
            .map(|&parameter_ty| self.lower_type(parameter_ty).into())
            .collect();
        if return_type.is_zero_sized(self.db) {
            self.context
                .void_type()
                .fn_type(&parameter_llvm_types, false)
        } else {
            self.lower_type(return_type)
                .fn_type(&parameter_llvm_types, false)
        }
    }

    fn lower_type(&self, ty: Ty<'db>) -> BasicTypeEnum<'ctx> {
        match ty.kind(self.db) {
            TyKind::Bool => self.context.bool_type().into(),
            TyKind::Signed(SignedIntTy::I8) | TyKind::Unsigned(UnsignedIntTy::U8) => {
                self.context.i8_type().into()
            }
            TyKind::Signed(SignedIntTy::I16) | TyKind::Unsigned(UnsignedIntTy::U16) => {
                self.context.i16_type().into()
            }
            TyKind::Signed(SignedIntTy::I32) | TyKind::Unsigned(UnsignedIntTy::U32) => {
                self.context.i32_type().into()
            }
            TyKind::Signed(SignedIntTy::I64) | TyKind::Unsigned(UnsignedIntTy::U64) => {
                self.context.i64_type().into()
            }
            TyKind::Tuple(element_types) => {
                let field_llvm_types: Vec<BasicTypeEnum> = element_types
                    .iter()
                    .filter(|element_ty| !element_ty.is_zero_sized(self.db))
                    .map(|&element_ty| self.lower_type(element_ty))
                    .collect();
                self.context.struct_type(&field_llvm_types, false).into()
            }
            // a function's value is its address
            TyKind::Function { .. } => self.context.ptr_type(AddressSpace::default()).into(),
            TyKind::Bottom => unreachable!("zero-sized types are never lowered"),
            TyKind::InferenceVariable(_) | TyKind::Error => {
                unreachable!("MIR is only built for bodies without errors")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::compiler::{BlueberryDatabase, Compiler};

    #[test]
    fn test_llvm_ir() {
        // files in subdirectories are only there to be imported
        insta::glob!("snapshot_inputs/*.bb", |path| {
            let db = BlueberryDatabase::default();
            let context = Context::create();
            let project_root = path.parent().unwrap();
            let root_file_path = Path::new(path.file_name().unwrap());
            let compiler = Compiler::load_reachable(&db, project_root, root_file_path).unwrap();
            let files = compiler.reachable_files_from(compiler.file(root_file_path).unwrap());
            for &file in &files {
                assert!(compiler.semantic_diagnostics(file).is_empty());
            }

            let module_name = path.file_stem().unwrap().to_string_lossy();
            let module = MirLowerer::new(&db, &context, &module_name).lower(&files);

            module.verify().unwrap();
            insta::assert_snapshot!(module.print_to_string().to_string());
        });
    }
}
