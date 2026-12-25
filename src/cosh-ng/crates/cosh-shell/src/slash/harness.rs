//! Switch the interactive Shell's adapter without replacing the PTY or the shared preference.

use crate::adapter::CoshCoreAdapter;
use crate::runtime::controller::pending_card_capture;
use crate::runtime::prelude::*;
use crate::runtime::question_terminal::clear_active_question_panel;
use crate::runtime::state::ContinuityState;
use crate::slash::panel::render_notice_panel;
use crate::slash::prompt::write_shell_prompt;
use crate::slash::session::panel::session_management_idle;

#[derive(Default)]
pub(crate) struct HarnessState {
    picker: Option<Picker>,
    parked: Option<Box<Conversation>>,
}

// Each adapter keeps its own provider binding and follow-up context.
struct Conversation {
    adapter: AdapterInstance,
    continuity: ContinuityState,
    model: Option<String>,
}

struct Picker {
    id: String,
    selected: usize,
}

const CHOICES: [&str; 3] = ["native", "agy", "discover"];

fn label(adapter: &AdapterInstance) -> &'static str {
    match adapter {
        AdapterInstance::CoshCore(_) => "native",
        _ => adapter.name(),
    }
}

fn idle(state: &InlineState) -> bool {
    session_management_idle(state)
        && state.agent_run.queued_requests.is_empty()
        && !state.control.shell_busy()
        && state.control.shell_handoff().pending_front().is_none()
        && !state.auth.ecs_trial.is_blocking()
        && pending_card_capture(state).is_none()
}

pub(super) fn busy<W: Write>(state: &InlineState, output: &mut W) -> std::io::Result<()> {
    render_notice_panel(
        output,
        "Harness",
        vec![state.i18n().t(MessageId::SessionBusyBody).into()],
        None,
    )
}

pub(super) fn command<W: Write>(
    argument: &str,
    adapter: &mut AdapterInstance,
    state: &mut InlineState,
    output: &mut W,
) -> std::io::Result<bool> {
    let zh = state.language == Language::ZhCn;
    if !idle(state) {
        busy(state, output)?;
        return Ok(true);
    }
    let body = match argument {
        "" => {
            state.harness.picker = Some(Picker {
                id: format!("harness-{}", uuid::Uuid::new_v4()),
                selected: usize::from(matches!(adapter, AdapterInstance::Agy(_))),
            });
            render_picker(adapter, state, output)?;
            return Ok(false);
        }
        "discover" => discover(zh),
        "native" | "agy" => switch(argument, adapter, state, zh),
        _ => vec!["/harness [discover|agy|native]".into()],
    };
    render_notice_panel(output, "Harness", body, None)?;
    Ok(true)
}

fn discover(zh: bool) -> Vec<String> {
    let result = super::task::run_gateway(&["discover", "--output", "jsonl"], None)
        .ok()
        .and_then(|out| serde_json::from_slice::<serde_json::Value>(&out.stdout).ok());
    let Some(programs) = result
        .as_ref()
        .and_then(|data| data["registry"]["programs"].as_object())
    else {
        return vec![if zh {
            "探测失败，请运行 cosh agent discover 查看详情。"
        } else {
            "Discovery failed. Run cosh agent discover for details."
        }
        .into()];
    };
    let mut ids: Vec<_> = programs.keys().map(String::as_str).collect();
    ids.sort_unstable();
    let summary = if ids.is_empty() {
        if zh {
            "未找到可用的 Agent CLI。".into()
        } else {
            "No Agent CLIs found.".into()
        }
    } else if zh {
        format!("已登记：{}", ids.join(", "))
    } else {
        format!("Registered: {}", ids.join(", "))
    };
    vec![
        summary,
        if zh {
            "当前终端未切换。输入 /harness 选择助手。"
        } else {
            "Current Shell unchanged. Use /harness to select an assistant."
        }
        .into(),
    ]
}

fn switch(
    target: &str,
    active: &mut AdapterInstance,
    state: &mut InlineState,
    zh: bool,
) -> Vec<String> {
    let unavailable = || {
        vec![if zh {
            format!("{target} 不可用，已保留当前助手。请检查安装并运行 /harness discover。")
        } else {
            format!("{target} unavailable. Current assistant unchanged. Check installation and run /harness discover.")
        }]
    };
    if label(active) == target {
        if !active.prepare_harness() {
            return unavailable();
        }
        return vec![if zh {
            format!("当前已使用 {target}")
        } else {
            format!("Already using {target}")
        }];
    }
    let parked = &mut state.harness.parked;
    let mut next = parked
        .take_if(|saved| label(&saved.adapter) == target)
        .unwrap_or_else(|| {
            let adapter = match target {
                "agy" => adapter_for_kind(AdapterKind::Agy),
                _ => AdapterInstance::CoshCore(CoshCoreAdapter::default().with_model_call(true)),
            };
            Box::new(Conversation {
                adapter,
                continuity: Default::default(),
                model: None,
            })
        });
    if !next.adapter.prepare_harness() {
        *parked = Some(next);
        return unavailable();
    }
    std::mem::swap(active, &mut next.adapter);
    std::mem::swap(&mut state.continuity, &mut next.continuity);
    std::mem::swap(&mut state.personalization.foreground_model, &mut next.model);
    *parked = Some(next);
    state.control.remember_selectable_commands(Vec::new(), None);
    state.agent_run.pending_turn_extension = None;
    state.startup_auth = Default::default();
    let mut body = vec![if zh {
        format!("当前终端已切换到 {target}")
    } else {
        format!("This Shell now uses {target}")
    }];
    if let Some(id) = active.committed_session_id() {
        body.push(format!("Session: {id}"));
    }
    body
}

pub(crate) fn capture(state: &InlineState) -> Option<RawInputCapture> {
    let picker = state.harness.picker.as_ref()?;
    Some(RawInputCapture::Question {
        id: picker.id.clone(),
        option_count: CHOICES.len(),
        selected: picker.selected,
        allow_free_text: false,
        multiple: false,
        secret: false,
    })
}

fn render_picker<W: Write>(
    adapter: &AdapterInstance,
    state: &mut InlineState,
    output: &mut W,
) -> std::io::Result<()> {
    let Some(picker) = &state.harness.picker else {
        return Ok(());
    };
    let zh = state.language == Language::ZhCn;
    let title = if zh {
        format!("当前终端的助手 · {}", label(adapter))
    } else {
        format!("Harness for this Shell · {}", label(adapter))
    };
    let options = [
        "native · cosh-core".to_owned(),
        "agy · Antigravity (ACP)".to_owned(),
        if zh {
            "探测本机 Agent CLI"
        } else {
            "Discover local Agent CLIs"
        }
        .to_owned(),
    ];
    let renderer = RatatuiInlineRenderer::for_terminal().with_language(state.language);
    let height = renderer.write_question_panel(
        output,
        QuestionPanelModel {
            id: &picker.id,
            question: &title,
            options: &options,
            selected_option: picker.selected,
            selected_options: &[],
            custom_answer: "",
            allow_free_text: false,
            selection_mode: QuestionSelectionMode::Single,
            input_feedback: QuestionInputFeedback::Disabled,
        },
    )?;
    state.questions.active_panel_height = height;
    state.questions.active_panel_id = Some(picker.id.clone());
    state.questions.active_panel_cursor_row = None;
    state.questions.active_panel_width = Some(renderer.panel_standard_width());
    Ok(())
}

pub(crate) fn handle_picker<W: Write>(
    events: &[ShellEvent],
    adapter: &mut AdapterInstance,
    state: &mut InlineState,
    output: &mut W,
    base: usize,
) -> std::io::Result<()> {
    if state.harness.picker.is_none() {
        return Ok(());
    }
    for (index, event) in events.iter().enumerate() {
        if event.kind != ShellEventKind::UserInputIntercepted
            || event.component.as_deref() != Some("card")
        {
            continue;
        }
        let Some(picker) = state.harness.picker.as_mut() else {
            break;
        };
        let input = event.input.as_deref().unwrap_or_default();
        match event.message.as_deref() {
            Some("focus") => {
                let Some((id, value)) = input.split_once(':') else {
                    continue;
                };
                let Ok(selected) = value.parse::<usize>() else {
                    continue;
                };
                if id == picker.id && selected < CHOICES.len() {
                    picker.selected = selected;
                    clear_active_question_panel(state, output)?;
                    render_picker(adapter, state, output)?;
                }
            }
            Some("answer") => {
                // Question captures send a one-based option number without a panel ID.
                let key = stable_event_key("question-answer", base + index, event);
                if !state.questions.handled_answers.insert(key) {
                    continue;
                }
                let choice = input
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|i| CHOICES.get(i));
                clear_active_question_panel(state, output)?;
                state.harness.picker = None;
                if events[..index]
                    .iter()
                    .any(crate::agent::intercept::is_standalone_agent_intercept)
                {
                    busy(state, output)?;
                } else if let Some(choice) = choice {
                    command(choice, adapter, state, output)?;
                }
                write_shell_prompt(state, output)?;
            }
            Some("question_cancel" | "question_abort" | "cancel") if input == picker.id => {
                clear_active_question_panel(state, output)?;
                state.harness.picker = None;
                write_shell_prompt(state, output)?;
            }
            _ => {}
        }
    }
    Ok(())
}
