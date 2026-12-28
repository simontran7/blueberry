use std::path::Path;
use std::time::Instant;

use inkwell::context::Context;
use inkwell::module::Module;

use crate::batch::code_generation::mir_lowerer::MirLowerer;
use crate::batch::code_generation::object_file::write_object_file;
use crate::batch::diagnostic_reporter::{DiagnosticReporter, Stage};
use crate::cli::EmitKind;
use crate::core::compiler::{BlueberryDatabase, Compiler, SourceFileKey};

/// Compiles the program that starts from the file at `path`, and writes its object file to the current
/// directory.
pub fn build(path: &Path, emit: &[EmitKind]) {
    let start = Instant::now();
    let name = path.file_stem().unwrap().to_string_lossy();
    let db = BlueberryDatabase::default();
    let context = Context::create();

    let files = analyze(&db, path, emit);

    // code generation
    let module = lower_to_llvm(&db, &context, &name, &files, emit);
    let object_path = format!("{name}.o");
    if let Err(error) = write_object_file(&module, Path::new(&object_path)) {
        eprintln!("Error writing file {object_path}: {error}");
        std::process::exit(1);
    }

    // link

    println!(
        "Finished building {name} in {:.2}s",
        start.elapsed().as_secs_f64()
    );
}

pub fn run(_path: &Path, _emit: &[EmitKind]) {
    todo!()
}

/// Reports the errors in the program that starts from the file at `path`, without writing any files.
pub fn check(path: &Path, emit: &[EmitKind]) {
    let start = Instant::now();
    let name = path.file_stem().unwrap().to_string_lossy();
    let db = BlueberryDatabase::default();

    let files = analyze(&db, path, emit);
    if emit.contains(&EmitKind::LlvmIr) {
        lower_to_llvm(&db, &Context::create(), &name, &files, emit);
    }

    println!("Compiled {name} in {:.2}s", start.elapsed().as_secs_f64());
}

/// Loads the file at `path` and every file it imports, and returns them. If any has errors, reports
/// them and exits.
fn analyze(db: &BlueberryDatabase, path: &Path, emit: &[EmitKind]) -> Vec<SourceFileKey> {
    let path = std::path::absolute(path).unwrap();
    let project_root = path.parent().unwrap();
    let root_file_path = Path::new(path.file_name().unwrap());
    let compiler = match Compiler::load_reachable(db, project_root, root_file_path) {
        Ok(compiler) => compiler,
        Err(error) => {
            eprintln!("Error reading file {}: {}", path.display(), error);
            std::process::exit(1);
        }
    };
    let root_file = compiler.file(root_file_path).unwrap();
    let reporter = DiagnosticReporter::new(&compiler, project_root, root_file);

    // ---- Lexical Analysis ----
    if emit.contains(&EmitKind::Tokens) {
        println!("{}", compiler.dump_tokens(root_file));
    }
    if reporter.report(Stage::Lexical) {
        std::process::exit(1);
    }

    // ---- Syntactic Analysis ----
    if emit.contains(&EmitKind::Cst) {
        println!("{}", compiler.dump_cst(root_file));
    }
    if reporter.report(Stage::Syntax) {
        std::process::exit(1);
    }

    // ---- Semantic Analysis ----
    if emit.contains(&EmitKind::Hir) {
        print!("{}", compiler.dump_hir(root_file));
    }
    if reporter.report(Stage::Semantic) {
        std::process::exit(1);
    }

    // ---- MIR Construction ----
    if emit.contains(&EmitKind::Mir) {
        print!("{}", compiler.dump_mir(root_file));
    }

    compiler.reachable_files_from(root_file)
}

/// Lowers a program's `files` into one LLVM module, called `name`.
fn lower_to_llvm<'ctx>(
    db: &BlueberryDatabase,
    context: &'ctx Context,
    name: &str,
    files: &[SourceFileKey],
    emit: &[EmitKind],
) -> Module<'ctx> {
    let module = MirLowerer::new(db, context, name).lower(files);
    if emit.contains(&EmitKind::LlvmIr) {
        print!("{}", module.print_to_string().to_string());
    }
    module
}
