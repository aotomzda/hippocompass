-- Hippocompass initial schema (migration 1).
--
-- All timestamps are Unix seconds (INTEGER). State tables are authoritative;
-- the append-only `events` table is the event journal for undo/history and
-- future automation. `vec_chunks` is a sqlite-vec virtual table whose rowid
-- matches `embedding_chunks.id`.

CREATE TABLE IF NOT EXISTS thoughts (
    id              INTEGER PRIMARY KEY,
    title           TEXT    NOT NULL,
    note_markdown   TEXT    NOT NULL DEFAULT '',
    thought_type    TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS thought_tags (
    thought_id      INTEGER NOT NULL REFERENCES thoughts(id) ON DELETE CASCADE,
    tag             TEXT    NOT NULL,
    PRIMARY KEY (thought_id, tag)
);

CREATE TABLE IF NOT EXISTS links (
    id              INTEGER PRIMARY KEY,
    source_id       INTEGER NOT NULL REFERENCES thoughts(id) ON DELETE CASCADE,
    target_id       INTEGER NOT NULL REFERENCES thoughts(id) ON DELETE CASCADE,
    kind            TEXT    NOT NULL CHECK (kind IN ('child', 'jump')),
    label           TEXT,
    color           TEXT,
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_links_source ON links(source_id);
CREATE INDEX IF NOT EXISTS idx_links_target ON links(target_id);

CREATE TABLE IF NOT EXISTS attachments (
    id              INTEGER PRIMARY KEY,
    thought_id      INTEGER NOT NULL REFERENCES thoughts(id) ON DELETE CASCADE,
    file_name       TEXT    NOT NULL,
    mime_type       TEXT,
    byte_size       INTEGER NOT NULL,
    created_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS card_templates (
    id              INTEGER PRIMARY KEY,
    name            TEXT    NOT NULL,
    kind            TEXT    NOT NULL CHECK (kind IN ('basic', 'reversed', 'cloze', 'type_in', 'audio')),
    script_source   TEXT    NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS cards (
    id              INTEGER PRIMARY KEY,
    thought_id      INTEGER NOT NULL REFERENCES thoughts(id) ON DELETE CASCADE,
    template_id     INTEGER NOT NULL REFERENCES card_templates(id),
    kind            TEXT    NOT NULL CHECK (kind IN ('basic', 'reversed', 'cloze', 'type_in', 'audio')),
    front           TEXT    NOT NULL,
    back            TEXT    NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS review_state (
    card_id         INTEGER PRIMARY KEY REFERENCES cards(id) ON DELETE CASCADE,
    memory_state    TEXT    NOT NULL DEFAULT 'new'
                    CHECK (memory_state IN ('new', 'learning', 'review', 'relearning')),
    due_at          INTEGER NOT NULL,
    stability       REAL    NOT NULL DEFAULT 0,
    difficulty      REAL    NOT NULL DEFAULT 0,
    reps            INTEGER NOT NULL DEFAULT 0,
    lapses          INTEGER NOT NULL DEFAULT 0,
    last_review_at  INTEGER
);

CREATE TABLE IF NOT EXISTS review_log (
    id                 INTEGER PRIMARY KEY,
    card_id            INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    rating             TEXT    NOT NULL CHECK (rating IN ('again', 'hard', 'good', 'easy')),
    reviewed_at        INTEGER NOT NULL,
    answer_transcript  TEXT,
    similarity         REAL,
    scheduled_days     REAL    NOT NULL,
    elapsed_days       REAL    NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_review_log_card ON review_log(card_id);

CREATE TABLE IF NOT EXISTS saved_filters (
    id                  INTEGER PRIMARY KEY,
    name                TEXT    NOT NULL,
    query               TEXT    NOT NULL,
    daily_new_limit     INTEGER NOT NULL DEFAULT 20,
    daily_review_limit  INTEGER NOT NULL DEFAULT 200,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL
);

-- Append-only journal. `payload` is the serialized DomainEvent JSON.
CREATE TABLE IF NOT EXISTS events (
    id          INTEGER PRIMARY KEY,
    kind        TEXT    NOT NULL,
    payload     TEXT    NOT NULL,
    created_at  INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_events_created ON events(created_at);

-- Full-text search over thoughts (kept in sync by triggers).
CREATE VIRTUAL TABLE IF NOT EXISTS thoughts_fts USING fts5(
    title,
    note_markdown,
    content = 'thoughts',
    content_rowid = 'id'
);

CREATE TRIGGER IF NOT EXISTS thoughts_ai AFTER INSERT ON thoughts BEGIN
    INSERT INTO thoughts_fts(rowid, title, note_markdown)
    VALUES (new.id, new.title, new.note_markdown);
END;

CREATE TRIGGER IF NOT EXISTS thoughts_ad AFTER DELETE ON thoughts BEGIN
    INSERT INTO thoughts_fts(thoughts_fts, rowid, title, note_markdown)
    VALUES ('delete', old.id, old.title, old.note_markdown);
END;

CREATE TRIGGER IF NOT EXISTS thoughts_au AFTER UPDATE ON thoughts BEGIN
    INSERT INTO thoughts_fts(thoughts_fts, rowid, title, note_markdown)
    VALUES ('delete', old.id, old.title, old.note_markdown);
    INSERT INTO thoughts_fts(rowid, title, note_markdown)
    VALUES (new.id, new.title, new.note_markdown);
END;

-- Chunk metadata for semantic search; rowid in `vec_chunks` equals `id` here.
CREATE TABLE IF NOT EXISTS embedding_chunks (
    id          INTEGER PRIMARY KEY,
    thought_id  INTEGER NOT NULL REFERENCES thoughts(id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL,
    model       TEXT    NOT NULL,
    dim         INTEGER NOT NULL,
    created_at  INTEGER NOT NULL
);

-- Vector index (sqlite-vec). 768 = EmbeddingGemma default output dimension.
CREATE VIRTUAL TABLE IF NOT EXISTS vec_chunks USING vec0(
    embedding float[768]
);

PRAGMA user_version = 1;
