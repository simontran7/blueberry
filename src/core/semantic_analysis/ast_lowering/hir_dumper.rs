use std::sync::Arc;

use crate::core::common::text_range::TextOffset;
use crate::core::semantic_analysis::ast_lowering::nodes::{
    self, ExpressionHandle, HirNodeRanges, HirNodeStore, StatementHandle, TypeExpressionHandle,
};
use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
use crate::core::semantic_analysis::type_checking::type_checker::BodySemantics;
use crate::core::semantic_analysis::{
    block_definitions_of, body, signature, top_level_definitions_of,
};
use crate::core::source_file_key::SourceFileKey;

pub(crate) struct HirDumper<'db> {
    db: &'db dyn crate::Db,
    file: SourceFileKey,
}

struct BodyDump<'db> {
    body: &'db nodes::Body<'db>,
    semantics: Arc<BodySemantics<'db>>,
    ranges: Arc<HirNodeRanges>,
    anchor: TextOffset,
}

struct Node {
    label: String,
    children: Box<[Node]>,
}

impl<'db> HirDumper<'db> {
    pub(crate) fn new(db: &'db dyn crate::Db, file: SourceFileKey) -> Self {
        Self { db, file }
    }

    pub(crate) fn dump(&self) -> String {
        let mut dump = String::new();

        for (index, definition) in top_level_definitions_of(self.db, self.file)
            .definitions()
            .iter()
            .enumerate()
        {
            if index > 0 {
                dump.push('\n');
            }
            self.dump_definition(*definition).write(&mut dump);
        }

        dump
    }

    fn dump_definition(&self, definition: Definition<'db>) -> Node {
        let signature = signature::hir_of(self.db, definition);
        let body_dump = &BodyDump {
            body: body::hir_of(self.db, definition),
            semantics: body::semantics_of(self.db, definition).clone(),
            ranges: body::ranges_of(self.db, definition),
            anchor: definition.anchor(self.db),
        };
        let body = body_dump.body;
        let store = signature.store();
        let name = signature.name().text(self.db);
        let label = match &signature.kind {
            nodes::SignatureKind::Function(function) => {
                let parameters: Vec<String> = body
                    .parameter_handles
                    .iter()
                    .zip(&function.parameter_annotation_handles)
                    .map(|(binding_handle, annotation_handle)| {
                        format!(
                            "{}: {}",
                            body.store()
                                .local_binding(*binding_handle)
                                .name()
                                .text(self.db),
                            self.dump_type_expression(store, *annotation_handle)
                        )
                    })
                    .collect();
                let returns = match function.return_type_annotation {
                    Some(annotation_handle) => format!(
                        " -> {}",
                        self.dump_type_expression(store, annotation_handle)
                    ),
                    None => String::new(),
                };
                format!("function {name}({}){returns}", parameters.join(", "))
            }
            nodes::SignatureKind::Constant(constant) => {
                let ty = match constant.annotation {
                    Some(annotation_handle) => {
                        format!(": {}", self.dump_type_expression(store, annotation_handle))
                    }
                    None => String::new(),
                };
                format!("constant {name}{ty}")
            }
        };

        Node::new(
            label,
            vec![self.dump_expression(body_dump, body.root_handle)],
        )
    }

    fn dump_statement(&self, body_dump: &BodyDump<'db>, statement_handle: StatementHandle) -> Node {
        let store = body_dump.body.store();
        let mut children = Vec::new();
        let label = match store.statement(statement_handle) {
            nodes::Statement::Let {
                name_handle,
                annotation_handle,
                initializer_handle,
            } => {
                let binding = store.local_binding(*name_handle);
                let ty = body_dump
                    .semantics
                    .local_binding_type(*name_handle)
                    .display(self.db);
                let mut name_children = vec![Node::leaf(format!("type: `{ty}`"))];
                if binding.mutable {
                    name_children.push(Node::leaf("mutable: true"));
                }
                let name_range = body_dump
                    .ranges
                    .local_binding_absolute_range(*name_handle, body_dump.anchor);
                name_children.push(Node::leaf(format!("range: {name_range}")));
                children.push(Node::new(
                    format!("name: `{}`", binding.name.text(self.db)),
                    name_children,
                ));

                if let Some(annotation_handle) = annotation_handle {
                    let text = self.dump_type_expression(store, *annotation_handle);
                    let annotation_range = body_dump
                        .ranges
                        .type_expression_absolute_range(*annotation_handle, body_dump.anchor);
                    children.push(Node::new(
                        format!("annotation: `{text}`"),
                        vec![Node::leaf(format!("range: {annotation_range}"))],
                    ));
                }

                children.push(Node::new(
                    "initializer",
                    vec![self.dump_expression(body_dump, *initializer_handle)],
                ));

                "Let"
            }
            nodes::Statement::Expression {
                expression_handle,
                has_semicolon,
            } => {
                children.push(self.dump_expression(body_dump, *expression_handle));

                if *has_semicolon {
                    "Expression;"
                } else {
                    "Expression"
                }
            }
            nodes::Statement::Definition => "Definition",
        };

        let range = body_dump
            .ranges
            .statement_absolute_range(statement_handle, body_dump.anchor);
        children.push(Node::leaf(format!("range: {range}")));

        Node::new(label, children)
    }

    fn dump_expression(
        &self,
        body_dump: &BodyDump<'db>,
        expression_handle: ExpressionHandle,
    ) -> Node {
        let store = body_dump.body.store();
        let mut children = Vec::new();
        let kind = match store.expression(expression_handle) {
            nodes::Expression::Integer {
                magnitude: Some(magnitude),
            } => {
                children.push(Node::leaf(format!("value: `{magnitude}`")));
                "Integer"
            }
            nodes::Expression::Integer { magnitude: None } => {
                children.push(Node::leaf("value: too large"));
                "Integer"
            }
            nodes::Expression::Boolean(value) => {
                children.push(Node::leaf(format!("value: `{value}`")));
                "Boolean"
            }
            nodes::Expression::Path(path) => {
                children.push(Node::leaf(format!("name: `{}`", path.display(self.db))));
                "Path"
            }
            nodes::Expression::Tuple { element_run } => {
                for element_handle in store.expression_handles(*element_run) {
                    children.push(self.dump_expression(body_dump, *element_handle));
                }
                "Tuple"
            }
            nodes::Expression::Field {
                receiver_handle,
                name,
            } => {
                if let Some(name) = name {
                    children.push(Node::leaf(format!("name: `{}`", name.text(self.db))));
                }
                children.push(Node::new(
                    "receiver",
                    vec![self.dump_expression(body_dump, *receiver_handle)],
                ));
                "Field"
            }
            nodes::Expression::Error => "Error",
            nodes::Expression::If {
                condition_handle,
                then_branch_handle,
                else_branch_handle,
            } => {
                children.push(Node::new(
                    "condition",
                    vec![self.dump_expression(body_dump, *condition_handle)],
                ));
                children.push(Node::new(
                    "then_branch",
                    vec![self.dump_expression(body_dump, *then_branch_handle)],
                ));
                if let Some(else_branch_handle) = else_branch_handle {
                    children.push(Node::new(
                        "else_branch",
                        vec![self.dump_expression(body_dump, *else_branch_handle)],
                    ));
                }
                "If"
            }
            nodes::Expression::Block {
                block_key,
                statement_run,
                tail_handle,
            } => {
                for statement_handle in store.statement_handles(*statement_run) {
                    children.push(self.dump_statement(body_dump, *statement_handle));
                }
                if let Some(tail_handle) = tail_handle {
                    children.push(Node::new(
                        "tail",
                        vec![self.dump_expression(body_dump, *tail_handle)],
                    ));
                }
                if let Some(block_key) = block_key {
                    let definitions = block_definitions_of(self.db, *block_key);
                    if !definitions.definitions().is_empty() {
                        let mut definition_nodes = Vec::new();
                        for definition in definitions.definitions() {
                            definition_nodes.push(self.dump_definition(*definition));
                        }
                        children.push(Node::new("definitions", definition_nodes));
                    }
                }
                "Block"
            }
            nodes::Expression::Loop {
                source,
                body_handle: loop_body_handle,
            } => {
                children.push(Node::leaf(format!("source: `{source}`")));
                children.push(Node::new(
                    "body",
                    vec![self.dump_expression(body_dump, *loop_body_handle)],
                ));
                "Loop"
            }
            nodes::Expression::Call {
                callee_handle,
                argument_run,
            } => {
                children.push(Node::new(
                    "callee",
                    vec![self.dump_expression(body_dump, *callee_handle)],
                ));
                for argument_handle in store.expression_handles(*argument_run) {
                    children.push(Node::new(
                        "argument",
                        vec![self.dump_expression(body_dump, *argument_handle)],
                    ));
                }
                "Call"
            }
            nodes::Expression::Continue => "Continue",
            nodes::Expression::Break { value_handle } => {
                if let Some(value_handle) = value_handle {
                    children.push(self.dump_expression(body_dump, *value_handle));
                }
                "Break"
            }
            nodes::Expression::Return { value_handle } => {
                if let Some(value_handle) = value_handle {
                    children.push(self.dump_expression(body_dump, *value_handle));
                }
                "Return"
            }
            nodes::Expression::UnaryOperation {
                operand_handle,
                operator,
            } => {
                children.push(Node::leaf(format!("operator: `{operator}`")));
                children.push(Node::new(
                    "operand",
                    vec![self.dump_expression(body_dump, *operand_handle)],
                ));
                "Unary"
            }
            nodes::Expression::BinaryOperation {
                lhs_handle,
                operator,
                rhs_handle,
            } => {
                if let Some(operator) = operator {
                    children.push(Node::leaf(format!("operator: `{operator}`")));
                }
                children.push(Node::new(
                    "lhs",
                    vec![self.dump_expression(body_dump, *lhs_handle)],
                ));
                children.push(Node::new(
                    "rhs",
                    vec![self.dump_expression(body_dump, *rhs_handle)],
                ));
                "Binary"
            }
            nodes::Expression::Assignment {
                target_handle,
                value_handle,
            } => {
                children.push(Node::new(
                    "target",
                    vec![self.dump_expression(body_dump, *target_handle)],
                ));
                children.push(Node::new(
                    "value",
                    vec![self.dump_expression(body_dump, *value_handle)],
                ));
                "Assignment"
            }
        };

        let ty = body_dump
            .semantics
            .expression_type(expression_handle)
            .display(self.db);
        let range = body_dump
            .ranges
            .expression_absolute_range(expression_handle, body_dump.anchor);
        children.push(Node::leaf(format!("range: {range}")));

        Node::new(format!("{kind}: `{ty}`"), children)
    }

    fn dump_type_expression(
        &self,
        store: &HirNodeStore<'db>,
        type_expression_handle: TypeExpressionHandle,
    ) -> String {
        match store.type_expression(type_expression_handle) {
            nodes::TypeExpression::Path(path) => path.display(self.db).to_string(),
            nodes::TypeExpression::Tuple(element_run) => {
                let elements: Vec<String> = store
                    .type_expression_handles(*element_run)
                    .iter()
                    .map(|element_handle| self.dump_type_expression(store, *element_handle))
                    .collect();
                if elements.len() == 1 {
                    format!("({},)", elements[0])
                } else {
                    format!("({})", elements.join(", "))
                }
            }
            nodes::TypeExpression::Error => "{error}".to_string(),
        }
    }
}

impl Node {
    fn leaf(label: impl Into<String>) -> Self {
        Self::new(label, Vec::new())
    }

    fn new(label: impl Into<String>, children: Vec<Node>) -> Self {
        Self {
            label: label.into(),
            children: children.into_boxed_slice(),
        }
    }

    fn write(&self, out: &mut String) {
        out.push_str(&self.label);
        out.push('\n');
        self.write_children("", out);
    }

    fn write_children(&self, prefix: &str, out: &mut String) {
        let last = self.children.len().saturating_sub(1);
        for (index, child) in self.children.iter().enumerate() {
            let is_last = index == last;
            out.push_str(prefix);
            out.push_str(if is_last { "└─ " } else { "├─ " });
            out.push_str(&child.label);
            out.push('\n');
            let child_prefix = format!("{prefix}{}", if is_last { "   " } else { "│  " });
            child.write_children(&child_prefix, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::db::BlueberryDatabase;

    #[test]
    fn test_hir_dump() {
        insta::glob!(
            "../../syntactic_analysis/snapshot_inputs",
            "**/*.bb",
            |path| {
                let input = fs::read_to_string(path).unwrap();
                let db = BlueberryDatabase::default();
                let file = SourceFileKey::new(&db, path.to_path_buf(), input);
                insta::assert_snapshot!(HirDumper::new(&db, file).dump());
            }
        );
    }
}
