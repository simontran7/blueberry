use crate::core::semantic_analysis::ast_lowering::nodes;

#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) struct ImportList<'db> {
    paths: Box<[nodes::Path<'db>]>,
}

impl<'db> ImportList<'db> {
    pub(crate) fn new(paths: Box<[nodes::Path<'db>]>) -> Self {
        Self { paths }
    }

    pub(crate) fn paths(&self) -> &[nodes::Path<'db>] {
        &self.paths
    }
}
