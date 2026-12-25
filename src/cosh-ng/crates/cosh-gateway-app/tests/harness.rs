//! Verify the installed CLI contract without executing real Agent programs.

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::process::Command;

use serde_json::Value;

#[test]
fn discover_and_select_only_known_programs_without_launching_them() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    fs::create_dir(&bin).unwrap();
    for id in ["agy", "codex", "unrecognized", "gemini"] {
        let program = bin.join(id);
        fs::write(
            &program,
            "#!/bin/sh\ntouch_marker=1; echo $touch_marker > launched\n",
        )
        .unwrap();
        if id != "gemini" {
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let home = root.path().join("custom");
    let registry = home.join("cosh/harnesses.toml");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cosh-gateway"))
            .current_dir(root.path())
            .env("HOME", root.path())
            .env("COSH_HOME", &home)
            .env("PATH", &bin)
            .args(args)
            .args(["--output", "jsonl"])
            .output()
            .unwrap()
    };
    assert!(run(&["list"]).status.success());
    assert!(!registry.exists());
    let output = run(&["discover", "--default", "agy"]);
    assert!(output.status.success(), "{:?}", output);
    let event: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(event["event"], "harnesses");
    assert_eq!(event["registry"]["default"], "agy");
    assert_eq!(event["registry"]["programs"].as_object().unwrap().len(), 2);
    assert_eq!(
        event["registry"]["programs"]["agy"],
        bin.join("agy").to_str().unwrap()
    );
    assert_eq!(registry.metadata().unwrap().permissions().mode() & 0o077, 0);
    let before = fs::read(&registry).unwrap();
    assert!(!run(&["use", "unknown"]).status.success());
    assert!(!run(&["discover", "--default", "gemini"]).status.success());
    assert_eq!(fs::read(&registry).unwrap(), before);
    assert!(run(&["use", "codex"]).status.success());
    assert!(run(&["discover"]).status.success());
    let list: Value = serde_json::from_slice(&run(&["list"]).stdout).unwrap();
    assert_eq!(list["registry"]["default"], "codex");
    assert!(run(&["use", "auto"]).status.success());
    let list: Value = serde_json::from_slice(&run(&["list"]).stdout).unwrap();
    assert!(list["registry"]["default"].is_null());
    assert!(!root.path().join("launched").exists());
    assert!(!root.path().join(".copilot-shell").exists());
}

#[test]
fn discovery_preserves_incompatible_registries_and_rejects_links() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join(".copilot-shell/cosh");
    fs::create_dir_all(&state).unwrap();
    let registry = state.join("harnesses.toml");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_cosh-gateway"))
            .env("HOME", root.path())
            .env_remove("COSH_HOME")
            .env("PATH", ".")
            .arg("discover")
            .output()
            .unwrap()
    };
    assert!(run().status.success());
    assert!(registry.is_file());
    let future = "version = 42\n[programs]\n";
    fs::write(&registry, future).unwrap();
    assert!(!run().status.success());
    assert_eq!(fs::read_to_string(&registry).unwrap(), future);
    fs::rename(&registry, state.join("other")).unwrap();
    symlink("other", &registry).unwrap();
    assert!(!run().status.success());
    assert!(registry.is_symlink());
}
