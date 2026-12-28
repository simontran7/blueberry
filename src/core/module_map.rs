use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io;
use std::path::Path as FilePath;

use crate::core::semantic_analysis::ast_lowering::nodes;
use crate::core::semantic_analysis::imports_of;
use crate::core::source_file_key::SourceFileKey;

#[salsa::input(singleton, debug)]
pub(crate) struct ModuleMap {
    /// The file the program starts from. `None` if a whole folder was loaded, because then no file
    /// was chosen as the start.
    #[returns(copy)]
    pub(crate) root_file: Option<SourceFileKey>,
    #[returns(ref)]
    files: BTreeMap<ModulePath, SourceFileKey>,
    /// Modules whose file exists but can't be read, with the reason.
    #[returns(ref)]
    unreadable: BTreeMap<ModulePath, String>,
}

/// A module path's segments, e.g. `["a", "b"]` for an import declaration `import a::b;`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ModulePath(Box<[String]>);

impl ModuleMap {
    /// Creates the module map of the project at `project_root` (the directory of the compiled
    /// file): reads every `.bb` file under `project_root`, and names each one after its path from
    /// `project_root` (e.g., `shapes/circle.bb` becomes `shapes::circle`).
    ///
    /// # Errors
    ///
    /// Returns an error if a directory under `project_root` can't be read. A file that can't be
    /// read is recorded as unreadable instead.
    pub(crate) fn load_all(db: &dyn crate::Db, project_root: &FilePath) -> io::Result<Self> {
        let mut files = BTreeMap::new();
        let mut unreadable = BTreeMap::new();
        let mut directories = vec![project_root.to_path_buf()];
        while let Some(directory) = directories.pop() {
            for entry in fs::read_dir(&directory)? {
                let path = entry?.path();
                if path.is_dir() {
                    directories.push(path);
                } else if path.extension().is_some_and(|extension| extension == "bb") {
                    let module_path =
                        ModulePath::from_file_path(path.strip_prefix(project_root).unwrap());
                    match fs::read_to_string(&path) {
                        Ok(contents) => {
                            files.insert(module_path, SourceFileKey::new(db, path, contents));
                        }
                        Err(error) => {
                            unreadable.insert(module_path, error.to_string());
                        }
                    }
                }
            }
        }
        Ok(Self::new(db, None, files, unreadable))
    }

    /// Creates the module map of the project at `project_root` from only the files reachable from
    /// `root_file_path` (a path relative to `project_root`).
    ///
    /// # Errors
    ///
    /// Returns an error if the root file can't be read.
    pub(crate) fn load_reachable(
        db: &dyn crate::Db,
        project_root: &FilePath,
        root_file_path: &FilePath,
    ) -> io::Result<Self> {
        let root_file_absolute_path = project_root.join(root_file_path);
        let root_file_contents = fs::read_to_string(&root_file_absolute_path)?;
        let root_file = SourceFileKey::new(db, root_file_absolute_path, root_file_contents);

        let mut files = BTreeMap::new();
        files.insert(ModulePath::from_file_path(root_file_path), root_file);
        let mut unreadable = BTreeMap::new();
        let mut queue = VecDeque::from([root_file]);

        while let Some(current_file) = queue.pop_front() {
            for import_path in imports_of(db, current_file).paths() {
                let module_path = ModulePath::from_import_path(db, *import_path);
                let file_path = project_root.join(module_path.file_path());

                if files.contains_key(&module_path) || unreadable.contains_key(&module_path) {
                    continue;
                }

                match fs::read_to_string(&file_path) {
                    Ok(contents) => {
                        let file = SourceFileKey::new(db, file_path, contents);
                        files.insert(module_path, file);
                        queue.push_back(file);
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => {
                        unreadable.insert(module_path, error.to_string());
                    }
                }
            }
        }

        Ok(Self::new(db, Some(root_file), files, unreadable))
    }

    pub(crate) fn file(self, db: &dyn crate::Db, path: &ModulePath) -> Option<SourceFileKey> {
        self.files(db).get(path).copied()
    }

    /// Returns the path of the module that `file` is, the opposite of [`Self::file`].
    pub(crate) fn path(self, db: &dyn crate::Db, file: SourceFileKey) -> Option<&ModulePath> {
        self.files(db)
            .iter()
            .find_map(|(path, &candidate)| (candidate == file).then_some(path))
    }

    /// Why the file of the module at `path` can't be read, if it exists but can't be.
    pub(crate) fn read_error<'db>(
        self,
        db: &'db dyn crate::Db,
        path: &ModulePath,
    ) -> Option<&'db str> {
        self.unreadable(db).get(path).map(String::as_str)
    }
}

impl ModulePath {
    pub(crate) fn from_import_path<'db>(db: &'db dyn crate::Db, path: nodes::Path<'db>) -> Self {
        Self(
            path.segments(db)
                .iter()
                .map(|segment| segment.text(db).to_string())
                .collect(),
        )
    }

    pub(crate) fn from_file_path(relative: &FilePath) -> Self {
        Self(
            relative
                .with_extension("")
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect(),
        )
    }

    pub(crate) fn segments(&self) -> &[String] {
        &self.0
    }

    /// The path of the module's file, relative to the project root (e.g., `shapes/circle.bb` for
    /// `shapes::circle`).
    pub(crate) fn file_path(&self) -> String {
        format!("{}.bb", self.0.join("/"))
    }
}
