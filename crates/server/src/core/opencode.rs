//! Pure OpenCode protocol adaptation: service registration parsing, session
//! request construction, history projection, and raw event → `ChatEvent`
//! translation. Network, filesystem, and timing live in the shell.

use std::path::Path;

use hippocompass_core::{ChatEvent, ChatHistoryMessage};
use serde_json::{Value, json};

pub const OPENCODE_AGENT: &str = "hippocompass";
pub const OPENCODE_MODEL_PROVIDER: &str = "opencode-go";
pub const OPENCODE_MODEL_ID: &str = "beam-contributor";
pub const OPENCODE_USERNAME: &str = "opencode";

/// Parse `<state>/opencode/service.json` into (url, password).
pub fn parse_service_registration(raw: &str) -> Result<(String, String), String> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|error| format!("invalid OpenCode service.json: {error}"))?;
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "OpenCode service.json has no url".to_owned())?;
    let password = value
        .get("password")
        .and_then(Value::as_str)
        .ok_or_else(|| "OpenCode service.json has no password".to_owned())?;
    Ok((url.trim_end_matches('/').to_owned(), password.to_owned()))
}

pub fn create_session_body(workspace: &Path) -> Value {
    json!({
        "title": "Hippocompass",
        "agent": OPENCODE_AGENT,
        "model": { "id": OPENCODE_MODEL_ID, "providerID": OPENCODE_MODEL_PROVIDER },
        "location": { "directory": workspace.to_string_lossy() }
    })
}

pub fn parse_created_session_id(value: &Value) -> Option<String> {
    value
        .pointer("/data/id")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Adapt OpenCode's `/api/session/{id}/message` response into our history shape.
pub fn parse_history(raw: &str) -> Result<Vec<ChatHistoryMessage>, String> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|error| format!("invalid OpenCode messages response: {error}"))?;
    let mut messages = Vec::new();
    for item in value
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        match kind {
            "user" => {
                if let Some(text) = item.get("text").and_then(Value::as_str)
                    && !text.trim().is_empty()
                {
                    messages.push(ChatHistoryMessage {
                        id,
                        role: "user".to_owned(),
                        text: text.to_owned(),
                    });
                }
            }
            "assistant" => {
                let mut parts = Vec::new();
                for content in item
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if content.get("type").and_then(Value::as_str) == Some("text")
                        && let Some(text) = content.get("text").and_then(Value::as_str)
                        && !text.trim().is_empty()
                    {
                        parts.push(text.to_owned());
                    }
                }
                if !parts.is_empty() {
                    messages.push(ChatHistoryMessage {
                        id,
                        role: "assistant".to_owned(),
                        text: parts.join("\n"),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(messages)
}

/// Translate one raw OpenCode SSE event into zero or more frontend chat events
/// for `current_session`.
pub fn translate_event(value: &Value, current_session: Option<&str>) -> Vec<ChatEvent> {
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    if kind.is_empty() || kind == "server.connected" {
        return Vec::new();
    }
    let Some(current) = current_session else {
        return Vec::new();
    };
    let data = value.get("data").unwrap_or(&Value::Null);
    if data.get("sessionID").and_then(Value::as_str) != Some(current) {
        return Vec::new();
    }

    match kind {
        "session.step.started" => data
            .get("assistantMessageID")
            .and_then(Value::as_str)
            .map(|message_id| {
                vec![ChatEvent::TurnStarted {
                    message_id: message_id.to_owned(),
                }]
            })
            .unwrap_or_default(),
        "session.text.delta" => match (
            data.get("assistantMessageID").and_then(Value::as_str),
            data.get("delta").and_then(Value::as_str),
        ) {
            (Some(message_id), Some(delta)) => vec![ChatEvent::TextDelta {
                message_id: message_id.to_owned(),
                delta: delta.to_owned(),
            }],
            _ => Vec::new(),
        },
        "session.tool.called" => data
            .get("id")
            .and_then(Value::as_str)
            .map(|call_id| {
                vec![ChatEvent::ToolStarted {
                    call_id: call_id.to_owned(),
                    name: data
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_owned(),
                    input: data.get("input").cloned().unwrap_or(Value::Null),
                }]
            })
            .unwrap_or_default(),
        "session.tool.success" => data
            .get("id")
            .and_then(Value::as_str)
            .map(|call_id| {
                vec![ChatEvent::ToolFinished {
                    call_id: call_id.to_owned(),
                    name: None,
                    ok: true,
                    summary: tool_content_summary(data.get("content")),
                }]
            })
            .unwrap_or_default(),
        "session.tool.failed" => data
            .get("id")
            .and_then(Value::as_str)
            .map(|call_id| {
                vec![ChatEvent::ToolFinished {
                    call_id: call_id.to_owned(),
                    name: None,
                    ok: false,
                    summary: data
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .map(|text| truncate(text, 240)),
                }]
            })
            .unwrap_or_default(),
        "session.step.failed" => data
            .pointer("/error/message")
            .and_then(Value::as_str)
            .map(|message| {
                vec![ChatEvent::Error {
                    message: message.to_owned(),
                }]
            })
            .unwrap_or_default(),
        "session.execution.succeeded" => vec![ChatEvent::TurnFinished {
            outcome: "succeeded".to_owned(),
        }],
        "session.execution.failed" => {
            let mut events = Vec::new();
            if let Some(message) = data.pointer("/error/message").and_then(Value::as_str) {
                events.push(ChatEvent::Error {
                    message: message.to_owned(),
                });
            }
            events.push(ChatEvent::TurnFinished {
                outcome: "failed".to_owned(),
            });
            events
        }
        "session.execution.interrupted" => vec![ChatEvent::TurnFinished {
            outcome: "interrupted".to_owned(),
        }],
        _ => Vec::new(),
    }
}

fn tool_content_summary(content: Option<&Value>) -> Option<String> {
    let content = content?;
    let texts: Vec<String> = content
        .as_array()?
        .iter()
        .filter_map(|item| {
            (item.get("type").and_then(Value::as_str) == Some("text"))
                .then(|| item.get("text").and_then(Value::as_str))
                .flatten()
                .map(str::to_owned)
        })
        .collect();
    if texts.is_empty() {
        None
    } else {
        Some(truncate(&texts.join("\n"), 240))
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_service_registration() {
        let (url, password) =
            parse_service_registration(r#"{"url":"http://127.0.0.1:49374/","password":"pw"}"#)
                .unwrap();
        assert_eq!(url, "http://127.0.0.1:49374");
        assert_eq!(password, "pw");
        assert!(parse_service_registration(r#"{"url":"x"}"#).is_err());
    }

    #[test]
    fn creates_session_body_with_agent_model_and_workspace() {
        let body = create_session_body(Path::new("/tmp/hippocompass"));
        assert_eq!(body["agent"], OPENCODE_AGENT);
        assert_eq!(body["model"]["id"], OPENCODE_MODEL_ID);
        assert_eq!(body["model"]["providerID"], OPENCODE_MODEL_PROVIDER);
        assert_eq!(body["location"]["directory"], "/tmp/hippocompass");
    }

    #[test]
    fn translates_text_delta_only_for_matching_session() {
        let event = json!({
            "type": "session.text.delta",
            "data": {
                "sessionID": "ses_1",
                "assistantMessageID": "msg_1",
                "delta": "PONG"
            }
        });
        assert_eq!(
            translate_event(&event, Some("ses_1")),
            vec![ChatEvent::TextDelta {
                message_id: "msg_1".into(),
                delta: "PONG".into(),
            }]
        );
        assert!(translate_event(&event, Some("ses_other")).is_empty());
        assert!(translate_event(&event, None).is_empty());
        assert!(translate_event(&json!({"type": "server.connected"}), Some("ses_1")).is_empty());
    }

    #[test]
    fn translates_tool_and_execution_events() {
        let called = json!({
            "type": "session.tool.called",
            "data": {"sessionID": "s", "id": "call-1", "name": "tool", "input": {"agent": "curator"}}
        });
        assert_eq!(
            translate_event(&called, Some("s")),
            vec![ChatEvent::ToolStarted {
                call_id: "call-1".into(),
                name: "tool".into(),
                input: json!({"agent": "curator"}),
            }]
        );

        let failed = json!({
            "type": "session.execution.failed",
            "data": {"sessionID": "s", "error": {"message": "boom"}}
        });
        assert_eq!(
            translate_event(&failed, Some("s")),
            vec![
                ChatEvent::Error {
                    message: "boom".into()
                },
                ChatEvent::TurnFinished {
                    outcome: "failed".into()
                }
            ]
        );
    }

    #[test]
    fn projects_history_from_messages_response() {
        let raw = r#"{
          "data": [
            {"id":"m1","type":"user","text":"Reply with exactly: PONG"},
            {"id":"m2","type":"assistant","content":[
              {"type":"reasoning","text":"thinking..."},
              {"type":"text","text":"PONG"}
            ]},
            {"id":"m3","type":"idle","outcome":"succeeded"}
          ]
        }"#;
        let history = parse_history(raw).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].role, "user");
        assert_eq!(history[1].role, "assistant");
        assert_eq!(history[1].text, "PONG");
    }
}
