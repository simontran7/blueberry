use std::collections::HashMap;
use std::fmt::Write;

use crate::core::common::handle_collections::Handle;
use crate::core::mir_construction::mir::{
    BlockHandle, InstructionHandle, InstructionRef, MirBody, ValueHandle,
};
use crate::core::mir_construction::mir_of;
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
        let mut out = String::new();
        for definition in all_definitions_of(self.db, self.file) {
            let body = mir_of(self.db, definition);
            match body {
                Some(body) => self.write_body(&mut out, definition, body),
                None => writeln!(
                    out,
                    "{} {} has errors",
                    keyword(definition),
                    name(self.db, definition)
                )
                .unwrap(),
            }
            out.push('\n');
        }
        out
    }

    fn signature_line(&self, definition: Definition<'db>, body: &MirBody<'db>) -> String {
        let name = name(self.db, definition);
        let parameters = body
            .signature
            .parameter_types
            .iter()
            .map(|&ty| ty.display(self.db).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let return_type = body.signature.return_type.display(self.db).to_string();
        format!("{name}({parameters}) -> {return_type}")
    }

    fn block_header(
        &self,
        out: &mut String,
        body: &MirBody<'db>,
        block: BlockHandle,
        indent: usize,
    ) {
        write!(out, "{:1$}Block{2}", "", indent - 4, block.index()).unwrap();

        let parameters = body.cfg.block(block).parameters();
        if !parameters.is_empty() {
            let mut rendered = Vec::new();
            for &parameter in parameters {
                let ty = body.cfg.value(parameter).ty();
                rendered.push(format!("v{}: {}", parameter.index(), ty.display(self.db)));
            }
            write!(out, "({})", rendered.join(", ")).unwrap();
        }
        writeln!(out, ":").unwrap();
    }

    fn instruction(
        &self,
        out: &mut String,
        body: &MirBody<'db>,
        instruction: InstructionHandle,
        indent: usize,
    ) {
        write!(out, "{:indent$}", "").unwrap();

        let view = body.cfg.instruction(instruction);

        let results = view.results();
        if !results.is_empty() {
            write!(out, "{} = ", join_values(results)).unwrap();
        }

        match view.as_instruction_ref() {
            InstructionRef::Binary {
                operator,
                operand_handles,
            } => {
                write!(
                    out,
                    "Binary {:?} v{}, v{}",
                    operator,
                    operand_handles[0].index(),
                    operand_handles[1].index()
                )
                .unwrap();
            }
            InstructionRef::Unary {
                operator,
                operand_handle,
            } => {
                write!(out, "Unary {:?} v{}", operator, operand_handle.index()).unwrap();
            }
            InstructionRef::IntegerLiteral { value } => {
                write!(out, "IntegerLiteral {value}").unwrap();
            }
            InstructionRef::Tuple { element_handles } => {
                write!(out, "Tuple({})", join_values(element_handles)).unwrap();
            }
            InstructionRef::ExtractField {
                operand_handle,
                index,
            } => {
                write!(out, "ExtractField v{}.{index}", operand_handle.index()).unwrap();
            }
            InstructionRef::InsertField {
                operand_handles,
                index,
            } => {
                write!(
                    out,
                    "InsertField v{}.{index}, v{}",
                    operand_handles[0].index(),
                    operand_handles[1].index()
                )
                .unwrap();
            }
            InstructionRef::BooleanLiteral { value } => {
                write!(out, "BooleanLiteral {value}").unwrap();
            }
            InstructionRef::Constant { constant } => {
                let name = name(self.db, Definition::Constant(constant));
                write!(out, "Constant {name}").unwrap();
            }
            InstructionRef::FunctionAddress { function } => {
                let name = name(self.db, Definition::Function(function));
                write!(out, "FunctionAddress {name}").unwrap();
            }
            InstructionRef::Call {
                function,
                argument_handles,
            } => {
                let name = name(self.db, Definition::Function(function));
                write!(out, "Call {name}({})", join_values(argument_handles)).unwrap();
            }
            InstructionRef::CallIndirect {
                callee_and_argument_handles,
            } => {
                let (callee_handle, argument_handles) =
                    callee_and_argument_handles.split_first().unwrap();
                write!(
                    out,
                    "CallIndirect v{}({})",
                    callee_handle.index(),
                    join_values(argument_handles)
                )
                .unwrap();
            }
            InstructionRef::Jump {
                destination_handle,
                block_argument_handles,
            } => {
                write!(out, "Jump ").unwrap();
                self.block_call(out, destination_handle, block_argument_handles);
            }
            InstructionRef::ConditionalBranch {
                operand_handle,
                true_block_handle,
                true_block_argument_handles,
                false_block_handle,
                false_block_argument_handles,
            } => {
                write!(out, "ConditionalBranch v{}, ", operand_handle.index()).unwrap();
                self.block_call(out, true_block_handle, true_block_argument_handles);
                write!(out, ", ").unwrap();
                self.block_call(out, false_block_handle, false_block_argument_handles);
            }
            InstructionRef::Return { output_handles } => {
                if output_handles.is_empty() {
                    write!(out, "Return").unwrap();
                } else {
                    write!(out, "Return {}", join_values(output_handles)).unwrap();
                }
            }
            InstructionRef::Unreachable => write!(out, "Unreachable").unwrap(),
        }
        writeln!(out).unwrap();
    }

    fn write_body(&self, out: &mut String, definition: Definition<'db>, body: &MirBody<'db>) {
        // spec line
        writeln!(
            out,
            "{} {} {{",
            keyword(definition),
            self.signature_line(definition, body)
        )
        .unwrap();

        // Instructions indent 4; block headers sit outdented 4 from that.
        let indent = 4;

        // immediate-target → values aliased directly to it
        let mut aliases = self.alias_map(body);

        // Iterate the layout, not the dfg — block order is the layout's
        // business.
        let mut first = true;
        for block in body.cfg.block_handles() {
            if !first {
                writeln!(out).unwrap();
            }
            first = false;
            self.write_block(out, body, &mut aliases, block, indent);
        }

        // Aliases whose target has no printed definition site (e.g. a
        // trivial merge resolved to an `Undefined` placeholder).
        if !aliases.is_empty() {
            writeln!(out).unwrap();
            writeln!(
                out,
                "{:1$}; aliases of otherwise-undefined values",
                "",
                indent.saturating_sub(4)
            )
            .unwrap();
            let mut targets: Vec<ValueHandle> = aliases.keys().copied().collect();
            targets.sort_by_key(Handle::index);
            for target in targets {
                self.write_value_aliases(out, &mut aliases, target, indent);
            }
        }

        writeln!(out, "}}").unwrap();
    }

    fn write_block(
        &self,
        out: &mut String,
        body: &MirBody<'db>,
        aliases: &mut HashMap<ValueHandle, Vec<ValueHandle>>,
        block: BlockHandle,
        indent: usize,
    ) {
        self.block_header(out, body, block, indent);

        for &parameter in body.cfg.block(block).parameters() {
            self.write_value_aliases(out, aliases, parameter, indent);
        }

        for instruction in body.cfg.block(block).instructions() {
            self.instruction(out, body, instruction, indent);
            for &result in body.cfg.instruction(instruction).results() {
                self.write_value_aliases(out, aliases, result, indent);
            }
        }
    }

    fn block_call(&self, out: &mut String, block: BlockHandle, args: &[ValueHandle]) {
        write!(out, "Block{}", block.index()).unwrap();
        if !args.is_empty() {
            write!(out, "({})", join_values(args)).unwrap();
        }
    }

    fn alias_map(&self, body: &MirBody<'db>) -> HashMap<ValueHandle, Vec<ValueHandle>> {
        let mut map: HashMap<ValueHandle, Vec<ValueHandle>> = HashMap::new();
        for value in body.cfg.ssa_handles() {
            if let Some(target) = body.cfg.value(value).alias_target() {
                map.entry(target).or_default().push(value);
            }
        }
        map
    }

    fn write_value_aliases(
        &self,
        out: &mut String,
        aliases: &mut HashMap<ValueHandle, Vec<ValueHandle>>,
        target: ValueHandle,
        indent: usize,
    ) {
        let mut todo_stack = vec![target];
        while let Some(target) = todo_stack.pop() {
            if let Some(list) = aliases.remove(&target) {
                for alias in list {
                    writeln!(
                        out,
                        "{:1$}v{2} -> v{3}",
                        "",
                        indent,
                        alias.index(),
                        target.index()
                    )
                    .unwrap();
                    todo_stack.push(alias);
                }
            }
        }
    }
}

fn keyword(definition: Definition<'_>) -> &'static str {
    match definition {
        Definition::Function(_) => "function",
        Definition::Constant(_) => "constant",
    }
}

fn name<'db>(db: &'db dyn crate::Db, definition: Definition<'db>) -> &'db str {
    definition.name(db).text(db)
}

fn join_values(values: &[ValueHandle]) -> String {
    values
        .iter()
        .map(|value| format!("v{}", value.index()))
        .collect::<Vec<_>>()
        .join(", ")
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
