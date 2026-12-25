//! Delegates one explicit Shell turn to an agy-owned ACP conversation.
//! The process is per turn. Only agy's session ID survives between turns.

use std::cell::RefCell;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use crate::types::{AgentEvent, AgentRequest};

use super::{
    run_provider_process_loop, spawn_provider_child, terminate_and_reap_process, AdapterError,
    AgentAdapter, AgentBackendCapabilities, AgentRunHandle, ApprovalChannelMessage,
    FreshSessionOutcome, PreparedInvocation, ProviderCancellationArtifactStore,
    ProviderPromptArgMode, ProviderRunOutcome, ProviderStdinMode,
};

mod protocol;

#[derive(Debug, Default)]
struct Binding {
    active: Option<String>,
    selected: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AgyAdapter {
    pub(super) program: Option<String>,
    binding: Arc<Mutex<Binding>>,
}

impl Default for AgyAdapter {
    fn default() -> Self {
        Self {
            program: crate::config::registered_agy().and_then(|entry| entry.program),
            binding: Default::default(),
        }
    }
}

fn error(message: &str) -> AdapterError {
    AdapterError {
        message: message.into(),
    }
}

impl AgentAdapter for AgyAdapter {
    fn name(&self) -> &'static str {
        "agy"
    }

    fn capabilities(&self) -> AgentBackendCapabilities {
        AgentBackendCapabilities {
            text_stream: true,
            session_resume: true,
            cancellable: true,
            control_protocol: true,
            ..Default::default()
        }
    }

    fn run(&self, _: &AgentRequest) -> Result<Vec<AgentEvent>, AdapterError> {
        // Demo and synchronous callers cannot service interactive permission requests.
        Err(error("agy requires the interactive Shell"))
    }
}

impl AgyAdapter {
    pub(crate) fn committed_id(&self) -> Option<String> {
        self.binding.lock().ok()?.active.clone()
    }

    pub(crate) fn selected_id(&self) -> Option<String> {
        self.binding.lock().ok()?.selected.clone()
    }

    pub(crate) fn select(&self, id: &str) -> bool {
        if !protocol::valid_id(id) {
            return false;
        }
        let Ok(mut binding) = self.binding.lock() else {
            return false;
        };
        binding.selected = Some(id.to_owned());
        true
    }

    pub(super) fn start_fresh_session(&self) -> FreshSessionOutcome {
        let mut binding = self.binding.lock().unwrap_or_else(|err| err.into_inner());
        let previous_session_id = binding.selected.take().or_else(|| binding.active.take());
        binding.active = None;
        FreshSessionOutcome::Detached {
            previous_session_id,
        }
    }

    pub(super) fn start_cancellable(&self, request: AgentRequest) -> AgentRunHandle {
        let (sender, receiver) = mpsc::channel();
        let (approval_sender, approvals) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let artifacts = ProviderCancellationArtifactStore::default();
        let handle = AgentRunHandle {
            receiver,
            cancel: {
                let cancelled = cancelled.clone();
                Arc::new(move || cancelled.store(true, Ordering::SeqCst))
            },
            approval_sender: Some(approval_sender),
            question_answer_confirmation: None,
            auth_sender: None,
            control_capabilities: Default::default(),
            pending_provider_session: None,
            cancellation_artifacts: artifacts.clone(),
        };
        let adapter = self.clone();
        thread::spawn(move || {
            if let Err(err) = adapter.turn(request, &sender, approvals, cancelled, artifacts) {
                let _ = sender.send(Err(err));
            }
        });
        handle
    }

    fn turn(
        &self,
        request: AgentRequest,
        sender: &mpsc::Sender<Result<AgentEvent, AdapterError>>,
        approvals: mpsc::Receiver<ApprovalChannelMessage>,
        cancelled: Arc<AtomicBool>,
        artifacts: ProviderCancellationArtifactStore,
    ) -> Result<(), AdapterError> {
        let program = self.program.clone().ok_or_else(|| {
            error("agy is unavailable. Run cosh agent discover --default agy and reopen cosh")
        })?;
        let cwd = super::cosh_core::session_scope_from_request(&request);
        if !std::path::Path::new(&cwd).is_absolute() || !std::path::Path::new(&cwd).is_dir() {
            return Err(error("agy needs an accessible working directory"));
        }
        // Do not inject shell history, command output or Core prompt instructions.
        let prompt = request
            .user_input
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| error("agy requires an explicit prompt"))?;
        let resume = self.selected_id().or_else(|| self.committed_id());
        let prepared = PreparedInvocation {
            program,
            args: vec!["acp".into(), "--stdio".into()],
            prompt: String::new(),
        };
        let mut child = spawn_provider_child(
            &prepared,
            "agy",
            ProviderStdinMode::Piped,
            ProviderPromptArgMode::None,
        )?;
        let Some(mut stdin) = child.stdin.take() else {
            terminate_and_reap_process(&mut child);
            return Err(error("failed to open agy stdin"));
        };
        // The watchdog must stay responsive even if the server stops reading a large prompt.
        let (tx, rx) = mpsc::sync_channel::<serde_json::Value>(8);
        let writer_cancelled = cancelled.clone();
        let writer = thread::spawn(move || {
            for frame in rx {
                if writer_cancelled.load(Ordering::SeqCst) {
                    break;
                }
                if writeln!(stdin, "{frame}").is_err() || stdin.flush().is_err() {
                    return false;
                }
            }
            true
        });
        let id = request.id;
        let client = RefCell::new(protocol::Client::new(
            &id, sender, tx, approvals, cwd, prompt, resume,
        ));
        let outcome = run_provider_process_loop(
            id.clone(),
            "agy",
            &mut child,
            Default::default(),
            cancelled.clone(),
            artifacts,
            sender,
            |line| {
                if cancelled.load(Ordering::SeqCst) {
                    return Ok(super::ProviderLineProgress::NoProgress);
                }
                client.borrow_mut().receive(&line)
            },
            || {
                if !cancelled.load(Ordering::SeqCst) {
                    client.borrow_mut().poll_approvals()?;
                }
                Ok(Vec::new())
            },
        );
        let completed = client.into_inner().completed();
        let written = writer.join().unwrap_or(false);
        let ProviderRunOutcome::Exited { status, .. } = outcome else {
            return Ok(());
        };
        if !status.success() || !written {
            return Err(error(
                "agy exited unexpectedly. Check agy login and agy acp --help",
            ));
        }
        let session = completed.ok_or_else(|| error("agy closed before completing the prompt"))?;
        let mut binding = self
            .binding
            .lock()
            .map_err(|_| error("agy session unavailable"))?;
        if cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        binding.active = Some(session);
        binding.selected = None;
        drop(binding);
        let _ = sender.send(Ok(AgentEvent::AgentCompleted {
            run_id: id,
            summary: String::new(),
        }));
        Ok(())
    }
}
