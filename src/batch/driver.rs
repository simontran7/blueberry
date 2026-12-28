use std::path::Path;
use std::process::Command;
use std::time::Instant;

use ariadne::{Color, Fmt};
use inkwell::context::Context;
use inkwell::module::Module;

use crate::batch::code_generation::mir_lowerer::MirLowerer;
use crate::batch::code_generation::object_file::write_object_file;
use crate::batch::diagnostic_reporter::{DiagnosticReporter, Stage};
use crate::batch::linker::link;
use crate::cli::EmitKind;
use crate::core::compiler::{BlueberryDatabase, Compiler, SourceFileKey};
use crate::core::semantic_analysis;

/// Builds the program that starts from the file at `path`, and writes it to the current directory.
///
/// # Panics
///
/// Panics if `path` has no file name (e.g., `..`).
pub fn build(path: &Path, emit: &[EmitKind]) {
    let start = Instant::now();
    let program_name = path.file_stem().unwrap().to_string_lossy();

    build_program(path, emit, Path::new(&*program_name));

    println!(
        "Finished building {program_name} in {:.2}s",
        start.elapsed().as_secs_f64()
    );
}

/// Builds the program that starts from the file at `path`, runs it, and exits with its exit code.
///
/// # Panics
///
/// Panics if `path` has no file name (e.g., `..`).
pub fn run(path: &Path, emit: &[EmitKind]) {
    let program_name = path.file_stem().unwrap().to_string_lossy();
    let program_path =
        std::env::temp_dir().join(format!("{}-{}", program_name, std::process::id()));

    build_program(path, emit, &program_path);

    let result = Command::new(&program_path).status();
    let _ = std::fs::remove_file(&program_path); // if this fails, the system clears it eventually

    match result {
        Ok(status) => match status.code() {
            Some(exit_code) => std::process::exit(exit_code),
            // it didn't return from `main`, e.g., because it trapped
            None => exit_with_error(&format!("{program_name} crashed\n{status}")),
        },
        Err(error) => exit_with_error(&format!("can't run {program_name}\n{error}")),
    }
}

/// Reports the errors in the program that starts from the file at `path`, without writing files.
///
/// # Panics
///
/// Panics if `path` has no file name (e.g., `..`).
pub fn check(path: &Path, emit: &[EmitKind]) {
    let start = Instant::now();
    let program_name = path.file_stem().unwrap().to_string_lossy();
    let db = BlueberryDatabase::default();

    let files = analyze(&db, path, emit);
    if emit.contains(&EmitKind::LlvmIr) {
        lower_to_llvm(&db, &Context::create(), &program_name, &files, emit);
    }

    println!(
        "Compiled {program_name} in {:.2}s",
        start.elapsed().as_secs_f64()
    );
}

/// Builds the program that starts from the file at `path`, and writes it to `program_path`.
fn build_program(path: &Path, emit: &[EmitKind], program_path: &Path) {
    let program_name = path.file_stem().unwrap().to_string_lossy();
    let db = BlueberryDatabase::default();
    let context = Context::create();

    let files = analyze(&db, path, emit);
    if semantic_analysis::main_function_of(&db).is_none() {
        exit_with_error(&format!(
            "{} has no `main` function to start from",
            path.display()
        ));
    }

    // code generation
    let module = lower_to_llvm(&db, &context, &program_name, &files, emit);
    // only the linker needs the object file, so it's temporary. The process ID keeps two builds
    // that run at the same time from sharing one.
    let object_path =
        std::env::temp_dir().join(format!("{}-{}.o", program_name, std::process::id()));
    if let Err(error) = write_object_file(&module, &object_path) {
        exit_with_error(&format!(
            "can't write {}\n{}",
            object_path.display(),
            error.to_string()
        ));
    }

    // linking
    let link_result = link(&object_path, program_path);
    let _ = std::fs::remove_file(&object_path); // if this fails, the system clears it eventually
    if let Err(error) = link_result {
        exit_with_error(&format!("can't link {program_name}\n{error}"));
    }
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
            exit_with_error(&format!("can't read {}\n{error}", path.display()));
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

/// Lowers a program's `files` into one LLVM module, called `program_name`.
fn lower_to_llvm<'ctx>(
    db: &BlueberryDatabase,
    context: &'ctx Context,
    program_name: &str,
    files: &[SourceFileKey],
    emit: &[EmitKind],
) -> Module<'ctx> {
    let module = MirLowerer::new(db, context, program_name).lower(files);
    if emit.contains(&EmitKind::LlvmIr) {
        print!("{}", module.print_to_string().to_string());
    }
    module
}

/// Prints an error that isn't about a place in the source code, and exits.
fn exit_with_error(message: &str) -> ! {
    eprintln!("{} {message}", "Error:".fg(Color::Red));
    std::process::exit(1);
}
