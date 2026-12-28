use crate::core::common::handle_collections::Handle;
use crate::core::common::handle_collections::handle_impl;
use crate::core::common::handle_collections::handle_list::{
    HandleArrayList, HandleArrayListAllocator,
};
use crate::core::common::handle_collections::handle_map::{HandleMap, SideHandleMap};
use crate::core::semantic_analysis::ast_lowering::nodes;
use crate::core::semantic_analysis::keys::{ConstantKey, FunctionKey};
use crate::core::semantic_analysis::type_checking::types::Ty;

#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) struct MirBody<'db> {
    values: HandleMap<SsaValueHandle, SsaValue<'db>>,
    instructions: HandleMap<InstructionHandle, Instruction<'db>>,
    instruction_results: SideHandleMap<InstructionHandle, HandleArrayList<SsaValueHandle>>,
    instruction_blocks: SideHandleMap<InstructionHandle, BlockHandle>,
    /// The HIR expression each instruction was lowered from, for pointing diagnostics and debug
    /// info at source code.
    instruction_sources: SideHandleMap<InstructionHandle, nodes::ExpressionHandle>,
    blocks: HandleMap<BlockHandle, Block>,
    block_order: Vec<BlockHandle>,
    suballocator: HandleArrayListAllocator<SsaValueHandle>,
}

#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) struct SsaValue<'db> {
    ty: Ty<'db>,
    alias_target_handle: Option<SsaValueHandle>,
    origin: SsaValueOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) enum SsaValueOrigin {
    InstructionResult(InstructionHandle, u16),
    Parameter(BlockHandle, u16),
}

#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) struct Block {
    parameter_handles: HandleArrayList<SsaValueHandle>,
    instruction_handles: Vec<InstructionHandle>,
}

#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) enum InstructionKind<'db, T> {
    // Arithmetic
    Binary {
        operator: nodes::BinaryOperator,
        operand_handles: [SsaValueHandle; 2],
    },
    Unary {
        operator: nodes::UnaryOperator,
        operand_handle: SsaValueHandle,
    },

    // Literals
    IntegerLiteral {
        value: i128,
    },
    BooleanLiteral {
        value: bool,
    },

    // Aggregates
    Tuple {
        element_handles: T,
    },
    ExtractField {
        operand_handle: SsaValueHandle,
        index: u32,
    },
    InsertField {
        operand_handles: [SsaValueHandle; 2],
        index: u32,
    },

    // Definitions
    Constant {
        constant: ConstantKey<'db>,
    },
    FunctionAddress {
        function: FunctionKey<'db>,
    },

    // Calls
    Call {
        function: FunctionKey<'db>,
        argument_handles: T,
    },
    /// A call whose function isn't known at compile time (e.g. `f(1)`, where `f` is a parameter), so the callee is an SSA
    /// value holding the function's address.
    IndirectCall {
        callee_and_argument_handles: T, // the callee comes first, then the arguments
    },

    // Terminators
    Jump {
        destination_handle: BlockHandle,
        block_argument_handles: T,
    },
    ConditionalBranch {
        operand_handle: SsaValueHandle,
        true_block_handle: BlockHandle,
        true_block_argument_handles: T,
        false_block_handle: BlockHandle,
        false_block_argument_handles: T,
    },
    Return {
        output_handles: T,
    },
    Unreachable,
}

pub(crate) type Instruction<'db> = InstructionKind<'db, HandleArrayList<SsaValueHandle>>;

#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) struct MirSignature<'db> {
    pub(in crate::core::mir_construction) parameter_types: Box<[Ty<'db>]>,
    pub(in crate::core::mir_construction) return_type: Ty<'db>,
}

// Opaque, 4-byte handles into the tables above.
handle_impl!(pub(crate) BlockHandle);

handle_impl!(pub(crate) InstructionHandle);

handle_impl!(pub(crate) SsaValueHandle);

pub(crate) struct BlockView<'a, 'db> {
    block_handle: BlockHandle,
    body: &'a MirBody<'db>,
}

pub(crate) struct BlockViewMut<'a, 'db> {
    block_handle: BlockHandle,
    body: &'a mut MirBody<'db>,
}

pub(crate) struct InstructionView<'a, 'db> {
    instruction_handle: InstructionHandle,
    body: &'a MirBody<'db>,
}

pub(crate) type InstructionRef<'a, 'db> = InstructionKind<'db, &'a [SsaValueHandle]>;

pub(crate) struct InstructionViewMut<'a, 'db> {
    instruction_handle: InstructionHandle,
    body: &'a mut MirBody<'db>,
}

pub(crate) struct ValueView<'a, 'db> {
    value_handle: SsaValueHandle,
    body: &'a MirBody<'db>,
}

pub(crate) struct ValueViewMut<'a, 'db> {
    value_handle: SsaValueHandle,
    body: &'a mut MirBody<'db>,
}

impl<'db> MirBody<'db> {
    pub(crate) fn new() -> Self {
        Self {
            values: HandleMap::new(),
            instructions: HandleMap::new(),
            instruction_results: SideHandleMap::new(),
            instruction_blocks: SideHandleMap::new(),
            instruction_sources: SideHandleMap::new(),
            blocks: HandleMap::new(),
            block_order: Vec::new(),
            suballocator: HandleArrayListAllocator::<SsaValueHandle>::new(),
        }
    }

    pub(crate) fn block_handles(&self) -> &[BlockHandle] {
        &self.block_order
    }

    /// Returns the block where execution starts, whose parameters are the function's parameters.
    pub(crate) fn entry_block_handle(&self) -> BlockHandle {
        self.block_order[0]
    }

    pub(crate) fn ssa_value_handles(&self) -> impl Iterator<Item = SsaValueHandle> + '_ {
        self.values.keys()
    }

    pub(crate) fn block(&self, block_handle: BlockHandle) -> BlockView<'_, 'db> {
        BlockView {
            block_handle,
            body: self,
        }
    }

    pub(crate) fn instruction(
        &self,
        instruction_handle: InstructionHandle,
    ) -> InstructionView<'_, 'db> {
        InstructionView {
            instruction_handle,
            body: self,
        }
    }

    pub(crate) fn value(&self, value_handle: SsaValueHandle) -> ValueView<'_, 'db> {
        ValueView {
            value_handle,
            body: self,
        }
    }

    pub(crate) fn create_block(&mut self) -> BlockHandle {
        self.blocks.add(Block {
            parameter_handles: HandleArrayList::<SsaValueHandle>::new(),
            instruction_handles: Vec::new(),
        })
    }

    pub(crate) fn block_mut(&mut self, block_handle: BlockHandle) -> BlockViewMut<'_, 'db> {
        BlockViewMut {
            block_handle,
            body: self,
        }
    }

    pub(crate) fn append_block(&mut self, block_handle: BlockHandle) {
        assert!(
            !self.block_order.contains(&block_handle),
            "cannot append a block that is already placed"
        );
        self.block_order.push(block_handle);
    }

    pub(crate) fn instruction_mut(
        &mut self,
        instruction_handle: InstructionHandle,
    ) -> InstructionViewMut<'_, 'db> {
        InstructionViewMut {
            instruction_handle,
            body: self,
        }
    }

    pub(crate) fn value_mut(&mut self, value_handle: SsaValueHandle) -> ValueViewMut<'_, 'db> {
        ValueViewMut {
            value_handle,
            body: self,
        }
    }

    pub(crate) fn allocate_value_list(
        &mut self,
        value_handles: &[SsaValueHandle],
    ) -> HandleArrayList<SsaValueHandle> {
        HandleArrayList::<SsaValueHandle>::from(&mut self.suballocator, value_handles)
    }

    pub(crate) fn flush_aliases(&mut self) {
        // step 1: compresses every alias chain so each aliased value points directly at its final target
        let value_handles: Vec<SsaValueHandle> = self.values.keys().collect();
        for value_handle in value_handles {
            if let Some(target_handle) = self.values[value_handle].alias_target_handle {
                self.values[value_handle].alias_target_handle =
                    Some(self.value(target_handle).resolved_handle());
            }
        }

        // step 2: propagates that resolution out into every instruction's actual operand references.
        for instruction in self.instructions.values_mut() {
            instruction.rewrite_operands(&mut self.suballocator, |value_handle| {
                match self.values[value_handle].alias_target_handle {
                    Some(original) => original,
                    None => value_handle,
                }
            });
        }
    }

    fn add_instruction(
        &mut self,
        instruction: Instruction<'db>,
        result_types: &[Ty<'db>],
    ) -> InstructionHandle {
        let instruction_handle = self.instructions.add(instruction);
        let mut result_ssa_handles = Vec::new();
        for (i, &ty) in result_types.iter().enumerate() {
            let result_ssa_handle = self.values.add(SsaValue {
                ty,
                alias_target_handle: None,
                origin: SsaValueOrigin::InstructionResult(
                    instruction_handle,
                    u16::try_from(i).unwrap(),
                ),
            });
            result_ssa_handles.push(result_ssa_handle);
        }
        self.instruction_results.add(
            instruction_handle,
            HandleArrayList::<SsaValueHandle>::from(&mut self.suballocator, &result_ssa_handles),
        );
        instruction_handle
    }
}

impl<'db> Instruction<'db> {
    #[expect(
        clippy::match_same_arms,
        reason = "one arm per instruction, in declaration order"
    )]
    fn rewrite_operands(
        &mut self,
        suballocator: &mut HandleArrayListAllocator<SsaValueHandle>,
        mut f: impl FnMut(SsaValueHandle) -> SsaValueHandle,
    ) {
        match self {
            Instruction::Binary {
                operand_handles, ..
            } => {
                operand_handles[0] = f(operand_handles[0]);
                operand_handles[1] = f(operand_handles[1]);
            }
            Instruction::Unary { operand_handle, .. } => *operand_handle = f(*operand_handle),
            Instruction::Tuple { element_handles } => {
                for v in element_handles.to_mut_slice(suballocator) {
                    *v = f(*v);
                }
            }
            Instruction::ExtractField { operand_handle, .. } => {
                *operand_handle = f(*operand_handle);
            }
            Instruction::InsertField {
                operand_handles, ..
            } => {
                operand_handles[0] = f(operand_handles[0]);
                operand_handles[1] = f(operand_handles[1]);
            }
            Instruction::Call {
                argument_handles, ..
            } => {
                for v in argument_handles.to_mut_slice(suballocator) {
                    *v = f(*v);
                }
            }
            Instruction::IndirectCall {
                callee_and_argument_handles,
            } => {
                for v in callee_and_argument_handles.to_mut_slice(suballocator) {
                    *v = f(*v);
                }
            }
            Instruction::Jump {
                block_argument_handles,
                ..
            } => {
                for v in block_argument_handles.to_mut_slice(suballocator) {
                    *v = f(*v);
                }
            }
            Instruction::ConditionalBranch {
                operand_handle,
                true_block_argument_handles,
                false_block_argument_handles,
                ..
            } => {
                *operand_handle = f(*operand_handle);
                for v in true_block_argument_handles.to_mut_slice(suballocator) {
                    *v = f(*v);
                }
                for v in false_block_argument_handles.to_mut_slice(suballocator) {
                    *v = f(*v);
                }
            }
            Instruction::Return { output_handles } => {
                for v in output_handles.to_mut_slice(suballocator) {
                    *v = f(*v);
                }
            }
            Instruction::IntegerLiteral { .. }
            | Instruction::BooleanLiteral { .. }
            | Instruction::Constant { .. }
            | Instruction::FunctionAddress { .. }
            | Instruction::Unreachable => {}
        }
    }
}

impl<'db> MirSignature<'db> {
    pub(crate) fn parameter_types(&self) -> &[Ty<'db>] {
        &self.parameter_types
    }

    pub(crate) fn return_type(&self) -> Ty<'db> {
        self.return_type
    }
}

impl BlockHandle {
    /// Returns the block's name in the MIR dump and in LLVM IR (e.g., `block0`).
    pub(crate) fn name(self) -> String {
        format!("block{}", self.index())
    }
}

impl<'a, 'db> BlockView<'a, 'db> {
    pub(crate) fn instructions(&self) -> &'a [InstructionHandle] {
        &self.body.blocks[self.block_handle].instruction_handles
    }

    pub(crate) fn parameters(&self) -> &'a [SsaValueHandle] {
        self.body.blocks[self.block_handle]
            .parameter_handles
            .to_slice(&self.body.suballocator)
    }

    /// Whether the block already ends in a terminator.
    pub(crate) fn is_terminated(&self) -> bool {
        self.instructions()
            .last()
            .is_some_and(|&instruction_handle| {
                self.body.instruction(instruction_handle).is_terminator()
            })
    }
}

impl<'a, 'db> BlockViewMut<'a, 'db> {
    pub(crate) fn append_parameter(&mut self, ty: Ty<'db>) -> SsaValueHandle {
        let parameter = self.body.values.next_handle();
        self.body.blocks[self.block_handle]
            .parameter_handles
            .add_last(&mut self.body.suballocator, parameter);
        let count = self.body.blocks[self.block_handle]
            .parameter_handles
            .count(&self.body.suballocator);
        assert!(
            u16::try_from(count).is_ok(),
            "the block has too many parameters"
        );
        self.body.values.add(SsaValue {
            ty,
            alias_target_handle: None,
            origin: SsaValueOrigin::Parameter(self.block_handle, u16::try_from(count - 1).unwrap()),
        })
    }

    pub(crate) fn remove_parameter(&mut self, parameter_handle: SsaValueHandle) {
        let SsaValueOrigin::Parameter(block_handle, index) =
            self.body.value(parameter_handle).origin()
        else {
            panic!("the value is not a block parameter");
        };
        assert_eq!(
            block_handle, self.block_handle,
            "the value is a parameter of another block"
        );
        let index = index as usize;

        self.body.blocks[self.block_handle]
            .parameter_handles
            .remove(index, &mut self.body.suballocator);
        let parameters = self.body.blocks[self.block_handle].parameter_handles;
        let count = parameters.count(&self.body.suballocator);
        for i in index..count {
            let value_handle = parameters.get(&self.body.suballocator, i).unwrap();
            if let SsaValueOrigin::Parameter(_, num) = &mut self.body.values[value_handle].origin {
                *num = u16::try_from(i).unwrap();
            }
        }
    }

    pub(crate) fn append_instruction(
        &mut self,
        instruction: Instruction<'db>,
        result_types: &[Ty<'db>],
        source_handle: nodes::ExpressionHandle,
    ) -> InstructionHandle {
        let instruction_handle = self.body.add_instruction(instruction, result_types);
        self.body
            .instruction_blocks
            .add(instruction_handle, self.block_handle);
        self.body
            .instruction_sources
            .add(instruction_handle, source_handle);
        self.body.blocks[self.block_handle]
            .instruction_handles
            .push(instruction_handle);
        instruction_handle
    }
}

impl<'a, 'db> InstructionView<'a, 'db> {
    pub(crate) fn is_terminator(&self) -> bool {
        matches!(
            self.body.instructions[self.instruction_handle],
            Instruction::Jump { .. }
                | Instruction::ConditionalBranch { .. }
                | Instruction::Return { .. }
                | Instruction::Unreachable
        )
    }

    pub(crate) fn results(&self) -> &'a [SsaValueHandle] {
        self.body.instruction_results[self.instruction_handle].to_slice(&self.body.suballocator)
    }

    pub(crate) fn first_result(&self) -> Option<SsaValueHandle> {
        self.body.instruction_results[self.instruction_handle].get(&self.body.suballocator, 0)
    }

    pub(crate) fn containing_block(&self) -> BlockHandle {
        self.body.instruction_blocks[self.instruction_handle]
    }

    #[expect(
        dead_code,
        reason = "for diagnostics and debug info that point at source code"
    )]
    pub(crate) fn source(&self) -> nodes::ExpressionHandle {
        self.body.instruction_sources[self.instruction_handle]
    }

    pub(crate) fn kind(&self) -> InstructionRef<'a, 'db> {
        let suballocator = &self.body.suballocator;
        match &self.body.instructions[self.instruction_handle] {
            Instruction::Binary {
                operator,
                operand_handles,
            } => InstructionRef::Binary {
                operator: *operator,
                operand_handles: [operand_handles[0], operand_handles[1]],
            },
            Instruction::Unary {
                operator,
                operand_handle,
            } => InstructionRef::Unary {
                operator: *operator,
                operand_handle: *operand_handle,
            },
            Instruction::IntegerLiteral { value } => {
                InstructionRef::IntegerLiteral { value: *value }
            }
            Instruction::Tuple { element_handles } => InstructionRef::Tuple {
                element_handles: element_handles.to_slice(suballocator),
            },
            Instruction::ExtractField {
                operand_handle,
                index,
            } => InstructionRef::ExtractField {
                operand_handle: *operand_handle,
                index: *index,
            },
            Instruction::InsertField {
                operand_handles,
                index,
            } => InstructionRef::InsertField {
                operand_handles: [operand_handles[0], operand_handles[1]],
                index: *index,
            },
            Instruction::BooleanLiteral { value } => {
                InstructionRef::BooleanLiteral { value: *value }
            }
            Instruction::Constant { constant } => InstructionRef::Constant {
                constant: *constant,
            },
            Instruction::FunctionAddress { function } => InstructionRef::FunctionAddress {
                function: *function,
            },
            Instruction::Call {
                function,
                argument_handles,
            } => InstructionRef::Call {
                function: *function,
                argument_handles: argument_handles.to_slice(suballocator),
            },
            Instruction::IndirectCall {
                callee_and_argument_handles,
            } => InstructionRef::IndirectCall {
                callee_and_argument_handles: callee_and_argument_handles.to_slice(suballocator),
            },
            Instruction::Jump {
                destination_handle,
                block_argument_handles,
            } => InstructionRef::Jump {
                destination_handle: *destination_handle,
                block_argument_handles: block_argument_handles.to_slice(suballocator),
            },
            Instruction::ConditionalBranch {
                operand_handle,
                true_block_handle,
                true_block_argument_handles,
                false_block_handle,
                false_block_argument_handles,
            } => InstructionRef::ConditionalBranch {
                operand_handle: *operand_handle,
                true_block_handle: *true_block_handle,
                true_block_argument_handles: true_block_argument_handles.to_slice(suballocator),
                false_block_handle: *false_block_handle,
                false_block_argument_handles: false_block_argument_handles.to_slice(suballocator),
            },
            Instruction::Return { output_handles } => InstructionRef::Return {
                output_handles: output_handles.to_slice(suballocator),
            },
            Instruction::Unreachable => InstructionRef::Unreachable,
        }
    }
}

impl<'a, 'db> InstructionViewMut<'a, 'db> {
    pub(crate) fn append_block_argument(
        &mut self,
        destination_handle: BlockHandle,
        value_handle: SsaValueHandle,
    ) {
        let suballocator = &mut self.body.suballocator;
        match &mut self.body.instructions[self.instruction_handle] {
            Instruction::Jump {
                destination_handle: jump_destination_handle,
                block_argument_handles,
            } => {
                assert_eq!(
                    *jump_destination_handle, destination_handle,
                    "instruction does not jump to destination"
                );
                block_argument_handles.add_last(suballocator, value_handle);
            }
            Instruction::ConditionalBranch {
                true_block_handle,
                true_block_argument_handles,
                false_block_handle,
                false_block_argument_handles,
                ..
            } => {
                let mut branched = false;
                if *true_block_handle == destination_handle {
                    true_block_argument_handles.add_last(suballocator, value_handle);
                    branched = true;
                }
                if *false_block_handle == destination_handle {
                    false_block_argument_handles.add_last(suballocator, value_handle);
                    branched = true;
                }
                assert!(branched, "instruction does not branch to destination");
            }
            _ => panic!("instruction is not a branch"),
        }
    }
}

impl<'a, 'db> ValueView<'a, 'db> {
    pub(crate) fn ty(&self) -> Ty<'db> {
        self.body.values[self.value_handle].ty
    }

    pub(crate) fn origin(&self) -> SsaValueOrigin {
        self.body.values[self.resolved_handle()].origin
    }

    pub(crate) fn alias_target(&self) -> Option<SsaValueHandle> {
        self.body.values[self.value_handle].alias_target_handle
    }

    /// The value this one stands for once every alias is followed: itself, if it isn't an alias.
    pub(crate) fn resolved_handle(&self) -> SsaValueHandle {
        let mut current_value = self.value_handle;
        for _ in 0..=self.body.values.count() {
            match self.body.values[current_value].alias_target_handle {
                Some(original) => current_value = original,
                None => return current_value,
            }
        }
        panic!("value alias loop detected");
    }

    // NOTE: Aliases are never attached.
    fn is_attached(&self) -> bool {
        if self.alias_target().is_some() {
            return false;
        }
        match self.body.values[self.value_handle].origin {
            SsaValueOrigin::InstructionResult(instruction_handle, index) => {
                self.body.instruction_results[instruction_handle]
                    .get(&self.body.suballocator, index as usize)
                    == Some(self.value_handle)
            }
            SsaValueOrigin::Parameter(block_handle, index) => {
                self.body.blocks[block_handle]
                    .parameter_handles
                    .get(&self.body.suballocator, index as usize)
                    == Some(self.value_handle)
            }
        }
    }
}

impl<'a, 'db> ValueViewMut<'a, 'db> {
    pub(crate) fn mark_as_alias_of(&mut self, target_handle: SsaValueHandle) {
        assert!(
            !self.body.value(self.value_handle).is_attached(),
            "cannot alias a value that is still attached to an instruction or block"
        );

        let original = self.body.value(target_handle).resolved_handle();

        assert!(
            self.value_handle != original,
            "aliasing a value to itself would create a loop"
        );

        assert!(
            self.body.values[self.value_handle].ty == self.body.values[original].ty,
            "aliasing values of different types"
        );

        self.body.values[self.value_handle].alias_target_handle = Some(original);
    }
}
