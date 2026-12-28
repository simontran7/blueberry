use std::collections::{HashSet, VecDeque};
use std::io;
use std::path::Path as FilePath;

pub use crate::core::common::diagnostic::{Diagnostic, DiagnosticCode, DiagnosticLabel, LabelKind};
pub use crate::core::common::text_range::{AbsoluteTextRange, TextOffset};
pub use crate::core::db::BlueberryDatabase;
pub use crate::core::source_file_key::SourceFileKey;

use crate::core::lexical_analysis::token_stream_dumper::TokenDumper;
use crate::core::lexical_analysis::{lexical_diagnostics_of, tokens_of};
use crate::core::mir_construction::mir_dumper::MirDumper;
use crate::core::module_map::{ModuleMap, ModulePath};
use crate::core::semantic_analysis::ast_lowering::hir_dumper::HirDumper;
use crate::core::semantic_analysis::{imports_of, module_of, semantic_diagnostics_of};
use crate::core::syntactic_analysis::cst::cst_dumper::CstDumper;
use crate::core::syntactic_analysis::{cst_of, syntax_diagnostics_of};

pub struct Compiler<'db> {
    db: &'db dyn crate::Db,
}

impl<'db> Compiler<'db> {
    /// Loads every module under `project_root`.
    ///
    /// # Errors
    ///
    /// Returns an error if a directory under `project_root` can't be read.
    pub fn load_all(db: &'db dyn crate::Db, project_root: &FilePath) -> io::Result<Self> {
        ModuleMap::load_all(db, project_root)?;
        Ok(Self { db })
    }

    /// Loads only `root_file_path` (a path relative to `project_root`) and the files it imports,
    /// directly or not.
    ///
    /// # Errors
    ///
    /// Returns an error if the root file can't be read.
    pub fn load_reachable(
        db: &'db dyn crate::Db,
        project_root: &FilePath,
        root_file_path: &FilePath,
    ) -> io::Result<Self> {
        ModuleMap::load_reachable(db, project_root, root_file_path)?;
        Ok(Self { db })
    }

    /// Finds a file by its path relative to the project root.
    #[must_use]
    pub fn file(&self, relative_path: &FilePath) -> Option<SourceFileKey> {
        let modules = ModuleMap::try_get(self.db)?;
        let module_path = ModulePath::from_file_path(relative_path);
        modules.file(self.db, &module_path)
    }

    /// Returns `file`, then every file it imports, directly or not, each once.
    #[must_use]
    pub fn reachable_files_from(&self, file: SourceFileKey) -> Vec<SourceFileKey> {
        let mut reachable_files = Vec::new();
        let mut queue = VecDeque::from([file]);
        let mut visited = HashSet::from([file]);

        while let Some(current_file) = queue.pop_front() {
            reachable_files.push(current_file);
            for path in imports_of(self.db, current_file).paths() {
                if let Some(imported_file) = module_of(self.db, *path)
                    && !visited.contains(imported_file)
                {
                    visited.insert(*imported_file);
                    queue.push_back(*imported_file);
                }
            }
        }

        reachable_files
    }

    #[must_use]
    pub fn path(&self, file: SourceFileKey) -> &'db FilePath {
        file.path(self.db)
    }

    #[must_use]
    pub fn contents(&self, file: SourceFileKey) -> &'db str {
        file.contents(self.db)
    }

    #[must_use]
    pub fn lexical_diagnostics(&self, file: SourceFileKey) -> Vec<Diagnostic> {
        lexical_diagnostics_of(self.db, file).to_vec()
    }

    #[must_use]
    pub fn syntax_diagnostics(&self, file: SourceFileKey) -> Vec<Diagnostic> {
        syntax_diagnostics_of(self.db, file).to_vec()
    }

    #[must_use]
    pub fn semantic_diagnostics(&self, file: SourceFileKey) -> Vec<Diagnostic> {
        semantic_diagnostics_of(self.db, file)
    }

    #[must_use]
    pub fn dump_tokens(&self, file: SourceFileKey) -> String {
        TokenDumper::new(
            file.contents(self.db),
            tokens_of(self.db, file).as_ref().clone(),
        )
        .dump()
    }

    #[must_use]
    pub fn dump_cst(&self, file: SourceFileKey) -> String {
        CstDumper::new(cst_of(self.db, file)).dump()
    }

    #[must_use]
    pub fn dump_hir(&self, file: SourceFileKey) -> String {
        HirDumper::new(self.db, file).dump()
    }

    #[must_use]
    pub fn dump_mir(&self, file: SourceFileKey) -> String {
        MirDumper::new(self.db, file).dump()
    }
}
