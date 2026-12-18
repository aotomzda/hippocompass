//! SQLite repository: persistence operations only. Handlers in `routes.rs`
//! combine these with pure rules from `crate::core`.

use std::time::{SystemTime, UNIX_EPOCH};

use hippocompass_core::{DomainEvent, Link, LinkId, LinkKind, Thought, ThoughtId, normalize_tags};
use rusqlite::{Connection, OptionalExtension, params};

use crate::core::demo::demo_graph;
use crate::core::graph::ValidatedLink;

pub fn count_thoughts(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT count(*) FROM thoughts", [], |row| row.get(0))
}

pub fn load_thoughts(conn: &Connection) -> rusqlite::Result<Vec<Thought>> {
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

pub fn load_thought(conn: &Connection, id: ThoughtId) -> rusqlite::Result<Option<Thought>> {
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

pub fn insert_thought(conn: &Connection, thought: &Thought) -> rusqlite::Result<ThoughtId> {
    conn.execute(
        "INSERT INTO thoughts (title, note_markdown, thought_type, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            thought.title,
            thought.note_markdown,
            thought.thought_type,
            thought.created_at,
            thought.updated_at
        ],
    )?;
    let id = ThoughtId(conn.last_insert_rowid());
    for tag in &thought.tags {
        conn.execute(
            "INSERT OR IGNORE INTO thought_tags (thought_id, tag) VALUES (?1, ?2)",
            params![id.0, tag],
        )?;
    }
    Ok(id)
}

pub fn replace_thought(conn: &Connection, thought: &Thought) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE thoughts SET title = ?1, note_markdown = ?2, thought_type = ?3, updated_at = ?4
         WHERE id = ?5",
        params![
            thought.title,
            thought.note_markdown,
            thought.thought_type,
            thought.updated_at,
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
    Ok(())
}

pub fn delete_thought(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute("DELETE FROM thoughts WHERE id = ?1", params![id])? > 0)
}

pub fn thought_title(conn: &Connection, id: ThoughtId) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT title FROM thoughts WHERE id = ?1", [id.0], |row| {
        row.get(0)
    })
    .optional()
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

pub fn link_kind_str(kind: LinkKind) -> &'static str {
    match kind {
        LinkKind::Child => "child",
        LinkKind::Jump => "jump",
    }
}

pub fn load_links(conn: &Connection) -> rusqlite::Result<Vec<Link>> {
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

pub fn insert_link(conn: &Connection, link: &ValidatedLink, now: i64) -> rusqlite::Result<LinkId> {
    conn.execute(
        "INSERT INTO links (source_id, target_id, kind, label, color, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            link.source_id.0,
            link.target_id.0,
            link_kind_str(link.kind),
            link.label,
            link.color,
            now
        ],
    )?;
    Ok(LinkId(conn.last_insert_rowid()))
}

pub fn delete_link(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute("DELETE FROM links WHERE id = ?1", params![id])? > 0)
}

pub fn record_event(conn: &Connection, event: &DomainEvent, now: i64) -> rusqlite::Result<()> {
    let payload = serde_json::to_string(event)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    conn.execute(
        "INSERT INTO events (kind, payload, created_at) VALUES (?1, ?2, ?3)",
        params![event.kind(), payload, now],
    )?;
    Ok(())
}

/// Seed the English/Japanese demo graph if the thoughts table is empty.
/// `HIPPOCOMPASS_NO_DEMO=1` disables this.
pub fn seed_demo_if_empty(conn: &Connection) -> rusqlite::Result<usize> {
    if std::env::var("HIPPOCOMPASS_NO_DEMO").ok().as_deref() == Some("1") {
        return Ok(0);
    }
    if count_thoughts(conn)? > 0 {
        return Ok(0);
    }
    let now = unix_now();
    let graph = demo_graph();
    let mut ids: std::collections::HashMap<&'static str, ThoughtId> =
        std::collections::HashMap::new();
    for thought in &graph.thoughts {
        let id = insert_thought(
            conn,
            &Thought {
                id: ThoughtId(0),
                title: thought.title.to_owned(),
                note_markdown: thought.note.to_owned(),
                thought_type: thought.thought_type.map(str::to_owned),
                tags: normalize_tags(thought.tags.iter().map(|tag| (*tag).to_owned()).collect()),
                created_at: now,
                updated_at: now,
            },
        )?;
        ids.insert(thought.key, id);
    }
    for link in &graph.links {
        let (Some(source), Some(target)) = (ids.get(link.source), ids.get(link.target)) else {
            continue;
        };
        conn.execute(
            "INSERT INTO links (source_id, target_id, kind, label, color, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                source.0,
                target.0,
                link_kind_str(link.kind),
                link.label,
                link.color,
                now
            ],
        )?;
    }
    Ok(graph.thoughts.len())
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

    #[test]
    fn thoughts_and_links_roundtrip_through_repo() {
        let conn = db::open_in_memory().unwrap();
        let draft = Thought {
            id: ThoughtId(0),
            title: "Language".into(),
            note_markdown: "Languages".into(),
            thought_type: Some("category".into()),
            tags: vec!["language".into()],
            created_at: 1,
            updated_at: 1,
        };
        let language = insert_thought(&conn, &draft).unwrap();
        let english = insert_thought(
            &conn,
            &Thought {
                id: ThoughtId(0),
                title: "English".into(),
                ..draft.clone()
            },
        )
        .unwrap();
        let link_id = insert_link(
            &conn,
            &ValidatedLink {
                source_id: language,
                target_id: english,
                kind: LinkKind::Child,
                label: None,
                color: None,
            },
            2,
        )
        .unwrap();

        let thoughts = load_thoughts(&conn).unwrap();
        assert_eq!(thoughts.len(), 2);
        assert!(thoughts.iter().any(|thought| thought.id == language));
        let links = load_links(&conn).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].id, link_id);
        assert_eq!(links[0].kind, LinkKind::Child);

        assert!(delete_link(&conn, link_id.0).unwrap());
        assert!(!delete_link(&conn, link_id.0).unwrap());
        assert!(delete_thought(&conn, language.0).unwrap());
        assert!(load_thought(&conn, language).unwrap().is_none());
    }

    #[test]
    fn seeds_demo_graph_once() {
        let conn = db::open_in_memory().unwrap();
        assert_eq!(seed_demo_if_empty(&conn).unwrap(), 7);
        assert_eq!(seed_demo_if_empty(&conn).unwrap(), 0);
        assert_eq!(load_thoughts(&conn).unwrap().len(), 7);
        assert_eq!(load_links(&conn).unwrap().len(), 8);
    }
}
