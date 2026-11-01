use std::path::{Path, PathBuf};
use std::time::Instant;

use blueberry::core::compiler::{BlueberryDatabase, Compiler, Diagnostic, SourceFileKey};
use clap::ValueEnum;

use crate::batch::diagnostic_render::render_diagnostic;

/// What to compile, and what to print along the way.
pub struct CompileOptions {
    /// The `.bb` file to compile, whose directory is the project's root
    pub path: PathBuf,
    /// The stages whose output to print, for the compiled file
    pub emit: Vec<EmitKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ValueEnum)]
pub enum EmitKind {
    Tokens,
    Cst,
    Hir,
    Mir,
    #[value(hide = true)]
    LlvmIr,
}

pub fn build(_options: &CompileOptions) {
    todo!();
}

pub fn run(_options: &CompileOptions) {
    todo!()
}

pub fn check(options: &CompileOptions) {
    compile(options);
}

fn compile(options: &CompileOptions) {
    // intialize
    let start = Instant::now();
    let file_stem = options.path.file_stem().unwrap().to_string_lossy();
    let db = BlueberryDatabase::default();

    // ---- Scanning ----
    let (compiler, entry, files) = load(&db, &options.path);

    // ---- Lexical Analysis ----
    if options.emit.contains(&EmitKind::Tokens) {
        println!("{}", compiler.dump_tokens(entry));
    }
    if report(&compiler, &files, |file| compiler.lexical_diagnostics(file)) {
        std::process::exit(1);
    }

    // ---- Syntactic Analysis ----
    if options.emit.contains(&EmitKind::Cst) {
        println!("{}", compiler.dump_cst(entry));
    }
    if report(&compiler, &files, |file| compiler.syntax_diagnostics(file)) {
        std::process::exit(1);
    }

    // ---- Semantic Analysis ----
    if options.emit.contains(&EmitKind::Hir) {
        print!("{}", compiler.dump_hir(entry));
    }
    let has_semantic_errors = report(&compiler, &files, |file| {
        let mut diagnostics = compiler.semantic_diagnostics(file);
        diagnostics.sort_by_key(|diagnostic| diagnostic.range.start());
        diagnostics
    });
    if has_semantic_errors {
        std::process::exit(1);
    }

    // ---- MIR Construction ----
    if options.emit.contains(&EmitKind::Mir) {
        print!("{}", compiler.dump_mir(entry));
    }

    // print compile time
    println!(
        "Compiled {file_stem} in {:.2}s",
        start.elapsed().as_secs_f64()
    );
}

/// Loads the project around `path`, returning the compiler, the compiled file, then the compiled
/// file and every file it imports, each named by its path relative to the root.
fn load<'db>(
    db: &'db BlueberryDatabase,
    path: &Path,
) -> (Compiler<'db>, SourceFileKey, Vec<(SourceFileKey, String)>) {
    let root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if let Err(error) = Compiler::load_modules(db, root) {
        eprintln!(
            "Error reading directory {}: {}",
            root.to_string_lossy(),
            error
        );
        std::process::exit(1);
    }
    let compiler = Compiler::new(db);
    let Some(entry) = compiler.file(Path::new(path.file_name().unwrap())) else {
        eprintln!("Error reading file {}", path.to_string_lossy());
        std::process::exit(1);
    };
    let mut files = Vec::new();
    for file in compiler.files_reachable_from(entry) {
        let path = compiler.path(file);
        let name = path.strip_prefix(root).unwrap_or(path).with_extension("");
        files.push((file, name.to_string_lossy().into_owned()));
    }
    (compiler, entry, files)
}

/// Renders a stage's diagnostics in every file, returning whether there were any.
fn report(
    compiler: &Compiler,
    files: &[(SourceFileKey, String)],
    diagnostics_of: impl Fn(SourceFileKey) -> Vec<Diagnostic>,
) -> bool {
    let mut has_diagnostics = false;
    for (file, name) in files {
        for diagnostic in diagnostics_of(*file) {
            render_diagnostic(diagnostic, name, compiler.contents(*file));
            has_diagnostics = true;
        }
    }
    has_diagnostics
}
