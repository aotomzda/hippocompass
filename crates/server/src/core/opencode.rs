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
pub const SPEECH_AGENT: &str = "speech-normalizer";
pub const SPEECH_SESSION_TITLE: &str = "Hippocompass speech";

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

/// Session-create body for a one-shot speech-normalization session. `model`
/// and `variant` are intentionally omitted so the project-local agent
/// frontmatter selects them (`opencode-go/beam-contributor` with
/// `variant: low`, the free low-effort model used for read-aloud rewriting).
pub fn speech_session_body(workspace: &Path) -> Value {
    json!({
        "title": SPEECH_SESSION_TITLE,
        "agent": SPEECH_AGENT,
        "location": { "directory": workspace.to_string_lossy() }
    })
}

/// Extract the text of the last assistant message from an OpenCode
/// `/api/session/{id}/message` response: join its `type == "text"` content
/// parts, ignore `reasoning` parts, and trim. Malformed text parts (missing or
/// non-string `text`) are skipped when a valid string part exists. Returns
/// `None` when the response is malformed, there is no assistant message, or
/// the last assistant message has no `type == "text"` part with a string
/// `text` field. A valid string result that is empty/whitespace yields
/// `Some("")` so callers can distinguish an empty rewrite (400) from a
/// missing/malformed reply (upstream error).
pub fn parse_last_assistant_text(raw: &str) -> Option<String> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let items = value.get("data")?.as_array()?;
    let assistant = items
        .iter()
        .rev()
        .find(|item| item.get("type").and_then(Value::as_str) == Some("assistant"))?;
    let mut parts = Vec::new();
    let mut saw_text = false;
    for content in assistant
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if content.get("type").and_then(Value::as_str) == Some("text")
            && let Some(text) = content.get("text").and_then(Value::as_str)
        {
            saw_text = true;
            parts.push(text.trim().to_owned());
        }
    }
    if !saw_text {
        return None;
    }
    Some(parts.join("\n").trim().to_owned())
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
    fn speech_session_body_uses_agent_and_omits_model() {
        let body = speech_session_body(Path::new("/tmp/hippocompass"));
        assert_eq!(body["title"], "Hippocompass speech");
        assert_eq!(body["agent"], "speech-normalizer");
        assert_eq!(body["location"]["directory"], "/tmp/hippocompass");
        assert!(
            body.get("model").is_none(),
            "model must come from the agent frontmatter"
        );
        assert_eq!(body.as_object().unwrap().len(), 3);
    }

    #[test]
    fn extracts_last_assistant_text_and_ignores_reasoning() {
        let raw = r#"{
          "data": [
            {"id":"m1","type":"user","text":"Great job! 🎉"},
            {"id":"m2","type":"assistant","content":[
              {"type":"reasoning","text":"Let me normalize this."},
              {"type":"text","text":"  Great job! It's fifty percent done.  "}
            ]},
            {"id":"m3","type":"assistant","content":[
              {"type":"reasoning","text":"still thinking"},
              {"type":"text","text":"First part."},
              {"type":"text","text":"Second part."}
            ]},
            {"id":"m4","type":"idle","outcome":"succeeded"}
          ]
        }"#;
        assert_eq!(
            parse_last_assistant_text(raw),
            Some("First part.\nSecond part.".to_owned())
        );
    }

    #[test]
    fn empty_text_part_yields_empty_string_but_missing_assistant_text_is_none() {
        let without_assistant =
            r#"{"data":[{"id":"m1","type":"user","text":"hi"},{"id":"m2","type":"idle"}]}"#;
        assert_eq!(parse_last_assistant_text(without_assistant), None);

        let reasoning_only = r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"reasoning","text":"hmm"}]}]}"#;
        assert_eq!(parse_last_assistant_text(reasoning_only), None);

        // A present string that is empty/whitespace is an empty rewrite, not a
        // missing assistant reply.
        for raw in [
            r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text","text":""}]}]}"#,
            r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text","text":"  \n\t "}]}]}"#,
        ] {
            assert_eq!(parse_last_assistant_text(raw), Some(String::new()));
        }

        // Malformed text parts (missing or non-string `text`) are malformed
        // responses, not empty rewrites.
        let missing_text =
            r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text"}]}]}"#;
        assert_eq!(parse_last_assistant_text(missing_text), None);
        let non_string_text =
            r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text","text":123}]}]}"#;
        assert_eq!(parse_last_assistant_text(non_string_text), None);
        let mixed_malformed = r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text"},{"type":"text","text":123}]}]}"#;
        assert_eq!(parse_last_assistant_text(mixed_malformed), None);

        // Malformed text parts are skipped when at least one valid string part
        // exists.
        let non_string_then_valid = r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text","text":123},{"type":"text","text":"hello"}]}]}"#;
        assert_eq!(
            parse_last_assistant_text(non_string_then_valid),
            Some("hello".to_owned())
        );
        let missing_then_valid = r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text"},{"type":"text","text":"hello"}]}]}"#;
        assert_eq!(
            parse_last_assistant_text(missing_then_valid),
            Some("hello".to_owned())
        );
        let valid_then_non_string = r#"{"data":[{"id":"m1","type":"assistant","content":[{"type":"text","text":"hello"},{"type":"text","text":123}]}]}"#;
        assert_eq!(
            parse_last_assistant_text(valid_then_non_string),
            Some("hello".to_owned())
        );

        assert_eq!(parse_last_assistant_text("not json"), None);
        assert_eq!(parse_last_assistant_text("{}"), None);
    }

    #[test]
    fn speech_normalizer_agent_frontmatter_uses_free_low_effort_model() {
        let agent = include_str!("../../../../opencode-app/agents/speech-normalizer.md");
        assert!(agent.starts_with("---\n"));
        assert!(agent.contains("\nmode: subagent\n"));
        assert!(agent.contains("\nmodel: opencode-go/beam-contributor\n"));
        assert!(
            agent.contains("\nvariant: low\n"),
            "speech-normalizer must use the lowest-effort variant"
        );
        assert!(agent.contains("\ncolor: \"#d8b05c\"\n"));
        assert!(agent.contains("\ndescription: Rewrites assistant text into natural spoken words"));
        assert!(
            agent.contains(
                "\npermissions:\n  - action: \"*\"\n    resource: \"*\"\n    effect: deny\n"
            ),
            "speech-normalizer must deny all tools"
        );
        assert!(
            agent.contains(
                "The text you return is read aloud verbatim by a local TTS engine (Kokoro). Rewrite the input into natural spoken words"
            ),
            "speech-normalizer prompt must state that the returned text is read aloud verbatim"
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
