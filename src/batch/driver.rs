use std::path::Path;
use std::time::Instant;

use blueberry::core::compiler::{BlueberryDatabase, Compiler};

use crate::batch::diagnostic_reporter::{DiagnosticReporter, Stage};
use crate::cli::EmitKind;

pub fn build(_path: &Path, _emit: &[EmitKind]) {
    todo!();
}

pub fn run(_path: &Path, _emit: &[EmitKind]) {
    todo!()
}

pub fn check(path: &Path, emit: &[EmitKind]) {
    compile(path, emit);
}

fn compile(path: &Path, emit: &[EmitKind]) {
    // intialize
    let start = Instant::now();
    let file_stem = path.file_stem().unwrap().to_string_lossy();
    let db = BlueberryDatabase::default();
    let path = std::path::absolute(path).unwrap();
    let project_root = path.parent().unwrap();
    let entry_path = Path::new(path.file_name().unwrap());
    let compiler = match Compiler::load_reachable(&db, project_root, entry_path) {
        Ok(compiler) => compiler,
        Err(error) => {
            eprintln!("Error reading file {}: {}", path.display(), error);
            std::process::exit(1);
        }
    };
    let entry_file = compiler.file(entry_path).unwrap();
    let reporter = DiagnosticReporter::new(&compiler, project_root, entry_file);

    // ---- Lexical Analysis ----
    if emit.contains(&EmitKind::Tokens) {
        println!("{}", compiler.dump_tokens(entry_file));
    }
    if reporter.report(Stage::Lexical) {
        std::process::exit(1);
    }

    // ---- Syntactic Analysis ----
    if emit.contains(&EmitKind::Cst) {
        println!("{}", compiler.dump_cst(entry_file));
    }
    if reporter.report(Stage::Syntax) {
        std::process::exit(1);
    }

    // ---- Semantic Analysis ----
    if emit.contains(&EmitKind::Hir) {
        print!("{}", compiler.dump_hir(entry_file));
    }
    if reporter.report(Stage::Semantic) {
        std::process::exit(1);
    }

    // ---- MIR Construction ----
    if emit.contains(&EmitKind::Mir) {
        print!("{}", compiler.dump_mir(entry_file));
    }

    // print compile time
    println!(
        "Compiled {file_stem} in {:.2}s",
        start.elapsed().as_secs_f64()
    );
}
