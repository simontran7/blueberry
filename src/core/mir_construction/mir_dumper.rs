use std::collections::HashMap;

use crate::core::common::handle_collections::Handle;
use crate::core::mir_construction::mir::{
    BlockHandle, InstructionHandle, InstructionRef, MirBody, SsaValueHandle,
};
use crate::core::mir_construction::{mir_body_of, mir_signature_of};
use crate::core::semantic_analysis::all_definitions_of;
use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
use crate::core::source_file_key::SourceFileKey;

pub(crate) struct MirDumper<'db> {
    db: &'db dyn crate::Db,
    file: SourceFileKey,
}

impl<'db> MirDumper<'db> {
    pub(crate) fn new(db: &'db dyn crate::Db, file: SourceFileKey) -> Self {
        Self { db, file }
    }

    pub(crate) fn dump(&self) -> String {
        let mut dump = String::new();
        for definition in all_definitions_of(self.db, self.file) {
            dump.push_str(&self.dump_definition(definition));
            dump.push('\n');
        }
        dump
    }

    fn dump_definition(&self, definition: Definition<'db>) -> String {
        let keyword = match definition {
            Definition::Function(_) => "function",
            Definition::Constant(_) => "constant",
        };
        let name = definition.name(self.db).text(self.db);
        let Ok(body) = mir_body_of(self.db, definition) else {
            return format!("{keyword} {name} has errors\n");
        };
        let signature = mir_signature_of(self.db, definition);

        let parameters: Vec<String> = signature
            .parameter_types
            .iter()
            .map(|ty| ty.display(self.db).to_string())
            .collect();
        let return_type = signature.return_type.display(self.db);
        let mut dump = format!(
            "{keyword} {name}({}) -> {return_type} {{\n",
            parameters.join(", ")
        );

        // Each alias is printed under the value it stands for. `flush_aliases` has already pointed
        // every alias at its final value, so there are no chains.
        let mut aliases: HashMap<SsaValueHandle, Vec<SsaValueHandle>> = HashMap::new();
        for value_handle in body.value_handles() {
            if let Some(target_handle) = body.value(value_handle).alias_target() {
                aliases.entry(target_handle).or_default().push(value_handle);
            }
        }

        for (index, &block_handle) in body.block_handles().iter().enumerate() {
            if index > 0 {
                dump.push('\n');
            }
            dump.push_str(&self.dump_block_header(body, block_handle));
            for &parameter_handle in body.block(block_handle).parameters() {
                dump.push_str(&dump_aliases(&mut aliases, parameter_handle));
            }
            for &instruction_handle in body.block(block_handle).instructions() {
                dump.push_str(&format!(
                    "    {}\n",
                    self.dump_instruction(body, instruction_handle)
                ));
                for &result_handle in body.instruction(instruction_handle).results() {
                    dump.push_str(&dump_aliases(&mut aliases, result_handle));
                }
            }
        }

        assert!(
            aliases.is_empty(),
            "every alias target is a block parameter or an instruction result in the layout"
        );

        dump.push_str("}\n");
        dump
    }

    fn dump_block_header(&self, body: &MirBody<'db>, block_handle: BlockHandle) -> String {
        let mut parameters = Vec::new();
        for &parameter_handle in body.block(block_handle).parameters() {
            let ty = body.value(parameter_handle).ty();
            parameters.push(format!(
                "v{}: {}",
                parameter_handle.index(),
                ty.display(self.db)
            ));
        }
        if parameters.is_empty() {
            format!("Block{}:\n", block_handle.index())
        } else {
            format!(
                "Block{}({}):\n",
                block_handle.index(),
                parameters.join(", ")
            )
        }
    }

    fn dump_instruction(
        &self,
        body: &MirBody<'db>,
        instruction_handle: InstructionHandle,
    ) -> String {
        let instruction = body.instruction(instruction_handle);
        let text = match instruction.kind() {
            InstructionRef::Binary {
                operator,
                operand_handles,
            } => format!("Binary {operator:?} {}", dump_values(&operand_handles)),
            InstructionRef::Unary {
                operator,
                operand_handle,
            } => format!("Unary {operator:?} v{}", operand_handle.index()),
            InstructionRef::IntegerLiteral { value } => format!("IntegerLiteral {value}"),
            InstructionRef::BooleanLiteral { value } => format!("BooleanLiteral {value}"),
            InstructionRef::Tuple { element_handles } => {
                format!("Tuple({})", dump_values(element_handles))
            }
            InstructionRef::ExtractField {
                operand_handle,
                index,
            } => format!("ExtractField v{}.{index}", operand_handle.index()),
            InstructionRef::InsertField {
                operand_handles,
                index,
            } => format!(
                "InsertField v{}.{index}, v{}",
                operand_handles[0].index(),
                operand_handles[1].index()
            ),
            InstructionRef::Constant { constant } => {
                let name = Definition::Constant(constant).name(self.db).text(self.db);
                format!("Constant {name}")
            }
            InstructionRef::FunctionAddress { function } => {
                let name = Definition::Function(function).name(self.db).text(self.db);
                format!("FunctionAddress {name}")
            }
            InstructionRef::Call {
                function,
                argument_handles,
            } => {
                let name = Definition::Function(function).name(self.db).text(self.db);
                format!("Call {name}({})", dump_values(argument_handles))
            }
            InstructionRef::CallIndirect {
                callee_and_argument_handles,
            } => {
                let (callee_handle, argument_handles) =
                    callee_and_argument_handles.split_first().unwrap();
                format!(
                    "CallIndirect v{}({})",
                    callee_handle.index(),
                    dump_values(argument_handles)
                )
            }
            InstructionRef::Jump {
                destination_handle,
                block_argument_handles,
            } => format!(
                "Jump {}",
                dump_block_target(destination_handle, block_argument_handles)
            ),
            InstructionRef::ConditionalBranch {
                operand_handle,
                true_block_handle,
                true_block_argument_handles,
                false_block_handle,
                false_block_argument_handles,
            } => format!(
                "ConditionalBranch v{}, {}, {}",
                operand_handle.index(),
                dump_block_target(true_block_handle, true_block_argument_handles),
                dump_block_target(false_block_handle, false_block_argument_handles)
            ),
            InstructionRef::Return { output_handles } => {
                if output_handles.is_empty() {
                    "Return".to_string()
                } else {
                    format!("Return {}", dump_values(output_handles))
                }
            }
            InstructionRef::Unreachable => "Unreachable".to_string(),
        };

        let results = instruction.results();
        if results.is_empty() {
            text
        } else {
            format!("{} = {text}", dump_values(results))
        }
    }
}

/// Prints the aliases of `target_handle`, then forgets them so they're printed only once.
fn dump_aliases(
    aliases: &mut HashMap<SsaValueHandle, Vec<SsaValueHandle>>,
    target_handle: SsaValueHandle,
) -> String {
    let mut dump = String::new();
    for alias_handle in aliases.remove(&target_handle).unwrap_or_default() {
        dump.push_str(&format!(
            "    v{} -> v{}\n",
            alias_handle.index(),
            target_handle.index()
        ));
    }
    dump
}

fn dump_block_target(block_handle: BlockHandle, argument_handles: &[SsaValueHandle]) -> String {
    if argument_handles.is_empty() {
        format!("Block{}", block_handle.index())
    } else {
        format!(
            "Block{}({})",
            block_handle.index(),
            dump_values(argument_handles)
        )
    }
}

fn dump_values(value_handles: &[SsaValueHandle]) -> String {
    let values: Vec<String> = value_handles
        .iter()
        .map(|value_handle| format!("v{}", value_handle.index()))
        .collect();
    values.join(", ")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::db::BlueberryDatabase;

    #[test]
    fn test_mir_dump() {
        insta::glob!("snapshot_inputs", "**/*.bb", |path| {
            let input = fs::read_to_string(path).unwrap();
            let db = BlueberryDatabase::default();
            let file = SourceFileKey::new(&db, path.to_path_buf(), input);
            insta::assert_snapshot!(MirDumper::new(&db, file).dump());
        });
    }
}
