//! Live harness selection must not replace the PTY or change shared defaults.
use super::*;

#[test]
fn harness_discovery_selection_and_cancel_preserve_shell_state() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let gateway = dir.join("cosh-gateway");
    write_executable(
        &gateway,
        r#"#!/bin/sh
test "$*" = "discover --output jsonl" || exit 2
mkdir -p "$COSH_HOME/cosh"
printf 'version = 1\ndefault = "codex"\n[programs]\nagy = "%s/agy"\ncodex = "%s/codex"\n' "$COSH_HOME" "$COSH_HOME" > "$COSH_HOME/cosh/harnesses.toml"
chmod 600 "$COSH_HOME/cosh/harnesses.toml"
printf '%s\n' '{"event":"harnesses","registry":{"programs":{"agy":"test","codex":"test"}}}'
"#,
    );
    let agy = dir.join("agy");
    write_executable(&agy, "#!/bin/sh\ntouch \"$COSH_HOME/started\"\nexit 1\n");
    write_executable(&dir.join("codex"), "#!/bin/sh\nexit 1\n");
    let output = run_raw_cli_with_args_env_current_dir_and_marker_input(
        "agy",
        &[],
        &[
            ("COSH_HOME", dir.to_str().unwrap()),
            ("COSH_GATEWAY_EXECUTABLE", gateway.to_str().unwrap()),
            ("COSH_CORE_PATH", "/bin/sh"),
            ("COSH_SHELL_STARTUP_BANNER", "0"),
            ("PATH", "/usr/bin:/bin"),
        ],
        dir,
        &[
            ("cosh-osc$", b"export SWITCH_MARK=retained\n"),
            ("cosh-osc$", b"/harness agy\n"),
            ("agy unavailable", b""),
            ("cosh-osc$", b"/harness discover\n"),
            ("Registered: agy, codex", b"/harness agy\n"),
            ("Already using agy", b"/harness\n"),
            ("Harness for this Shell", b"\x1b"),
            ("cosh-osc$", b"/harness agy\n"),
            ("Already using agy", b"/harness native\n"),
            (
                "This Shell now uses native",
                b"printf 'shell-%s\\n' \"$SWITCH_MARK\"\n",
            ),
            ("shell-retained", b"exit\n"),
        ],
    );
    assert!(!output.contains("No pending question"), "{output}");
    assert!(!dir.join("started").exists());
    let registry = fs::read_to_string(dir.join("cosh/harnesses.toml")).unwrap();
    assert!(registry.contains("default = \"codex\""));
}

#[test]
fn unavailable_harness_preserves_the_current_adapter() {
    let home = tempfile::tempdir().unwrap();
    // Exercise native Readline routing too, including macOS Bash 3.2.
    fs::write(home.path().join(".bashrc"), "PS1='harness-test$ '\n").unwrap();
    let output = run_raw_cli_with_args_env_current_dir_and_marker_input(
        "fake",
        &["--shell", "bash"],
        &[
            ("HOME", home.path().to_str().unwrap()),
            ("COSH_SHELL_ISOLATED", "0"),
            ("COSH_HOME", home.path().to_str().unwrap()),
            ("COSH_CORE_PATH", "/missing/cosh-core"),
            ("COSH_SHELL_STARTUP_BANNER", "0"),
            ("PATH", "/usr/bin:/bin"),
        ],
        home.path(),
        &[
            ("harness-test$", b"/harness native\n"),
            ("native unavailable", b"/harness agy\n"),
            ("agy unavailable", b"/harness\n"),
            ("Harness for this Shell", b"\x1b"),
            ("harness-test$", b"exit\n"),
        ],
    );
    assert!(output.contains("Harness for this Shell · fake"), "{output}");
}
