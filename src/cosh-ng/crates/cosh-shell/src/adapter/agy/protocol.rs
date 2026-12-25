//! ACP v1 client for agy. Each transport owns exactly one prompt and its permissions.

use std::sync::mpsc;

use serde_json::{json, Value};

use super::super::{ApprovalDecision, ProviderLineProgress};
use super::{error, AdapterError, AgentEvent, ApprovalChannelMessage};

#[cfg(test)]
mod tests;

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 36 && uuid::Uuid::try_parse(id).is_ok()
}

#[derive(PartialEq)]
enum Phase {
    Initialize,
    Session,
    Prompt,
    Done,
}

struct Permission {
    rpc_id: Value,
    request_id: String,
    allow_once: String,
}

pub(super) struct Client<'a> {
    run: &'a str,
    events: &'a mpsc::Sender<Result<AgentEvent, AdapterError>>,
    input: Option<mpsc::SyncSender<Value>>,
    approvals: mpsc::Receiver<ApprovalChannelMessage>,
    phase: Phase,
    cwd: String,
    prompt: String,
    session: Option<String>,
    pending: Option<Permission>,
    sequence: u64,
}

impl<'a> Client<'a> {
    pub(super) fn new(
        run: &'a str,
        events: &'a mpsc::Sender<Result<AgentEvent, AdapterError>>,
        input: mpsc::SyncSender<Value>,
        approvals: mpsc::Receiver<ApprovalChannelMessage>,
        cwd: String,
        prompt: String,
        session: Option<String>,
    ) -> Self {
        // The channel is new and has capacity for the initialize frame.
        let _ = input.try_send(json!({
            "jsonrpc":"2.0", "id":1, "method":"initialize",
            "params":{"protocolVersion":1, "clientCapabilities":{},
                "clientInfo":{"name":"cosh-shell","version":env!("CARGO_PKG_VERSION")}}
        }));
        Self {
            run,
            events,
            input: Some(input),
            approvals,
            phase: Phase::Initialize,
            cwd,
            prompt,
            session,
            pending: None,
            sequence: 0,
        }
    }

    fn send(&self, message: Value) -> Result<(), AdapterError> {
        self.input
            .as_ref()
            .ok_or_else(|| error("agy transport closed"))?
            .try_send(message)
            .map_err(|_| error("agy is not reading ACP requests"))
    }

    fn emit(&self, event: AgentEvent) -> Result<(), AdapterError> {
        self.events
            .send(Ok(event))
            .map_err(|_| error("agy event receiver closed"))
    }

    pub(super) fn completed(self) -> Option<String> {
        if self.phase == Phase::Done {
            self.session
        } else {
            None
        }
    }

    pub(super) fn receive(&mut self, line: &str) -> Result<ProviderLineProgress, AdapterError> {
        if self.phase == Phase::Done {
            return Ok(ProviderLineProgress::NoProgress);
        }
        let msg: Value = serde_json::from_str(line).map_err(|_| error("invalid JSON from agy"))?;
        if msg["jsonrpc"] != "2.0" {
            return Err(error("invalid ACP response from agy"));
        }
        if let Some(method) = msg["method"].as_str() {
            if !msg["id"].is_null() {
                if method == "session/request_permission" {
                    self.permission(&msg["id"], &msg["params"])?;
                } else {
                    self.send(json!({"jsonrpc":"2.0","id":msg["id"],
                        "error":{"code":-32601,"message":"Unsupported client method"}}))?;
                }
            } else if method == "session/update"
                && self.phase == Phase::Prompt
                && msg["params"]["sessionId"].as_str() == self.session.as_deref()
            {
                self.update(&msg["params"]["update"])?;
            } else {
                return Ok(ProviderLineProgress::NoProgress);
            }
        } else {
            self.response(&msg)?;
        }
        self.poll_approvals()?;
        Ok(if self.pending.is_some() {
            ProviderLineProgress::AwaitingApproval
        } else {
            ProviderLineProgress::Progress
        })
    }

    fn response(&mut self, msg: &Value) -> Result<(), AdapterError> {
        let result = &msg["result"];
        if !msg["error"].is_null() {
            return Err(error(match self.phase {
                Phase::Session if self.session.is_some() => {
                    "agy could not resume this ID. Check agy conversations list or use /session new"
                }
                _ => "agy rejected the ACP request. Check agy login and model availability",
            }));
        }
        match (&self.phase, msg["id"].as_u64()) {
            (Phase::Initialize, Some(1)) if result["protocolVersion"] == 1 => {
                let mut params = json!({"cwd":self.cwd, "mcpServers":[]});
                let method = if let Some(id) = &self.session {
                    params["sessionId"] = json!(id);
                    let caps = &result["agentCapabilities"];
                    if caps["sessionCapabilities"]["resume"].is_object() {
                        "session/resume"
                    } else if caps["loadSession"] == true {
                        "session/load"
                    } else {
                        return Err(error(
                            "agy cannot resume sessions. Update agy or use /session new",
                        ));
                    }
                } else {
                    "session/new"
                };
                self.send(json!({"jsonrpc":"2.0", "id":2,"method":method,"params":params}))?;
                self.phase = Phase::Session;
            }
            (Phase::Session, Some(2)) if result.is_object() => {
                if let Some(returned) = result.get("sessionId") {
                    let id = returned
                        .as_str()
                        .filter(|s| valid_id(s))
                        .ok_or_else(|| error("invalid agy session ID"))?;
                    if self
                        .session
                        .as_deref()
                        .is_some_and(|requested| requested != id)
                    {
                        return Err(error("agy returned a different session ID"));
                    }
                    self.session = Some(id.to_owned());
                }
                let id = self
                    .session
                    .as_ref()
                    .ok_or_else(|| error("missing agy session ID"))?;
                self.send(json!({"jsonrpc":"2.0","id":3,"method":"session/prompt",
                    "params":{"sessionId":id,"prompt":[{"type":"text","text":self.prompt}]}}))?;
                self.phase = Phase::Prompt;
            }
            (Phase::Prompt, Some(3)) if self.pending.is_none() => {
                if result["stopReason"] != "end_turn" {
                    return Err(error("agy did not finish the turn"));
                }
                self.phase = Phase::Done;
                self.input.take();
            }
            _ => return Err(error("unexpected agy ACP response")),
        }
        Ok(())
    }

    fn update(&self, update: &Value) -> Result<(), AdapterError> {
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") if update["content"]["type"] == "text" => {
                if let Some(text) = update["content"]["text"].as_str() {
                    self.emit(AgentEvent::TextDelta {
                        run_id: self.run.into(),
                        text: text.into(),
                    })?;
                }
            }
            Some("tool_call") => {
                // Progress only. A tool notification is never an approval or a Shell action.
                self.emit(AgentEvent::StatusChanged {
                    run_id: self.run.into(),
                    phase: "tool".into(),
                    message: "agy is using a tool".into(),
                })?;
            }
            _ => {}
        }
        Ok(())
    }

    fn permission(&mut self, id: &Value, params: &Value) -> Result<(), AdapterError> {
        let allow_once = params["options"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|opt| opt["kind"] == "allow_once")
            .and_then(|opt| opt["optionId"].as_str())
            .filter(|v| !v.is_empty());
        let tool = &params["toolCall"];
        let tool_id = tool["toolCallId"].as_str().filter(|v| !v.is_empty());
        let has_details = tool["title"].as_str().is_some_and(|s| !s.trim().is_empty())
            || tool["rawInput"]
                .as_object()
                .is_some_and(|input| !input.is_empty())
            || tool["content"]
                .as_array()
                .is_some_and(|content| !content.is_empty());
        let Some((option, tool_id)) = allow_once.zip(tool_id).filter(|_| {
            has_details
                && self.phase == Phase::Prompt
                && self.pending.is_none()
                && params["sessionId"].as_str() == self.session.as_deref()
        }) else {
            return self.cancel_permission(id);
        };
        self.sequence += 1;
        let request_id = format!("agy-{}-{}", self.run, self.sequence);
        self.emit(AgentEvent::ToolPermissionRequest {
            run_id: self.run.into(),
            request_id: request_id.clone(),
            tool_name: "agy".into(),
            tool_input: tool.clone(),
            tool_use_id: tool_id.into(),
            hook_requires_approval: true,
            audit_ref: None,
        })?;
        self.pending = Some(Permission {
            rpc_id: id.clone(),
            request_id,
            allow_once: option.into(),
        });
        Ok(())
    }

    fn cancel_permission(&self, id: &Value) -> Result<(), AdapterError> {
        self.send(json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}}))
    }

    pub(super) fn poll_approvals(&mut self) -> Result<(), AdapterError> {
        while let Ok(message) = self.approvals.try_recv() {
            let ApprovalChannelMessage::Response(reply) = message else {
                continue;
            };
            let Some(pending) = &self.pending else {
                continue;
            };
            if pending.request_id != reply.request_id {
                continue;
            }
            if matches!(reply.decision, ApprovalDecision::Allow) {
                self.send(json!({"jsonrpc":"2.0","id":pending.rpc_id,
                    "result":{"outcome":{"outcome":"selected","optionId":pending.allow_once}}}))?;
            } else {
                self.cancel_permission(&pending.rpc_id)?;
            }
            self.pending = None;
        }
        Ok(())
    }
}
