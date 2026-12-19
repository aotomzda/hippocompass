//! HTTP shell: parse requests, delegate validation to `crate::core`, persist
//! through `shell::repo`, and broadcast events. No business rules live here.

use std::convert::Infallible;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use hippocompass_core::thoughts as thought_rules;
use hippocompass_core::{
    APP_SLUG, ChatHistoryMessage, ChatRequest, DomainEvent, GraphResponse, HealthResponse, Link,
    NewLink, NewThought, Thought, ThoughtId, UndoRequest, UpdateThought,
};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt};

use crate::AppState;
use crate::core::graph as graph_rules;
use crate::shell::error::AppError;
use crate::shell::{auth, opencode, repo, voice};

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
const AGENT_ORIGIN_HEADER: &str = "x-hippocompass-origin";

/// Build the app router.
pub fn router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/api/thoughts", get(list_thoughts).post(create_thought))
        .route(
            "/api/thoughts/{id}",
            patch(update_thought).delete(delete_thought),
        )
        .route("/api/graph", get(get_graph))
        .route("/api/links", get(list_links).post(create_link))
        .route("/api/links/{id}", delete(delete_link))
        .route("/api/events", get(events_sse))
        .route("/api/chat", post(send_chat))
        .route("/api/chat/history", get(chat_history))
        .route("/api/chat/events", get(chat_events_sse))
        .route("/api/voice/transcribe", post(voice::transcribe_endpoint))
        .route("/api/voice/speech", post(voice::speech_endpoint))
        .route("/api/voice/voices", get(voice::voices_endpoint))
        .route("/api/voice/preview", post(voice::preview_endpoint))
        .route("/api/undo", post(undo_action))
        .route("/api/pair", post(auth::issue_pair))
        .route_layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    Router::new()
        .route("/", get(index))
        .route("/app.js", get(app_js))
        .route("/style.css", get(style_css))
        .route("/health", get(health))
        .route("/api/auth", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/auth/connect/{code}", get(auth::connect_code))
        .merge(protected)
        .with_state(state)
}

async fn index() -> Response {
    static_asset(
        "text/html; charset=utf-8",
        include_str!("../../web/index.html"),
        true,
    )
}

async fn app_js() -> Response {
    static_asset(
        "text/javascript; charset=utf-8",
        include_str!("../../web/app.js"),
        false,
    )
}

async fn style_css() -> Response {
    static_asset(
        "text/css; charset=utf-8",
        include_str!("../../web/style.css"),
        false,
    )
}

fn static_asset(content_type: &'static str, body: &'static str, csp: bool) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    if csp {
        headers.insert(
            HeaderName::from_static("content-security-policy"),
            HeaderValue::from_static(CONTENT_SECURITY_POLICY),
        );
    }
    response
}

async fn health(State(state): State<AppState>) -> Result<Json<HealthResponse>, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let sqlite_version: String = conn.query_row("SELECT sqlite_version()", [], |row| row.get(0))?;
    let sqlite_vec_version: String =
        conn.query_row("SELECT vec_version()", [], |row| row.get(0))?;
    Ok(Json(HealthResponse {
        status: "ok".to_owned(),
        service: APP_SLUG.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        sqlite_version,
        sqlite_vec_version,
    }))
}

fn bad_request(error: impl std::fmt::Display) -> AppError {
    AppError::BadRequest(error.to_string())
}

fn is_agent_request(headers: &HeaderMap) -> bool {
    headers
        .get(AGENT_ORIGIN_HEADER)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == "chat")
}

async fn list_thoughts(State(state): State<AppState>) -> Result<Json<Vec<Thought>>, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    Ok(Json(repo::load_thoughts(&conn)?))
}

async fn get_graph(State(state): State<AppState>) -> Result<Json<GraphResponse>, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    Ok(Json(GraphResponse {
        thoughts: repo::load_thoughts(&conn)?,
        links: repo::load_links(&conn)?,
    }))
}

async fn list_links(State(state): State<AppState>) -> Result<Json<Vec<Link>>, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    Ok(Json(repo::load_links(&conn)?))
}

async fn create_thought(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<NewThought>,
) -> Result<(StatusCode, Json<Thought>), AppError> {
    let now = unix_now();
    let draft = thought_rules::new_thought(ThoughtId(0), payload, now).map_err(bad_request)?;
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let id = repo::insert_thought(&conn, &draft)?;
    let thought = Thought { id, ..draft };
    let event = DomainEvent::ThoughtCreated(thought.clone());
    repo::record_event(&conn, &event, now)?;
    drop(conn);
    let _ = state.events.send(event);
    if is_agent_request(&headers) {
        state
            .chat
            .broadcast(graph_rules::action_card_for_thought(&thought));
    }
    Ok((StatusCode::CREATED, Json(thought)))
}

async fn update_thought(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<UpdateThought>,
) -> Result<Json<Thought>, AppError> {
    let now = unix_now();
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let Some(existing) = repo::load_thought(&conn, ThoughtId(id))? else {
        return Err(AppError::NotFound(format!("thought {id}")));
    };
    let updated = thought_rules::apply_update(&existing, payload, now).map_err(bad_request)?;
    repo::replace_thought(&conn, &updated)?;
    let event = DomainEvent::ThoughtUpdated(updated.clone());
    repo::record_event(&conn, &event, now)?;
    drop(conn);
    let _ = state.events.send(event);
    Ok(Json(updated))
}

async fn delete_thought(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    if !repo::delete_thought(&conn, id)? {
        return Err(AppError::NotFound(format!("thought {id}")));
    }
    let event = DomainEvent::ThoughtDeleted { id: ThoughtId(id) };
    repo::record_event(&conn, &event, unix_now())?;
    drop(conn);
    let _ = state.events.send(event);
    Ok(StatusCode::NO_CONTENT)
}

async fn create_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<NewLink>,
) -> Result<(StatusCode, Json<Link>), AppError> {
    let now = unix_now();
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let source_title = repo::thought_title(&conn, payload.source_id)?;
    let target_title = repo::thought_title(&conn, payload.target_id)?;
    let validated =
        graph_rules::validate_new_link(payload, source_title.is_some(), target_title.is_some())
            .map_err(bad_request)?;
    let id = repo::insert_link(&conn, &validated, now)?;
    let link = Link {
        id,
        source: validated.source_id,
        target: validated.target_id,
        kind: validated.kind,
        label: validated.label,
        color: validated.color,
        created_at: now,
    };
    let event = DomainEvent::LinkCreated(link.clone());
    repo::record_event(&conn, &event, now)?;
    drop(conn);
    let _ = state.events.send(event);
    if is_agent_request(&headers)
        && let (Some(source_title), Some(target_title)) = (source_title, target_title)
    {
        state.chat.broadcast(graph_rules::action_card_for_link(
            &link,
            &source_title,
            &target_title,
        ));
    }
    Ok((StatusCode::CREATED, Json(link)))
}

async fn delete_link(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    if !repo::delete_link(&conn, id)? {
        return Err(AppError::NotFound(format!("link {id}")));
    }
    let event = DomainEvent::LinkDeleted {
        id: hippocompass_core::LinkId(id),
    };
    repo::record_event(&conn, &event, unix_now())?;
    drop(conn);
    let _ = state.events.send(event);
    Ok(StatusCode::NO_CONTENT)
}

async fn undo_action(
    State(state): State<AppState>,
    Json(payload): Json<UndoRequest>,
) -> Result<StatusCode, AppError> {
    let action = graph_rules::parse_undo(payload).map_err(AppError::BadRequest)?;
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let event = match action {
        graph_rules::UndoAction::DeleteThought(id) => {
            if !repo::delete_thought(&conn, id)? {
                return Err(AppError::NotFound(format!("thought {id}")));
            }
            DomainEvent::ThoughtDeleted { id: ThoughtId(id) }
        }
        graph_rules::UndoAction::DeleteLink(id) => {
            if !repo::delete_link(&conn, id)? {
                return Err(AppError::NotFound(format!("link {id}")));
            }
            DomainEvent::LinkDeleted {
                id: hippocompass_core::LinkId(id),
            }
        }
    };
    repo::record_event(&conn, &event, unix_now())?;
    drop(conn);
    let _ = state.events.send(event);
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Chat proxy (OpenCode backend)
// ---------------------------------------------------------------------------

async fn send_chat(
    State(state): State<AppState>,
    Json(payload): Json<ChatRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), AppError> {
    opencode::send(&state, &payload.text)
        .await
        .map_err(AppError::Upstream)?;
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "ok": true })),
    ))
}

async fn chat_history(
    State(state): State<AppState>,
) -> Result<Json<Vec<ChatHistoryMessage>>, AppError> {
    let messages = opencode::history(&state)
        .await
        .map_err(AppError::Upstream)?;
    Ok(Json(messages))
}

async fn chat_events_sse(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.chat.events.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| match item {
        Ok(event) => serde_json::to_string(&event)
            .ok()
            .map(|json| Ok(Event::default().event("chat").data(json))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn events_sse(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| match item {
        Ok(event) => serde_json::to_string(&event)
            .ok()
            .map(|json| Ok(Event::default().event("domain").data(json))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::db;
    use axum::extract::{Path as AxumPath, State};
    use axum::http::header::ACCEPT;

    #[tokio::test]
    async fn creating_a_thought_records_an_event() {
        let conn = db::open_in_memory().unwrap();
        let state = AppState::new(conn, "test-password".into());
        let response = create_thought(
            State(state.clone()),
            HeaderMap::new(),
            Json(NewThought {
                title: "  Hippocompass  ".into(),
                note_markdown: "Capture, connect, remember.".into(),
                thought_type: Some("concept".into()),
                tags: vec!["memory".into()],
            }),
        )
        .await
        .unwrap();
        assert_eq!(response.0, StatusCode::CREATED);
        assert_eq!(response.1.0.title, "Hippocompass");

        let conn = state.db.lock().unwrap();
        let events: i64 = conn
            .query_row(
                "SELECT count(*) FROM events WHERE kind = 'thought_created'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(events, 1);
    }

    #[tokio::test]
    async fn link_create_and_undo_work() {
        let conn = db::open_in_memory().unwrap();
        let state = AppState::new(conn, "test-password".into());
        let a = create_thought(
            State(state.clone()),
            HeaderMap::new(),
            Json(NewThought {
                title: "Language".into(),
                note_markdown: String::new(),
                thought_type: None,
                tags: vec![],
            }),
        )
        .await
        .unwrap()
        .1
        .0;
        let b = create_thought(
            State(state.clone()),
            HeaderMap::new(),
            Json(NewThought {
                title: "English".into(),
                note_markdown: String::new(),
                thought_type: None,
                tags: vec![],
            }),
        )
        .await
        .unwrap()
        .1
        .0;
        let link = create_link(
            State(state.clone()),
            HeaderMap::new(),
            Json(NewLink {
                source_id: a.id,
                target_id: b.id,
                kind: hippocompass_core::LinkKind::Child,
                label: None,
                color: None,
            }),
        )
        .await
        .unwrap()
        .1
        .0;
        assert_eq!(link.kind, hippocompass_core::LinkKind::Child);

        undo_action(
            State(state.clone()),
            Json(UndoRequest {
                kind: "create_link".into(),
                id: link.id.0,
            }),
        )
        .await
        .unwrap();
        let conn = state.db.lock().unwrap();
        let count: i64 = conn
            .query_row("SELECT count(*) FROM links", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn pairing_code_can_be_redeemed_once_for_json_token() {
        let conn = db::open_in_memory().unwrap();
        let state = AppState::new(conn, "test-password".into());
        let (code, ttl) = state.auth.issue_pair_code();
        assert_eq!(ttl, 300);
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let response = auth::connect_code(State(state.clone()), AxumPath(code), headers).await;
        assert_eq!(response.status(), StatusCode::OK);
        let response = auth::connect_code(
            State(state.clone()),
            AxumPath("already-used".into()),
            HeaderMap::new(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn validation_rejects_blank_title_and_self_link() {
        let conn = db::open_in_memory().unwrap();
        let state = AppState::new(conn, "test-password".into());
        let bad = create_thought(
            State(state.clone()),
            HeaderMap::new(),
            Json(NewThought {
                title: "   ".into(),
                note_markdown: String::new(),
                thought_type: None,
                tags: vec![],
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(bad, AppError::BadRequest(_)));

        let thought = create_thought(
            State(state.clone()),
            HeaderMap::new(),
            Json(NewThought {
                title: "Only".into(),
                note_markdown: String::new(),
                thought_type: None,
                tags: vec![],
            }),
        )
        .await
        .unwrap()
        .1
        .0;
        let bad_link = create_link(
            State(state.clone()),
            HeaderMap::new(),
            Json(NewLink {
                source_id: thought.id,
                target_id: thought.id,
                kind: hippocompass_core::LinkKind::Jump,
                label: None,
                color: None,
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(bad_link, AppError::BadRequest(_)));
    }
}
