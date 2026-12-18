//! HTTP routes, static web UI, chat proxy, and SSE event streams.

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
use hippocompass_core::{
    APP_SLUG, ChatEvent, ChatHistoryMessage, ChatRequest, DomainEvent, GraphResponse,
    HealthResponse, Link, LinkId, LinkKind, NewLink, NewThought, Thought, ThoughtId, UndoRequest,
    UpdateThought,
};
use rusqlite::{Connection, OptionalExtension, params};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt};

use crate::AppState;
use crate::auth;
use crate::error::AppError;
use crate::opencode;
use crate::voice;

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
const AGENT_ORIGIN_HEADER: &str = "x-hippocompass-origin";

/// Build the app router.
///
/// Public: web UI assets, `/health`, password sign-in, and pairing-link
/// redemption. Everything under `/api/*` otherwise requires auth.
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
        include_str!("../web/index.html"),
        true,
    )
}

async fn app_js() -> Response {
    static_asset(
        "text/javascript; charset=utf-8",
        include_str!("../web/app.js"),
        false,
    )
}

async fn style_css() -> Response {
    static_asset(
        "text/css; charset=utf-8",
        include_str!("../web/style.css"),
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

// ---------------------------------------------------------------------------
// Thoughts / graph / links
// ---------------------------------------------------------------------------

async fn list_thoughts(State(state): State<AppState>) -> Result<Json<Vec<Thought>>, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    Ok(Json(load_thoughts(&conn)?))
}

fn load_thoughts(conn: &Connection) -> rusqlite::Result<Vec<Thought>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, note_markdown, thought_type, created_at, updated_at
         FROM thoughts
         ORDER BY updated_at DESC, id DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Thought {
            id: ThoughtId(row.get(0)?),
            title: row.get(1)?,
            note_markdown: row.get(2)?,
            thought_type: row.get(3)?,
            tags: Vec::new(),
            created_at: row.get(4)?,
            updated_at: row.get(5)?,
        })
    })?;
    let mut tag_stmt =
        conn.prepare("SELECT tag FROM thought_tags WHERE thought_id = ?1 ORDER BY tag")?;
    let mut thoughts = Vec::new();
    for row in rows {
        let mut thought = row?;
        thought.tags = tag_stmt
            .query_map([thought.id.0], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        thoughts.push(thought);
    }
    Ok(thoughts)
}

fn load_thought(conn: &Connection, id: ThoughtId) -> rusqlite::Result<Option<Thought>> {
    let thought = conn
        .query_row(
            "SELECT id, title, note_markdown, thought_type, created_at, updated_at
             FROM thoughts WHERE id = ?1",
            [id.0],
            |row| {
                Ok(Thought {
                    id: ThoughtId(row.get(0)?),
                    title: row.get(1)?,
                    note_markdown: row.get(2)?,
                    thought_type: row.get(3)?,
                    tags: Vec::new(),
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            },
        )
        .optional()?;
    let Some(mut thought) = thought else {
        return Ok(None);
    };
    thought.tags = conn
        .prepare("SELECT tag FROM thought_tags WHERE thought_id = ?1 ORDER BY tag")?
        .query_map([id.0], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(thought))
}

fn parse_link_kind(text: &str) -> rusqlite::Result<LinkKind> {
    match text {
        "child" => Ok(LinkKind::Child),
        "jump" => Ok(LinkKind::Jump),
        other => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("unknown link kind `{other}`").into(),
        )),
    }
}

fn link_kind_str(kind: LinkKind) -> &'static str {
    match kind {
        LinkKind::Child => "child",
        LinkKind::Jump => "jump",
    }
}

fn load_links(conn: &Connection) -> rusqlite::Result<Vec<Link>> {
    let mut stmt = conn.prepare(
        "SELECT id, source_id, target_id, kind, label, color, created_at
         FROM links ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let kind: String = row.get(3)?;
        Ok(Link {
            id: LinkId(row.get(0)?),
            source: ThoughtId(row.get(1)?),
            target: ThoughtId(row.get(2)?),
            kind: parse_link_kind(&kind)?,
            label: row.get(4)?,
            color: row.get(5)?,
            created_at: row.get(6)?,
        })
    })?;
    rows.collect()
}

async fn get_graph(State(state): State<AppState>) -> Result<Json<GraphResponse>, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    Ok(Json(GraphResponse {
        thoughts: load_thoughts(&conn)?,
        links: load_links(&conn)?,
    }))
}

async fn list_links(State(state): State<AppState>) -> Result<Json<Vec<Link>>, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    Ok(Json(load_links(&conn)?))
}

fn is_agent_request(headers: &HeaderMap) -> bool {
    headers
        .get(AGENT_ORIGIN_HEADER)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == "chat")
}

async fn create_thought(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<NewThought>,
) -> Result<(StatusCode, Json<Thought>), AppError> {
    let title = payload.title.trim();
    if title.is_empty() {
        return Err(AppError::BadRequest("title must not be empty".to_owned()));
    }

    let now = unix_now();
    let tags = normalize_tags(payload.tags);
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    conn.execute(
        "INSERT INTO thoughts (title, note_markdown, thought_type, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![title, payload.note_markdown, payload.thought_type, now, now],
    )?;
    let thought = Thought {
        id: ThoughtId(conn.last_insert_rowid()),
        title: title.to_owned(),
        note_markdown: payload.note_markdown,
        thought_type: payload.thought_type,
        tags,
        created_at: now,
        updated_at: now,
    };
    for tag in &thought.tags {
        conn.execute(
            "INSERT OR IGNORE INTO thought_tags (thought_id, tag) VALUES (?1, ?2)",
            params![thought.id.0, tag],
        )?;
    }
    let event = DomainEvent::ThoughtCreated(thought.clone());
    record_event(&conn, &event, now)?;
    drop(conn);

    let _ = state.events.send(event);
    if is_agent_request(&headers) {
        state.chat.broadcast(ChatEvent::ActionCard {
            kind: "create_thought".to_owned(),
            id: thought.id.0,
            title: format!("Created thought “{}”", thought.title),
            detail: thought.thought_type.clone(),
        });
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
    let Some(mut thought) = load_thought(&conn, ThoughtId(id))? else {
        return Err(AppError::NotFound(format!("thought {id}")));
    };
    if let Some(title) = payload.title {
        let title = title.trim();
        if title.is_empty() {
            return Err(AppError::BadRequest("title must not be empty".to_owned()));
        }
        thought.title = title.to_owned();
    }
    if let Some(note) = payload.note_markdown {
        thought.note_markdown = note;
    }
    if let Some(thought_type) = payload.thought_type {
        thought.thought_type = Some(thought_type);
    }
    if let Some(tags) = payload.tags {
        thought.tags = normalize_tags(tags);
    }
    thought.updated_at = now;
    conn.execute(
        "UPDATE thoughts SET title = ?1, note_markdown = ?2, thought_type = ?3, updated_at = ?4
         WHERE id = ?5",
        params![
            thought.title,
            thought.note_markdown,
            thought.thought_type,
            now,
            thought.id.0
        ],
    )?;
    conn.execute(
        "DELETE FROM thought_tags WHERE thought_id = ?1",
        params![thought.id.0],
    )?;
    for tag in &thought.tags {
        conn.execute(
            "INSERT OR IGNORE INTO thought_tags (thought_id, tag) VALUES (?1, ?2)",
            params![thought.id.0, tag],
        )?;
    }
    let event = DomainEvent::ThoughtUpdated(thought.clone());
    record_event(&conn, &event, now)?;
    drop(conn);
    let _ = state.events.send(event);
    Ok(Json(thought))
}

async fn delete_thought(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let changed = conn.execute("DELETE FROM thoughts WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(AppError::NotFound(format!("thought {id}")));
    }
    let event = DomainEvent::ThoughtDeleted { id: ThoughtId(id) };
    record_event(&conn, &event, unix_now())?;
    drop(conn);
    let _ = state.events.send(event);
    Ok(StatusCode::NO_CONTENT)
}

async fn create_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<NewLink>,
) -> Result<(StatusCode, Json<Link>), AppError> {
    if payload.source_id == payload.target_id {
        return Err(AppError::BadRequest(
            "a link must connect two different thoughts".to_owned(),
        ));
    }
    let now = unix_now();
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let source_title: Option<String> = conn
        .query_row(
            "SELECT title FROM thoughts WHERE id = ?1",
            [payload.source_id.0],
            |row| row.get(0),
        )
        .optional()?;
    let target_title: Option<String> = conn
        .query_row(
            "SELECT title FROM thoughts WHERE id = ?1",
            [payload.target_id.0],
            |row| row.get(0),
        )
        .optional()?;
    let (Some(source_title), Some(target_title)) = (source_title, target_title) else {
        return Err(AppError::BadRequest(
            "source and target thoughts must exist".to_owned(),
        ));
    };
    conn.execute(
        "INSERT INTO links (source_id, target_id, kind, label, color, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            payload.source_id.0,
            payload.target_id.0,
            link_kind_str(payload.kind),
            payload.label,
            payload.color,
            now
        ],
    )?;
    let link = Link {
        id: LinkId(conn.last_insert_rowid()),
        source: payload.source_id,
        target: payload.target_id,
        kind: payload.kind,
        label: payload.label,
        color: payload.color,
        created_at: now,
    };
    let event = DomainEvent::LinkCreated(link.clone());
    record_event(&conn, &event, now)?;
    drop(conn);

    let _ = state.events.send(event);
    if is_agent_request(&headers) {
        let relation = match link.kind {
            LinkKind::Child => "child",
            LinkKind::Jump => "jump",
        };
        state.chat.broadcast(ChatEvent::ActionCard {
            kind: "create_link".to_owned(),
            id: link.id.0,
            title: format!("Linked {source_title} → {target_title}"),
            detail: Some(match &link.label {
                Some(label) => format!("{relation} · {label}"),
                None => relation.to_owned(),
            }),
        });
    }
    Ok((StatusCode::CREATED, Json(link)))
}

async fn delete_link(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    let changed = conn.execute("DELETE FROM links WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(AppError::NotFound(format!("link {id}")));
    }
    let event = DomainEvent::LinkDeleted { id: LinkId(id) };
    record_event(&conn, &event, unix_now())?;
    drop(conn);
    let _ = state.events.send(event);
    Ok(StatusCode::NO_CONTENT)
}

async fn undo_action(
    State(state): State<AppState>,
    Json(payload): Json<UndoRequest>,
) -> Result<StatusCode, AppError> {
    let conn = state.db.lock().map_err(|_| AppError::LockPoisoned)?;
    match payload.kind.as_str() {
        "create_thought" => {
            let changed =
                conn.execute("DELETE FROM thoughts WHERE id = ?1", params![payload.id])?;
            if changed == 0 {
                return Err(AppError::NotFound(format!("thought {}", payload.id)));
            }
        }
        "create_link" => {
            let changed = conn.execute("DELETE FROM links WHERE id = ?1", params![payload.id])?;
            if changed == 0 {
                return Err(AppError::NotFound(format!("link {}", payload.id)));
            }
        }
        other => {
            return Err(AppError::BadRequest(format!(
                "cannot undo action kind `{other}`"
            )));
        }
    }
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

// ---------------------------------------------------------------------------
// Domain events
// ---------------------------------------------------------------------------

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

fn record_event(conn: &Connection, event: &DomainEvent, now: i64) -> rusqlite::Result<()> {
    let payload = serde_json::to_string(event)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    conn.execute(
        "INSERT INTO events (kind, payload, created_at) VALUES (?1, ?2, ?3)",
        params![event.kind(), payload, now],
    )?;
    Ok(())
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut tags: Vec<String> = tags
        .into_iter()
        .map(|tag| tag.trim().to_owned())
        .filter(|tag| !tag.is_empty())
        .collect();
    tags.sort();
    tags.dedup();
    tags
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
    use crate::db;
    use axum::extract::{Path as AxumPath, State};
    use axum::http::HeaderMap;
    use axum::http::header::ACCEPT;

    #[test]
    fn tags_are_trimmed_sorted_and_deduplicated() {
        let tags = normalize_tags(vec![
            " memory ".into(),
            "neuroscience".into(),
            "memory".into(),
            "   ".into(),
        ]);
        assert_eq!(tags, vec!["memory".to_owned(), "neuroscience".to_owned()]);
    }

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
                kind: LinkKind::Child,
                label: None,
                color: None,
            }),
        )
        .await
        .unwrap()
        .1
        .0;
        assert_eq!(link.kind, LinkKind::Child);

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

    #[test]
    fn auth_state_is_required_for_protected_routes() {
        let auth = auth::AuthState::new("test-password".into());
        assert!(!auth::is_authorized(&auth, &HeaderMap::new()));
        let token = auth.issue_session();
        assert!(auth.verify_session(&token));
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            HeaderValue::from_str(&format!("hippocompass_session={token}")).unwrap(),
        );
        assert!(auth::is_authorized(&auth, &headers));
    }
}
