use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io;
use std::path::Path as FilePath;

use crate::core::semantic_analysis::imports_of;
use crate::core::source_file_key::SourceFileKey;

#[salsa::input(singleton, debug)]
pub(crate) struct ModuleMap {
    #[returns(ref)]
    pub(crate) files: BTreeMap<ModulePath, SourceFileKey>,
    /// Modules whose file exists but can't be read, with the reason.
    #[returns(ref)]
    pub(crate) unreadable: BTreeMap<ModulePath, String>,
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
        Ok(Self::new(db, files, unreadable))
    }

    /// Creates the module map of the project at `project_root` from only the files reachable from
    /// `entry_path` (a path relative to `project_root`).
    ///
    /// # Errors
    ///
    /// Returns an error if the entry file can't be read.
    pub(crate) fn load_reachable(
        db: &dyn crate::Db,
        project_root: &FilePath,
        entry_path: &FilePath,
    ) -> io::Result<Self> {
        let entry_absolute_path = project_root.join(entry_path);
        let entry_contents = fs::read_to_string(&entry_absolute_path)?;
        let entry_file = SourceFileKey::new(db, entry_absolute_path, entry_contents);

        let mut files = BTreeMap::new();
        files.insert(ModulePath::from_file_path(entry_path), entry_file);
        let mut unreadable = BTreeMap::new();
        let mut queue = VecDeque::from([entry_file]);

        while let Some(current_file) = queue.pop_front() {
            for import_path in imports_of(db, current_file).paths() {
                let segments: Vec<String> = import_path
                    .segments(db)
                    .iter()
                    .map(|segment| segment.text(db).to_string())
                    .collect();
                let file_path = project_root.join(format!("{}.bb", segments.join("/")));
                let module_path = ModulePath::new(segments.into_boxed_slice());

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

        Ok(Self::new(db, files, unreadable))
    }
}

impl ModulePath {
    pub(crate) fn new(segments: Box<[String]>) -> Self {
        Self(segments)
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
}
