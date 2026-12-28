use std::path::Path;

use inkwell::OptimizationLevel;
use inkwell::module::Module;
use inkwell::support::LLVMString;
use inkwell::targets::{
    CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine,
};

/// Compiles `module` to machine code for the computer we're running on, and writes it to `path`.
pub(crate) fn write_object_file(module: &Module, path: &Path) -> Result<(), LLVMString> {
    // load LLVM's backend for this computer's CPU
    Target::initialize_native(&InitializationConfig::default()).unwrap();

    // name the computer to compile for (e.g., `arm64-apple-darwin27.3.0`)
    let triple = TargetMachine::get_default_triple();

    // create the target machine, which writes machine code for that computer
    let target_machine = Target::from_triple(&triple)
        .unwrap()
        .create_target_machine(
            &triple,
            "generic", // run on any CPU of this architecture, not only on this computer's
            "",        // no extra CPU features
            OptimizationLevel::Default, // how hard to try when picking instructions and registers
            RelocMode::PIC, // Linux links programs as position-independent by default
            CodeModel::Default,
        )
        .unwrap();

    // tell the module about that computer, including how it lays out types in memory
    module.set_triple(&triple);
    module.set_data_layout(&target_machine.get_target_data().get_data_layout());

    // write the object file
    target_machine.write_to_file(module, FileType::Object, path)
}
