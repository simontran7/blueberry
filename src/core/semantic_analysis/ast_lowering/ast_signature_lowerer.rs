use crate::core::common::symbol::Symbol;
use crate::core::semantic_analysis::ast_lowering::hir_node_store_builder::HirNodeStoreBuilder;
use crate::core::semantic_analysis::ast_lowering::nodes::{
    self, HirNodeRanges, TypeExpressionHandle,
};
use crate::core::semantic_analysis::ast_lowering::{path_lowering, type_expression_lowering};
use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
use crate::core::syntactic_analysis::cst::RedToken;
use crate::core::syntactic_analysis::cst::ast::{self, AstNode};

pub(crate) struct AstSignatureLowerer<'db> {
    db: &'db dyn crate::Db,
    builder: HirNodeStoreBuilder<'db>,
}

impl<'db> AstSignatureLowerer<'db> {
    pub(crate) fn new(db: &'db dyn crate::Db, owner: Definition<'db>) -> Self {
        Self {
            db,
            builder: HirNodeStoreBuilder::new(owner.anchor(db)),
        }
    }

    pub(crate) fn lower_function(
        mut self,
        function: &ast::FunctionDefinition,
    ) -> (nodes::Signature<'db>, HirNodeRanges) {
        let name = self.lower_name(function.name());

        let mut parameter_annotation_handles = Vec::new();
        if let Some(parameter_list) = function.parameter_list() {
            for parameter in parameter_list.parameters() {
                let annotation_handle = match parameter.type_annotation() {
                    Some(annotation) => self.lower_type_expression(&annotation),
                    None => self
                        .builder
                        .add_type_expression(nodes::TypeExpression::Error, parameter.red()),
                };
                parameter_annotation_handles.push(annotation_handle);
            }
        }

        let return_type_annotation = function
            .return_type_annotation()
            .map(|annotation| self.lower_type_expression(&annotation));

        let (store, ranges) = self.builder.finish();
        let signature = nodes::Signature {
            name,
            store,
            kind: nodes::SignatureKind::Function(nodes::FunctionSignature {
                parameter_annotation_handles: parameter_annotation_handles.into_boxed_slice(),
                return_type_annotation,
            }),
        };
        (signature, ranges)
    }

    pub(crate) fn lower_constant(
        mut self,
        constant: &ast::ConstantDefinition,
    ) -> (nodes::Signature<'db>, HirNodeRanges) {
        let name = self.lower_name(constant.name());

        let annotation = constant
            .type_annotation()
            .map(|annotation| self.lower_type_expression(&annotation));

        let (store, ranges) = self.builder.finish();
        let signature = nodes::Signature {
            name,
            store,
            kind: nodes::SignatureKind::Constant(nodes::ConstantSignature { annotation }),
        };
        (signature, ranges)
    }

    fn lower_name(&self, name: Option<RedToken>) -> Symbol<'db> {
        let Some(name) = name else {
            unreachable!("a definition without a name is never collected, so it's never lowered");
        };
        path_lowering::lower_name(self.db, &name)
    }

    fn lower_type_expression(
        &mut self,
        type_expression: &ast::TypeExpression,
    ) -> TypeExpressionHandle {
        type_expression_lowering::lower_type_expression(self.db, &mut self.builder, type_expression)
    }
}
