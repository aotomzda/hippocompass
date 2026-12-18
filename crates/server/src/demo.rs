//! Seed a small English/Japanese demo graph through the real schema so the first
//! Rune Plex prototype has meaningful thoughts and links to render.

use rusqlite::{Connection, params};

/// Seed demo data if the thoughts table is empty. Set `HIPPOCOMPASS_NO_DEMO=1`
/// to skip. Returns how many thoughts were created.
pub fn seed_if_empty(conn: &Connection) -> rusqlite::Result<usize> {
    if std::env::var("HIPPOCOMPASS_NO_DEMO").ok().as_deref() == Some("1") {
        return Ok(0);
    }
    let existing: i64 = conn.query_row("SELECT count(*) FROM thoughts", [], |row| row.get(0))?;
    if existing > 0 {
        return Ok(0);
    }
    let now = time_now();
    let language = insert_thought(
        conn,
        "Language",
        "Languages I'm learning. A shared parent for English and Japanese.",
        Some("category"),
        &["language"],
        now,
    )?;
    let english = insert_thought(
        conn,
        "English",
        "English language learning.",
        Some("language"),
        &["language", "english"],
        now,
    )?;
    let japanese = insert_thought(
        conn,
        "Japanese",
        "日本語の学習。Japanese language learning.",
        Some("language"),
        &["language", "japanese"],
        now,
    )?;
    let english_vocab = insert_thought(
        conn,
        "Vocabulary",
        "English words I am collecting.",
        Some("vocabulary"),
        &["english", "vocabulary"],
        now,
    )?;
    let japanese_vocab = insert_thought(
        conn,
        "語彙",
        "Japanese vocabulary I am collecting.",
        Some("vocabulary"),
        &["japanese", "vocabulary"],
        now,
    )?;
    let apple_en = insert_thought(
        conn,
        "apple",
        "An apple (fruit). English word.",
        Some("word"),
        &["english", "word", "fruit"],
        now,
    )?;
    let apple_ja = insert_thought(
        conn,
        "りんご",
        "Apple (fruit) in Japanese.",
        Some("word"),
        &["japanese", "word", "fruit"],
        now,
    )?;

    // Hierarchy: parent -> child.
    insert_link(conn, language, english, "child", None, None, now)?;
    insert_link(conn, language, japanese, "child", None, None, now)?;
    insert_link(conn, english, english_vocab, "child", None, None, now)?;
    insert_link(conn, japanese, japanese_vocab, "child", None, None, now)?;
    insert_link(conn, english_vocab, apple_en, "child", None, None, now)?;
    insert_link(conn, japanese_vocab, apple_ja, "child", None, None, now)?;

    // Parallel / associative relations: translations and combined vocabulary.
    insert_link(
        conn,
        apple_en,
        apple_ja,
        "jump",
        Some("same meaning (apple ↔ りんご)"),
        Some("#c9a227"),
        now,
    )?;
    insert_link(
        conn,
        english_vocab,
        japanese_vocab,
        "jump",
        Some("combined vocabulary"),
        Some("#6f8799"),
        now,
    )?;
    Ok(7)
}

fn insert_thought(
    conn: &Connection,
    title: &str,
    note: &str,
    thought_type: Option<&str>,
    tags: &[&str],
    now: i64,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO thoughts (title, note_markdown, thought_type, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![title, note, thought_type, now, now],
    )?;
    let id = conn.last_insert_rowid();
    for tag in tags {
        conn.execute(
            "INSERT OR IGNORE INTO thought_tags (thought_id, tag) VALUES (?1, ?2)",
            params![id, tag],
        )?;
    }
    Ok(id)
}

fn insert_link(
    conn: &Connection,
    source: i64,
    target: i64,
    kind: &str,
    label: Option<&str>,
    color: Option<&str>,
    now: i64,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO links (source_id, target_id, kind, label, color, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![source, target, kind, label, color, now],
    )?;
    Ok(conn.last_insert_rowid())
}

fn time_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_demo_graph_once() {
        let conn = crate::db::open_in_memory().unwrap();
        assert_eq!(seed_if_empty(&conn).unwrap(), 7);
        assert_eq!(seed_if_empty(&conn).unwrap(), 0);
        let links: i64 = conn
            .query_row("SELECT count(*) FROM links", [], |row| row.get(0))
            .unwrap();
        assert_eq!(links, 8);
    }
}
