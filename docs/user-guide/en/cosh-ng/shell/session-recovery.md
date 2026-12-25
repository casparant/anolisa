# Session Recovery

[中文版](../../../zh/cosh-ng/shell/session-recovery.md)

With the cosh-core adapter, `cosh` can resume an Agent conversation saved for the current workspace. Recovery restores the messages available to the model; it does not restore terminal processes, old terminal output, approval cards, or other transient UI state.

## Use an agy conversation

In an open enhanced Shell, type `/harness discover` to refresh the shared
registry. This replaces the saved paths and clears an unavailable default.
Use `/harness` to choose, or enter `/harness agy` or `/harness native` directly.
Switching preserves the Shell process, working directory, environment and
each assistant's conversation. It does not change the shared preference.
Wait for active requests and approvals to finish before switching.

Use an authenticated Antigravity CLI with `agy acp --stdio` support. In a
terminal with both commands on PATH, run:

```bash
cosh agent discover --default agy
cosh
```

The first natural-language prompt in the new enhanced Shell creates a
native agy conversation. Ordinary Shell commands do not create one.
Each subsequent prompt resumes the same UUID. The adapter sends the
prompt and working directory, without adding terminal history or output.
Use `/session status` to see the ID, or `/session new` to detach without
deleting the conversation. Use `agy conversations list` for the history.
After closing cosh, run `cosh --resume <UUID>` or `agy --resume <UUID>`.
Inside cosh, `/session resume <UUID>` selects a conversation for the next
prompt. A failed resume does not retry as a new conversation.

agy owns authentication, models, tools and persistence. cosh asks for a
one-time decision on supported ACP permission requests. It cannot gate
operations that agy performs without requesting permission. Core's
session picker, compaction and automatic failure analysis do not apply.

Explicit Shell adapter settings such as `COSH_SHELL_ADAPTER` and
`[shell].adapter_default` take precedence. For one Shell, use
`COSH_SHELL_ADAPTER=agy cosh` after discovery. Run `cosh agent use auto`
and reopen cosh to clear the shared preference.

## Resume a session

The following commands and recovery rules describe the cosh-core adapter.

Open the picker or select a known session UUID:

```bash
cosh --resume
cosh --resume 2d711642-b726-4b04-8d2a-8a0470f4ed24
```

You can also manage sessions from the prompt:

| Command | Use |
|---|---|
| `/session` | Open the current workspace's session picker. |
| `/session list` | List a bounded page with complete session UUIDs. |
| `/session list --all` | List sessions from every workspace under the same storage root. |
| `/session resume <id>` | Select one session by UUID. |
| `/session new` (`/new`) | Start a new Agent conversation without deleting the old record. |
| `/session status` | Show the selected and active session state. |
| `/session clear <id>...` | Confirm and clear the listed sessions. |
| `/session clear --all` | Confirm and clear all clearable sessions. |

Selecting a session does not call the model. Recovery starts with the next Agent request. If recovery fails, the shell remains usable; refresh the list, retry, or start a new session.

## Workspace and safety boundaries

- A session belongs to the canonical workspace where it was created. `/session list --all` can show sessions from other workspaces, but `resume` refuses a scope mismatch and never changes your working directory.
- Only healthy, current-workspace entries can be resumed. Damaged or incompatible entries can be identified and cleared after confirmation.
- Clear operations always confirm the exact IDs or count. The selected session and active provider session are protected and are skipped by clear-all requests.
- The default persistence root is `~/.copilot-shell/cosh-core/sessions/`. Set `session.persist_dir` to change it or `session.auto_persist = false` to keep sessions only for the current `cosh` process.

In the picker, use `Up`/`Down` or `j`/`k` to move, `Enter` to resume, `Space` to mark entries, `d` then `y` to confirm clearing, and `Esc` or `Ctrl+C` to cancel.
