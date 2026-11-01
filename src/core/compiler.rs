use std::io;
use std::path::Path as FilePath;

pub use crate::core::common::diagnostic::{Diagnostic, DiagnosticLabel, LabelKind};
pub use crate::core::common::text_range::{AbsoluteTextRange, TextOffset};
pub use crate::core::db::BlueberryDatabase;
pub use crate::core::source_file_key::SourceFileKey;

use crate::core::lexical_analysis::token_stream_dumper::TokenDumper;
use crate::core::lexical_analysis::{lexical_diagnostics_of, tokens_of};
use crate::core::mir_construction::mir_dumper::MirBodyDumper;
use crate::core::module_map::{ModuleMap, ModulePath};
use crate::core::semantic_analysis::ast_lowering::dumper::{DumpTypes, HirBodyDumper};
use crate::core::semantic_analysis::{
    all_definitions_of, definition_diagnostics_of, duplicate_definition_diagnostics_of,
    import_diagnostics_of, imports_of, module_file_of,
};
use crate::core::syntactic_analysis::cst::cst_dumper::CstDumper;
use crate::core::syntactic_analysis::{cst_of, syntax_diagnostics_of};

pub struct Compiler<'db> {
    db: &'db dyn crate::Db,
}

impl<'db> Compiler<'db> {
    pub fn new(db: &'db dyn crate::Db) -> Self {
        Self { db }
    }

    pub fn load_modules(db: &dyn crate::Db, root: &FilePath) -> io::Result<()> {
        ModuleMap::load(db, root).map(|_| ())
    }

    pub fn file(&self, relative_path: &FilePath) -> Option<SourceFileKey> {
        let modules = ModuleMap::try_get(self.db)?;
        let module_path = ModulePath::from_file_path(relative_path);
        modules.files(self.db).get(&module_path).copied()
    }

    /// Returns `file`, then every file it imports, directly or not, each once.
    pub fn files_reachable_from(&self, file: SourceFileKey) -> Vec<SourceFileKey> {
        let mut files = vec![file];
        let mut index = 0;
        while let Some(&current) = files.get(index) {
            index += 1;
            for &path in imports_of(self.db, current).paths() {
                if let Some(imported) = *module_file_of(self.db, path)
                    && !files.contains(&imported)
                {
                    files.push(imported);
                }
            }
        }
        files
    }

    pub fn path(&self, file: SourceFileKey) -> &'db FilePath {
        file.path(self.db)
    }

    pub fn contents(&self, file: SourceFileKey) -> &'db str {
        file.contents(self.db)
    }

    pub fn lexical_diagnostics(&self, file: SourceFileKey) -> Vec<Diagnostic> {
        lexical_diagnostics_of(self.db, file).to_vec()
    }

    pub fn syntax_diagnostics(&self, file: SourceFileKey) -> Vec<Diagnostic> {
        syntax_diagnostics_of(self.db, file).to_vec()
    }

    pub fn semantic_diagnostics(&self, file: SourceFileKey) -> Vec<Diagnostic> {
        let mut diagnostics = import_diagnostics_of(self.db, file);
        diagnostics.extend(duplicate_definition_diagnostics_of(self.db, file));
        for definition in all_definitions_of(self.db, file) {
            diagnostics.extend(
                definition_diagnostics_of(self.db, definition)
                    .iter()
                    .cloned(),
            );
        }
        diagnostics
    }

    pub fn dump_tokens(&self, file: SourceFileKey) -> String {
        TokenDumper::new(
            file.contents(self.db),
            tokens_of(self.db, file).as_ref().clone(),
        )
        .dump()
    }

    pub fn dump_cst(&self, file: SourceFileKey) -> String {
        CstDumper::new(cst_of(self.db, file)).dump()
    }

    pub fn dump_hir(&self, file: SourceFileKey) -> String {
        HirBodyDumper::dump_file(self.db, file, DumpTypes::Include)
    }

    pub fn dump_mir(&self, file: SourceFileKey) -> String {
        MirBodyDumper::dump_file(self.db, file).unwrap()
    }
}
