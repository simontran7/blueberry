use std::collections::HashMap;

use crate::core::common::handle_collections::Handle;
use crate::core::common::handle_collections::handle_map::SideHandleMap;
use crate::core::mir_construction::mir::{
    BlockHandle, Instruction, InstructionHandle, MirBody, ValueHandle,
};
use crate::core::mir_construction::ssa_variables::SsaVariables;
use crate::core::semantic_analysis::ast_lowering::nodes::{self, LocalBindingHandle};
use crate::core::semantic_analysis::keys::{ConstantKey, FunctionKey};
use crate::core::semantic_analysis::type_checking::types::Ty;

pub(crate) struct MirBodyBuilder<'db> {
    body: MirBody<'db>,
    current_block: Option<BlockHandle>,
    /// Whether each block already ends in a terminator.
    filled_blocks: SideHandleMap<BlockHandle, bool>,
    variable_types: HashMap<LocalBindingHandle, Ty<'db>>,
    variables: SsaVariables,
}

impl<'db> MirBodyBuilder<'db> {
    pub(crate) fn new() -> Self {
        Self {
            body: MirBody::new(),
            current_block: None,
            filled_blocks: SideHandleMap::new(),
            variable_types: HashMap::new(),
            variables: SsaVariables::new(),
        }
    }

    pub(crate) fn is_filled(&self) -> bool {
        self.current_block
            .is_some_and(|block_handle| self.filled_blocks[block_handle])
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
    ) -> ValueHandle {
        self.body.block_mut(block_handle).append_parameter(ty)
    }

    pub(crate) fn create_block(&mut self) -> BlockHandle {
        let block_handle = self.body.create_block();
        assert_eq!(
            block_handle.index(),
            self.filled_blocks.count(),
            "blocks must be tracked in the order they're allocated"
        );
        self.filled_blocks.add(block_handle, false);
        self.variables.declare_block(block_handle);
        block_handle
    }

    pub(crate) fn add_block(&mut self, block_handle: BlockHandle) {
        self.body.append_block(block_handle);
        self.current_block = Some(block_handle);
    }

    pub(crate) fn seal_block(&mut self, block_handle: BlockHandle) {
        self.variables.seal_block(&mut self.body, block_handle);
    }

    /// Records the type of `variable_handle`, which every later read of it needs.
    pub(crate) fn declare_variable(&mut self, variable_handle: LocalBindingHandle, ty: Ty<'db>) {
        self.variable_types.insert(variable_handle, ty);
    }

    /// Assigns `value_handle` to `variable_handle` in the current block.
    pub(crate) fn write_variable(
        &mut self,
        variable_handle: LocalBindingHandle,
        value_handle: ValueHandle,
    ) {
        let block_handle = self.current_block.unwrap();
        self.variables
            .write_variable(variable_handle, block_handle, value_handle);
    }

    /// Returns the value `variable_handle` has in the current block.
    pub(crate) fn read_variable(&mut self, variable_handle: LocalBindingHandle) -> ValueHandle {
        let ty = self.variable_types[&variable_handle];
        let block_handle = self.current_block.unwrap();
        self.variables
            .read_variable(&mut self.body, variable_handle, ty, block_handle)
    }

    pub(crate) fn emit_binary(
        &mut self,
        operator: nodes::BinaryOperator,
        lhs_handle: ValueHandle,
        rhs_handle: ValueHandle,
        ty: Ty<'db>,
    ) -> ValueHandle {
        let instruction = Instruction::Binary {
            operator,
            operand_handles: [lhs_handle, rhs_handle],
        };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_unary(
        &mut self,
        operator: nodes::UnaryOperator,
        operand_handle: ValueHandle,
        ty: Ty<'db>,
    ) -> ValueHandle {
        let instruction = Instruction::Unary {
            operator,
            operand_handle,
        };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_integer_literal(&mut self, value: u128, ty: Ty<'db>) -> ValueHandle {
        let instruction = Instruction::IntegerLiteral { value };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_boolean_literal(&mut self, value: bool, ty: Ty<'db>) -> ValueHandle {
        let instruction = Instruction::BooleanLiteral { value };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_tuple(
        &mut self,
        element_handles: &[ValueHandle],
        ty: Ty<'db>,
    ) -> ValueHandle {
        let instruction = Instruction::Tuple {
            element_handles: self.body.allocate_value_list(element_handles),
        };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_extract_field(
        &mut self,
        operand_handle: ValueHandle,
        index: u32,
        ty: Ty<'db>,
    ) -> ValueHandle {
        let instruction = Instruction::ExtractField {
            operand_handle,
            index,
        };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_insert_field(
        &mut self,
        tuple_handle: ValueHandle,
        value_handle: ValueHandle,
        index: u32,
        ty: Ty<'db>,
    ) -> ValueHandle {
        let instruction = Instruction::InsertField {
            operand_handles: [tuple_handle, value_handle],
            index,
        };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_constant(&mut self, constant: ConstantKey<'db>, ty: Ty<'db>) -> ValueHandle {
        let instruction = Instruction::Constant { constant };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_function_address(
        &mut self,
        function: FunctionKey<'db>,
        ty: Ty<'db>,
    ) -> ValueHandle {
        let instruction = Instruction::FunctionAddress { function };
        self.add_value_instruction(instruction, ty)
    }

    pub(crate) fn emit_call(
        &mut self,
        function: FunctionKey<'db>,
        argument_handles: &[ValueHandle],
        result_type: Option<Ty<'db>>,
    ) -> Option<ValueHandle> {
        let instruction = Instruction::Call {
            function,
            argument_handles: self.body.allocate_value_list(argument_handles),
        };
        let instruction_handle = self.add_instruction(instruction, result_type.as_slice());
        self.body.instruction(instruction_handle).first_result()
    }

    pub(crate) fn emit_call_indirect(
        &mut self,
        callee_and_argument_handles: &[ValueHandle],
        result_type: Option<Ty<'db>>,
    ) -> Option<ValueHandle> {
        let instruction = Instruction::CallIndirect {
            callee_and_argument_handles: self.body.allocate_value_list(callee_and_argument_handles),
        };
        let instruction_handle = self.add_instruction(instruction, result_type.as_slice());
        self.body.instruction(instruction_handle).first_result()
    }

    pub(crate) fn emit_jump(
        &mut self,
        destination_handle: BlockHandle,
        block_argument_handles: &[ValueHandle],
    ) {
        let instruction = Instruction::Jump {
            destination_handle,
            block_argument_handles: self.body.allocate_value_list(block_argument_handles),
        };
        let instruction_handle = self.add_instruction(instruction, &[]);
        self.variables
            .declare_predecessor(destination_handle, instruction_handle);
    }

    pub(crate) fn emit_conditional_branch(
        &mut self,
        operand_handle: ValueHandle,
        true_block_handle: BlockHandle,
        true_block_argument_handles: &[ValueHandle],
        false_block_handle: BlockHandle,
        false_block_argument_handles: &[ValueHandle],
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
        let instruction_handle = self.add_instruction(instruction, &[]);
        self.variables
            .declare_predecessor(true_block_handle, instruction_handle);
        self.variables
            .declare_predecessor(false_block_handle, instruction_handle);
    }

    pub(crate) fn emit_return(&mut self, output_handles: &[ValueHandle]) {
        let instruction = Instruction::Return {
            output_handles: self.body.allocate_value_list(output_handles),
        };
        self.add_instruction(instruction, &[]);
    }

    pub(crate) fn emit_unreachable(&mut self) {
        self.add_instruction(Instruction::Unreachable, &[]);
    }

    fn add_instruction(
        &mut self,
        instruction: Instruction<'db>,
        result_types: &[Ty<'db>],
    ) -> InstructionHandle {
        let Some(block_handle) = self.current_block else {
            panic!("cannot add an instruction before adding a block");
        };
        assert!(
            !self.filled_blocks[block_handle],
            "cannot append to a block that already ends in a terminator"
        );
        let instruction_handle =
            self.body
                .append_instruction(block_handle, instruction, result_types);
        self.filled_blocks[block_handle] =
            self.body.instruction(instruction_handle).is_terminator();
        instruction_handle
    }

    /// Adds an instruction that produces exactly one value, of type `ty`, and returns that value.
    fn add_value_instruction(&mut self, instruction: Instruction<'db>, ty: Ty<'db>) -> ValueHandle {
        let instruction_handle = self.add_instruction(instruction, &[ty]);
        self.body
            .instruction(instruction_handle)
            .first_result()
            .unwrap()
    }
}
