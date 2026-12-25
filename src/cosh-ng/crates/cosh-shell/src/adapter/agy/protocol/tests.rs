//! Exercise session identity and per-request ACP decisions with in-memory channels.
use super::*;
use crate::adapter::ApprovalResponse;

const ID: &str = "10000000-0000-4000-8000-000000000001";
const OTHER: &str = "20000000-0000-4000-8000-000000000002";

fn reply(id: u64, result: Value) -> String {
    json!({"jsonrpc":"2.0","id":id,"result":result}).to_string()
}

#[test]
fn failed_resume_never_replays_history_or_sends_a_fresh_prompt() {
    for result in [
        json!({"sessionId":OTHER}),
        json!({"sessionId":null}),
        Value::Null,
    ] {
        let (events, ui) = mpsc::channel();
        let (input, wire) = mpsc::sync_channel(8);
        let (_, approvals) = mpsc::channel();
        let mut client = Client::new(
            "turn",
            &events,
            input,
            approvals,
            "/tmp".into(),
            "secret prompt".into(),
            Some(ID.into()),
        );
        wire.try_recv().unwrap();
        client
            .receive(&reply(
                1,
                json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true}}),
            ))
            .unwrap();
        let load = wire.try_recv().unwrap();
        assert_eq!(load["method"], "session/load");
        assert_eq!(load["params"]["sessionId"], ID);
        let replay = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":ID,
            "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"old"}}}});
        client.receive(&replay.to_string()).unwrap();
        assert!(client.receive(&reply(2, result)).is_err());
        assert!(client.completed().is_none());
        assert!(wire.try_recv().is_err());
        assert!(ui.try_recv().is_err());
    }
}

#[test]
fn only_matching_explicit_consent_selects_the_one_time_option() {
    let (events, ui) = mpsc::channel();
    let (input, wire) = mpsc::sync_channel(8);
    let (approve, approvals) = mpsc::channel();
    let mut client = Client::new(
        "run",
        &events,
        input,
        approvals,
        "/tmp".into(),
        "hi".into(),
        None,
    );
    wire.try_recv().unwrap();
    client
        .receive(&reply(1, json!({"protocolVersion":1})))
        .unwrap();
    assert_eq!(wire.try_recv().unwrap()["method"], "session/new");
    client.receive(&reply(2, json!({"sessionId":ID}))).unwrap();
    assert_eq!(wire.try_recv().unwrap()["method"], "session/prompt");
    let mut permission = json!({"jsonrpc":"2.0","id":"native","method":"session/request_permission",
        "params":{"sessionId":ID,"toolCall":{"toolCallId":"tool"},
        "options":[{"kind":"allow_always","optionId":"permanent"},{"kind":"allow_once","optionId":"once"}]}});
    client.receive(&permission.to_string()).unwrap();
    assert_eq!(
        wire.try_recv().unwrap()["result"]["outcome"]["outcome"],
        "cancelled"
    );
    permission["params"]["toolCall"]["rawInput"] = json!({"command":"pwd"});
    permission["params"]["sessionId"] = json!(OTHER);
    client.receive(&permission.to_string()).unwrap();
    assert_eq!(
        wire.try_recv().unwrap()["result"]["outcome"]["outcome"],
        "cancelled"
    );
    assert!(ui.try_recv().is_err());
    permission["params"]["sessionId"] = json!(ID);
    for decision in [
        ApprovalDecision::Allow,
        ApprovalDecision::Deny {
            message: "no".into(),
        },
    ] {
        client.receive(&permission.to_string()).unwrap();
        let AgentEvent::ToolPermissionRequest {
            request_id,
            hook_requires_approval,
            ..
        } = ui.try_recv().unwrap().unwrap()
        else {
            panic!("expected approval")
        };
        assert!(hook_requires_approval);
        let send = |request_id, decision| {
            approve
                .send(ApprovalChannelMessage::Response(ApprovalResponse {
                    request_id,
                    decision,
                    tool_use_id: Some("tool".into()),
                    tool_input: None,
                }))
                .unwrap()
        };
        send("wrong".into(), ApprovalDecision::Allow);
        client.poll_approvals().unwrap();
        assert!(wire.try_recv().is_err());
        let allowed = matches!(decision, ApprovalDecision::Allow);
        send(request_id, decision);
        client.poll_approvals().unwrap();
        let result = wire.try_recv().unwrap();
        assert_eq!(result["id"], "native");
        if allowed {
            assert_eq!(result["result"]["outcome"]["optionId"], "once");
        } else {
            assert_eq!(result["result"]["outcome"]["outcome"], "cancelled");
        }
    }
    client
        .receive(&reply(3, json!({"stopReason":"end_turn"})))
        .unwrap();
    assert_eq!(client.completed().as_deref(), Some(ID));
}
