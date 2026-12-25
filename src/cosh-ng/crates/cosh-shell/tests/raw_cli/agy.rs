//! Drive the registered agy adapter through the normal Shell input path.
use super::*;

const FIRST: &str = "11111111-1111-4111-8111-111111111111";
const SECOND: &str = "22222222-2222-4222-8222-222222222222";

#[test]
fn agy_registry_routes_only_prompts_and_reuses_native_ids() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let program = dir.join("agy");
    write_executable(
        &program,
        r#"#!/usr/bin/env python3
import json, os, sys
assert sys.argv[1:] == ['acp', '--stdio']
log = os.path.join(os.environ['COSH_HOME'], 'frames')
def send(**frame):
    print(json.dumps(dict(jsonrpc='2.0', **frame)), flush=True)
for line in sys.stdin:
    req = json.loads(line)
    method = req['method']
    params = req['params']
    with open(log, 'a') as f:
        f.write(line)
    if method == 'initialize':
        result = dict(protocolVersion=1, agentCapabilities=dict(sessionCapabilities=dict(resume={})))
    elif method == 'session/new':
        count = open(log).read().count('session/new')
        sid = ['11111111-1111-4111-8111-111111111111', '22222222-2222-4222-8222-222222222222'][count-1]
        result = dict(sessionId=sid)
    elif method == 'session/resume':
        sid = params['sessionId']
        result = dict(sessionId=sid)
    elif method == 'session/prompt':
        assert params['sessionId'] == sid
        count = open(log).read().count('session/prompt')
        if count == 2:
            send(id=101, method='session/request_permission', params=dict(
                sessionId=sid, toolCall=dict(toolCallId='read-1', rawInput=dict(path='fixture.txt')),
                options=[dict(kind='allow_once', optionId='one'), dict(kind='allow_always', optionId='all')]))
            reply = json.loads(sys.stdin.readline())
            assert reply['id'] == 101
            assert reply['result']['outcome'] == dict(outcome='selected', optionId='one')
        send(method='session/update', params=dict(sessionId=sid,
            update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text',text='REPLY%d' % count))))
        result = dict(stopReason='end_turn')
    else:
        raise AssertionError(method)
    send(id=req['id'], result=result)
"#,
    );
    let state = dir.join("cosh");
    let project = dir.join("project");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&state).unwrap();
    let registry = state.join("harnesses.toml");
    fs::write(
        &registry,
        format!(
            "version = 1\ndefault = 'agy'\n[programs]\nagy = '{}'\n",
            program.display()
        ),
    )
    .unwrap();
    fs::set_permissions(registry, fs::Permissions::from_mode(0o600)).unwrap();
    let home = dir.to_str().unwrap();
    let run = |args: &[&str], steps: &[(&str, &[u8])]| {
        run_raw_cli_with_args_env_current_dir_and_marker_input(
            if cfg!(target_os = "macos") {
                "--shell=zsh"
            } else {
                "--shell=bash"
            },
            args,
            &[
                ("HOME", home),
                ("COSH_HOME", home),
                ("COSH_CORE_PATH", "/bin/sh"),
                ("COSH_SHELL_STARTUP_BANNER", "0"),
            ],
            dir,
            steps,
        )
    };
    run(
        &[],
        &[
            ("cosh-osc$", b"cd project && printf 'SHELL_%s\\n' ONLY\n"),
            ("SHELL_ONLY", b""),
            ("cosh-osc$", "请回答第一个问题\n".as_bytes()),
            ("REPLY1", b""),
            ("cosh-osc$", b"/harness native\n"),
            ("This Shell now uses native", b"/harness\n"),
            ("Harness for this Shell", b"\x1b[B\r"),
            ("This Shell now uses agy", b""),
            (FIRST, b""),
            ("cosh-osc$", "请回答第二个问题\n".as_bytes()),
            ("fixture.txt", b"\r"),
            ("REPLY2", b""),
            ("cosh-osc$", b"/session status\n"),
            (FIRST, b"/session new\n"),
            ("Fresh session", "请开始新的对话\n".as_bytes()),
            ("REPLY3", b""),
            ("cosh-osc$", b"exit\n"),
        ],
    );
    run(
        &["--resume", FIRST],
        &[
            ("Session selected", "请继续之前的讨论\n".as_bytes()),
            ("REPLY4", b""),
            ("cosh-osc$", b"exit\n"),
        ],
    );
    let frames = fs::read_to_string(dir.join("frames")).unwrap();
    assert!(!frames.contains("SHELL_ONLY"));
    let messages: Vec<serde_json::Value> = frames
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(messages.len(), 12);
    assert_eq!(
        messages[1]["params"]["cwd"],
        project.canonicalize().unwrap().to_str().unwrap()
    );
    for (turn, (method, id)) in messages.as_chunks::<3>().0.iter().zip([
        ("session/new", FIRST),
        ("session/resume", FIRST),
        ("session/new", SECOND),
        ("session/resume", FIRST),
    ]) {
        assert_eq!(turn[1]["method"], method);
        assert_eq!(turn[2]["params"]["sessionId"], id);
    }
    assert_eq!(
        messages[2]["params"]["prompt"][0]["text"],
        "请回答第一个问题"
    );
}
