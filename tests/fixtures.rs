//! Runs cordl on every fixture, with each backend:
//!
//! ```sh
//! git submodule update --init
//! cargo test
//! cargo test --no-default-features --features cpp,json,rust,il2cpp_v31 # only v31
//! ```

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use common::{Fixture, fixtures};

/// Runs `command`, and returns its output if it fails.
fn run(command: &mut Command) -> Result<(), String> {
    let output = command.output().map_err(|e| format!("{command:?}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let (stdout, stderr) =
        (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    Err(format!("{command:?}: {}\n{stdout}\n{stderr}", output.status))
}

/// Runs cordl on a fixture, and returns the directory it ran in.
fn generate(fixture: &Fixture, target: &str) -> Result<PathBuf, String> {
    let output = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&fixture.name).join(target);
    if output.exists() {
        fs::remove_dir_all(&output).unwrap();
    }
    fs::create_dir_all(&output).unwrap();

    let mut cordl = Command::new(env!("CARGO_BIN_EXE_cordl"));
    cordl.current_dir(&output).env("RUST_LOG", "warn");
    cordl.arg("--metadata").arg(&fixture.metadata);
    cordl.arg("--libil2cpp").arg(&fixture.library);
    #[cfg(feature = "rust")]
    cordl.arg("--skip-clippy");
    run(cordl.arg(target)).map(|()| output)
}

/// Checks every fixture before it fails, to show all the ones that are wrong.
fn check_all(check: impl Fn(&Fixture) -> Result<(), String>) {
    let failures: Vec<String> = fixtures()
        .filter_map(|fixture| {
            let error = check(&fixture).err()?;
            Some(format!("== {}\n{error}", fixture.name))
        })
        .collect();
    assert!(failures.is_empty(), "{} fixtures failed\n{}", failures.len(), failures.join("\n"));
}

#[cfg(feature = "cpp")]
#[test]
fn cpp() {
    check_all(|fixture| {
        let output = generate(fixture, "cpp")?;
        assert!(output.join("codegen/include").exists());
        Ok(())
    });
}

#[cfg(feature = "json")]
#[test]
fn json() {
    check_all(|fixture| {
        let output = generate(fixture, "single-json")?;
        let json = fs::read(output.join("cordl.json")).unwrap();
        let output = generate(fixture, "single-json")?;
        match fs::read(output.join("cordl.json")).unwrap() == json {
            true => Ok(()),
            false => Err("The output isn't the same on every run".to_owned()),
        }
    });
}

/// Also compiles the bindings, and compares their layouts with the ones in
/// the binary.
#[cfg(feature = "rust")]
#[test]
fn rust() {
    check_all(|fixture| {
        let output = generate(fixture, "rust")?;
        run(Command::new("cargo")
            .args(["test", "--no-fail-fast"])
            .current_dir(output.join("codegen-rs/layout-tests"))
            // The generated crate picks its own toolchain.
            .env_remove("RUSTUP_TOOLCHAIN")
            // Shared, to build the dependencies once.
            .env("CARGO_TARGET_DIR", Path::new(env!("CARGO_TARGET_TMPDIR")).join("layout-tests")))
    });
}
