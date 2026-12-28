use std::path::Path;
use std::process::Command;

/// Links the object file at `object_path` into a program at `program_path`. `cc`, the system's C
/// compiler, runs the linker for us, because it knows where the system's libraries are.
pub(crate) fn link(object_path: &Path, program_path: &Path) -> Result<(), String> {
    let output = Command::new("cc")
        .arg(object_path)
        .arg("-o")
        .arg(program_path)
        .output()
        .map_err(|error| format!("can't run `cc`: {error}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(reason.trim_end().to_string())
    }
}
