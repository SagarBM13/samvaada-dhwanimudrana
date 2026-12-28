use rusqlite::{Connection, OptionalExtension, Result as SqlResult, params};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use serde::{Deserialize, Serialize};

/// Thread-safe SQLite connection wrapped in an Arc<Mutex> so it can be cloned
/// cheaply into audio callbacks without additional wrapper types.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    app_data_dir: PathBuf,
}

// Keep the existing tuple-field access working via a Deref shim.
impl std::ops::Deref for Database {
    type Target = Arc<Mutex<Connection>>;
    fn deref(&self) -> &Self::Target { &self.conn }
}

impl Database {
    pub fn open(path: &Path) -> SqlResult<Self> {
        let app_data_dir = path.parent().unwrap_or(path).to_path_buf();
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
        run_migrations(&conn)?;
        Ok(Database { conn: Arc::new(Mutex::new(conn)), app_data_dir })
    }

    pub fn app_data_dir(&self) -> &Path {
        &self.app_data_dir
    }
}

fn run_migrations(conn: &Connection) -> SqlResult<()> {
    conn.execute_batch("
        CREATE TABLE IF NOT EXISTS schema_version (
            version INTEGER PRIMARY KEY
        );
    ")?;

    // COALESCE handles a fresh (empty) table without needing a sentinel insert.
    // MAX(version) instead of SELECT version avoids a UNIQUE violation when a
    // previous partial run left stale rows behind.
    let version: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), -1) FROM schema_version",
        [],
        |r| r.get(0),
    )?;

    if version < 1 {
        conn.execute_batch("
            CREATE TABLE IF NOT EXISTS sessions (
                session_id TEXT PRIMARY KEY,
                status TEXT NOT NULL CHECK(status IN (
                    'recording','paused','interrupted','recovering',
                    'finalizing','completed','failed'
                )),
                started_at INTEGER NOT NULL,
                ended_at INTEGER,
                has_meeting_audio INTEGER NOT NULL DEFAULT 0,
                duration_sec REAL,
                chunk_count INTEGER,
                live_segment_count INTEGER
            );

            CREATE TABLE IF NOT EXISTS audio_chunks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
                source TEXT NOT NULL CHECK(source IN ('microphone','system_audio')),
                seq_num INTEGER NOT NULL,
                file_path TEXT,
                samples BLOB,
                sample_rate INTEGER NOT NULL DEFAULT 16000,
                channels INTEGER NOT NULL DEFAULT 1,
                duration_sec REAL,
                persist_status TEXT NOT NULL DEFAULT 'saved'
                    CHECK(persist_status IN ('saving','saved','failed')),
                transcription_status TEXT NOT NULL DEFAULT 'pending'
                    CHECK(transcription_status IN ('pending','processing','transcribed','failed')),
                error_detail TEXT,
                UNIQUE(session_id, source, seq_num)
            );

            CREATE INDEX IF NOT EXISTS idx_audio_chunks_session
                ON audio_chunks(session_id, source, seq_num);

            CREATE TABLE IF NOT EXISTS transcript_segments (
                segment_id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
                source TEXT NOT NULL CHECK(source IN ('microphone','system_audio')),
                start_time_sec REAL NOT NULL,
                end_time_sec REAL,
                text TEXT NOT NULL,
                is_final INTEGER NOT NULL DEFAULT 0,
                model_id TEXT,
                created_at INTEGER NOT NULL DEFAULT (unixepoch())
            );

            CREATE INDEX IF NOT EXISTS idx_transcript_session
                ON transcript_segments(session_id, start_time_sec);

            DELETE FROM schema_version;
            INSERT INTO schema_version (version) VALUES (1);
        ")?;
    }

    if version < 2 {
        conn.execute_batch("
            -- File-based audio segment manifest (replaces in-DB BLOBs from audio_chunks).
            -- Each row points to a ~30-second WAV file on disk.
            CREATE TABLE IF NOT EXISTS audio_segments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
                source TEXT NOT NULL CHECK(source IN ('microphone','system_audio')),
                seq_num INTEGER NOT NULL,
                file_path TEXT NOT NULL,
                sha256 TEXT,
                samples_count INTEGER NOT NULL DEFAULT 0,
                duration_sec REAL,
                status TEXT NOT NULL DEFAULT 'writing'
                    CHECK(status IN ('writing','complete','failed')),
                created_at INTEGER NOT NULL DEFAULT (unixepoch()),
                UNIQUE(session_id, source, seq_num)
            );

            CREATE INDEX IF NOT EXISTS idx_audio_segments_session
                ON audio_segments(session_id, source, seq_num);

            -- Meeting-level metadata (title, future calendar link).
            CREATE TABLE IF NOT EXISTS meetings (
                session_id TEXT PRIMARY KEY REFERENCES sessions(session_id) ON DELETE CASCADE,
                title TEXT,
                calendar_event_id TEXT
            );

            -- AI-generated notes (summary, decisions, action items).
            CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
                summary_json TEXT,
                provider TEXT NOT NULL DEFAULT 'local',
                model_id TEXT,
                status TEXT NOT NULL DEFAULT 'pending'
                    CHECK(status IN ('pending','generating','complete','failed')),
                error_detail TEXT,
                created_at INTEGER NOT NULL DEFAULT (unixepoch())
            );

            -- Persistent background job queue (final_transcribe, summarize).
            CREATE TABLE IF NOT EXISTS jobs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
                job_type TEXT NOT NULL CHECK(job_type IN ('final_transcribe','summarize')),
                state TEXT NOT NULL DEFAULT 'queued'
                    CHECK(state IN ('queued','running','complete','failed')),
                attempts INTEGER NOT NULL DEFAULT 0,
                error_detail TEXT,
                created_at INTEGER NOT NULL DEFAULT (unixepoch()),
                updated_at INTEGER NOT NULL DEFAULT (unixepoch())
            );

            CREATE INDEX IF NOT EXISTS idx_jobs_state
                ON jobs(state, session_id);

            -- Full-text search over transcript text.
            CREATE VIRTUAL TABLE IF NOT EXISTS transcript_fts
                USING fts5(
                    text,
                    session_id UNINDEXED,
                    segment_id UNINDEXED,
                    content='transcript_segments',
                    content_rowid='rowid'
                );

            -- Keep FTS index in sync with transcript_segments.
            CREATE TRIGGER IF NOT EXISTS transcript_fts_insert
                AFTER INSERT ON transcript_segments BEGIN
                    INSERT INTO transcript_fts(rowid, text, session_id, segment_id)
                    VALUES (new.rowid, new.text, new.session_id, new.segment_id);
                END;

            CREATE TRIGGER IF NOT EXISTS transcript_fts_delete
                AFTER DELETE ON transcript_segments BEGIN
                    INSERT INTO transcript_fts(transcript_fts, rowid, text, session_id, segment_id)
                    VALUES ('delete', old.rowid, old.text, old.session_id, old.segment_id);
                END;

            CREATE TRIGGER IF NOT EXISTS transcript_fts_update
                AFTER UPDATE ON transcript_segments BEGIN
                    INSERT INTO transcript_fts(transcript_fts, rowid, text, session_id, segment_id)
                    VALUES ('delete', old.rowid, old.text, old.session_id, old.segment_id);
                    INSERT INTO transcript_fts(rowid, text, session_id, segment_id)
                    VALUES (new.rowid, new.text, new.session_id, new.segment_id);
                END;

            DELETE FROM schema_version;
            INSERT INTO schema_version (version) VALUES (2);
        ")?;
    }

    if version < 3 {
        conn.execute_batch("
            -- Name of the meeting participant who said a system-audio line,
            -- read from the meeting app's window. NULL = unknown (shown as MTG).
            ALTER TABLE transcript_segments ADD COLUMN speaker_name TEXT;

            -- Active-speaker change points observed in the meeting app's UI.
            -- `t_sec` is on the same session timeline as transcript segments
            -- (system-audio seconds since session start). `name` NULL means
            -- nobody was shown as speaking from this point on.
            CREATE TABLE IF NOT EXISTS speaker_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
                t_sec REAL NOT NULL,
                name TEXT,
                app TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_speaker_events_session
                ON speaker_events(session_id, t_sec);

            -- Small key/value store for user preferences owned by the backend.
            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            DELETE FROM schema_version;
            INSERT INTO schema_version (version) VALUES (3);
        ")?;
    }

    if version < 4 {
        migrate_v4_markdown_notes(conn)?;
    }

    if version < 5 {
        conn.execute_batch("
            BEGIN;
            -- Notes template the notes were written with; NULL = topic headings.
            ALTER TABLE notes ADD COLUMN template TEXT;
            -- When the user last edited the AI notes; NULL = never.
            ALTER TABLE notes ADD COLUMN edited_at INTEGER;
            DELETE FROM schema_version;
            INSERT INTO schema_version (version) VALUES (5);
            COMMIT;
        ")?;
    }

    Ok(())
}

/// v4: notes become Markdown (`summary_md`) and sessions gain the user's own
/// rough notes. Existing JSON notes are converted so there is one format.
fn migrate_v4_markdown_notes(conn: &Connection) -> SqlResult<()> {
    conn.execute_batch("
        BEGIN;
        ALTER TABLE notes ADD COLUMN summary_md TEXT;
        ALTER TABLE sessions ADD COLUMN user_notes TEXT;
    ")?;
    let legacy: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, summary_json FROM notes WHERE summary_json IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<SqlResult<_>>()?
    };
    for (id, json) in legacy {
        if let Some(md) = legacy_notes_markdown(&json) {
            conn.execute("UPDATE notes SET summary_md = ?1 WHERE id = ?2", params![md, id])?;
        }
    }
    conn.execute_batch("
        UPDATE notes SET summary_json = NULL WHERE summary_md IS NOT NULL;
        DELETE FROM schema_version;
        INSERT INTO schema_version (version) VALUES (4);
        COMMIT;
    ")
}

/// Converts a pre-v4 `{summary, decisions, action_items, open_questions}`
/// note into the Markdown shape current notes use.
fn legacy_notes_markdown(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut md = String::new();
    let mut section = |heading: &str, items: Vec<String>| {
        if items.is_empty() {
            return;
        }
        if !md.is_empty() {
            md.push('\n');
        }
        md.push_str(&format!("### {heading}\n"));
        for item in items {
            md.push_str(&format!("- {item}\n"));
        }
    };
    let strings = |key: &str| -> Vec<String> {
        v[key]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    if let Some(summary) = v["summary"].as_str().filter(|s| !s.trim().is_empty()) {
        section("Summary", vec![summary.trim().to_string()]);
    }
    section("Decisions", strings("decisions"));
    section("Open questions", strings("open_questions"));
    let actions = v["action_items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|item| {
                    let task = item["task"].as_str()?.trim();
                    let owner = item["owner"].as_str().unwrap_or("unassigned").trim();
                    Some(format!("{owner}: {task}"))
                })
                .collect()
        })
        .unwrap_or_default();
    section("Next steps", actions);
    (!md.is_empty()).then(|| md.trim_end().to_string())
}

// ── Session operations ────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SessionRow {
    pub session_id: String,
    pub status: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub has_meeting_audio: bool,
    pub duration_sec: Option<f64>,
    pub chunk_count: Option<i64>,
    pub live_segment_count: Option<i64>,
    /// Meeting name from the `meetings` table; None when never named.
    #[serde(default)]
    pub title: Option<String>,
    /// Distinct named meeting participants heard on system audio.
    #[serde(default)]
    pub participants: Vec<String>,
}

/// Inserts the session and, when given, its meeting name in one transaction.
pub fn insert_session(db: &Database, s: &SessionRow) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO sessions
            (session_id, status, started_at, has_meeting_audio)
         VALUES (?1, ?2, ?3, ?4)",
        params![s.session_id, s.status, s.started_at, s.has_meeting_audio as i32],
    )?;
    if let Some(title) = &s.title {
        write_meeting_title(&tx, &s.session_id, title)?;
    }
    tx.commit()
}

pub fn update_session_status(db: &Database, session_id: &str, status: &str) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    let ended_at: Option<i64> = if status == "completed" || status == "failed" {
        Some(chrono_now_secs())
    } else {
        None
    };
    conn.execute(
        "UPDATE sessions SET status = ?1, ended_at = COALESCE(?2, ended_at) WHERE session_id = ?3",
        params![status, ended_at, session_id],
    )?;
    Ok(())
}

pub fn update_session_stats(
    db: &Database,
    session_id: &str,
    duration_sec: f64,
    chunk_count: i64,
    live_segment_count: i64,
) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "UPDATE sessions
         SET duration_sec = ?1, chunk_count = ?2, live_segment_count = ?3
         WHERE session_id = ?4",
        params![duration_sec, chunk_count, live_segment_count, session_id],
    )?;
    Ok(())
}

pub fn get_session(db: &Database, session_id: &str) -> SqlResult<Option<SessionRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(&format!(
        "SELECT s.session_id, s.status, s.started_at, s.ended_at, s.has_meeting_audio,
                s.duration_sec, s.chunk_count, s.live_segment_count, m.title, {PARTICIPANTS_SQL}
         FROM sessions s LEFT JOIN meetings m ON m.session_id = s.session_id WHERE s.session_id = ?1"
    ))?;
    let mut rows = stmt.query_map(params![session_id], map_session_row)?;
    rows.next().transpose()
}

pub fn list_sessions(db: &Database) -> SqlResult<Vec<SessionRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(&format!(
        "SELECT s.session_id, s.status, s.started_at, s.ended_at, s.has_meeting_audio,
                s.duration_sec, s.chunk_count, s.live_segment_count, m.title, {PARTICIPANTS_SQL}
         FROM sessions s LEFT JOIN meetings m ON m.session_id = s.session_id ORDER BY s.started_at DESC"
    ))?;
    let rows = stmt.query_map([], map_session_row)?;
    rows.collect()
}

pub fn find_interrupted_session(db: &Database) -> SqlResult<Option<SessionRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(&format!(
        "SELECT s.session_id, s.status, s.started_at, s.ended_at, s.has_meeting_audio,
                s.duration_sec, s.chunk_count, s.live_segment_count, m.title, {PARTICIPANTS_SQL}
         FROM sessions s LEFT JOIN meetings m ON m.session_id = s.session_id
         WHERE s.status IN ('recording','paused','interrupted','recovering','finalizing')
         ORDER BY s.started_at DESC
         LIMIT 1"
    ))?;
    let mut rows = stmt.query_map([], map_session_row)?;
    rows.next().transpose()
}

pub fn delete_session(db: &Database, session_id: &str) -> SqlResult<()> {
    {
        let conn = db.lock().unwrap();
        conn.execute("DELETE FROM sessions WHERE session_id = ?1", params![session_id])?;
    }
    let dir = session_audio_dir(db, session_id);
    if let Err(e) = std::fs::remove_dir_all(&dir) {
        if e.kind() != std::io::ErrorKind::NotFound {
            log::warn!("[storage] could not remove audio for deleted session {session_id}: {e}");
        }
    }
    Ok(())
}

/// Folder holding every session's recorded audio, one subfolder per session.
pub fn sessions_dir(db: &Database) -> PathBuf {
    db.app_data_dir().join("sessions")
}

/// Folder holding one session's recorded audio.
pub fn session_audio_dir(db: &Database, session_id: &str) -> PathBuf {
    sessions_dir(db).join(session_id)
}

/// Removes audio folders whose session no longer exists (deleted before audio
/// was removed with it, or a delete that could not remove the folder).
/// Only folders named like a session id are touched. Returns bytes freed.
pub fn remove_orphan_audio(db: &Database) -> SqlResult<u64> {
    let known: std::collections::HashSet<String> = {
        let conn = db.lock().unwrap();
        let mut stmt = conn.prepare("SELECT session_id FROM sessions")?;
        let ids = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<SqlResult<_>>()?;
        ids
    };
    let Ok(entries) = std::fs::read_dir(sessions_dir(db)) else { return Ok(0) };
    let mut freed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if !is_dir || !looks_like_session_id(&name) || known.contains(&name) {
            continue;
        }
        let size = dir_bytes(&entry.path());
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => {
                log::info!("[storage] removed audio of deleted session {name}");
                freed += size;
            }
            Err(e) => log::warn!("[storage] could not remove orphaned audio {name}: {e}"),
        }
    }
    Ok(freed)
}

fn looks_like_session_id(name: &str) -> bool {
    name.len() == 36
        && name.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| match e.metadata() {
                    Ok(m) if m.is_dir() => dir_bytes(&e.path()),
                    Ok(m) => m.len(),
                    Err(_) => 0,
                })
                .sum()
        })
        .unwrap_or(0)
}

fn map_session_row(row: &rusqlite::Row<'_>) -> SqlResult<SessionRow> {
    Ok(SessionRow {
        session_id: row.get(0)?,
        status: row.get(1)?,
        started_at: row.get(2)?,
        ended_at: row.get(3)?,
        has_meeting_audio: row.get::<_, i32>(4)? != 0,
        duration_sec: row.get(5)?,
        chunk_count: row.get(6)?,
        live_segment_count: row.get(7)?,
        title: row.get(8)?,
        participants: row
            .get::<_, Option<String>>(9)?
            .map(|joined| joined.split('\u{1f}').map(str::to_string).collect())
            .unwrap_or_default(),
    })
}

/// Unit-separator-joined distinct speaker names for session `s`.
const PARTICIPANTS_SQL: &str = "(SELECT group_concat(name, char(31)) FROM
    (SELECT DISTINCT t.speaker_name AS name FROM transcript_segments t
     WHERE t.session_id = s.session_id AND t.source = 'system_audio'
       AND t.speaker_name IS NOT NULL AND trim(t.speaker_name) <> ''))";

// ── Audio chunk operations ────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize)]
pub struct AudioChunkRow {
    pub id: Option<i64>,
    pub session_id: String,
    pub source: String,
    pub seq_num: i64,
    pub samples: Vec<f32>,
    pub sample_rate: i32,
    pub channels: i32,
    pub duration_sec: Option<f64>,
    pub transcription_status: String,
}

pub fn append_audio_chunk(db: &Database, chunk: &AudioChunkRow) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    // Convert Float32 samples to bytes for BLOB storage
    let bytes: Vec<u8> = chunk.samples.iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    conn.execute(
        "INSERT OR IGNORE INTO audio_chunks
            (session_id, source, seq_num, samples, sample_rate, channels,
             duration_sec, persist_status, transcription_status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'saved', 'pending')",
        params![
            chunk.session_id, chunk.source, chunk.seq_num,
            bytes, chunk.sample_rate, chunk.channels, chunk.duration_sec
        ],
    )?;
    Ok(())
}

pub fn get_max_seq_num(db: &Database, session_id: &str, source: &str) -> SqlResult<i64> {
    let conn = db.lock().unwrap();
    let result: SqlResult<i64> = conn.query_row(
        "SELECT COALESCE(MAX(seq_num), -1) FROM audio_chunks
         WHERE session_id = ?1 AND source = ?2",
        params![session_id, source],
        |r| r.get(0),
    );
    result
}

pub fn estimate_session_duration(db: &Database, session_id: &str, sample_rate: i32) -> SqlResult<f64> {
    let conn = db.lock().unwrap();
    let total_bytes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(length(samples)), 0) FROM audio_chunks
         WHERE session_id = ?1 AND source = 'microphone'",
        params![session_id],
        |r| r.get(0),
    )?;
    // Each sample is 4 bytes (f32)
    let total_samples = total_bytes / 4;
    Ok(total_samples as f64 / sample_rate as f64)
}

pub fn load_audio_chunks(
    db: &Database,
    session_id: &str,
    source: &str,
    after_seq_num: i64,
    target_samples: usize,
) -> SqlResult<Vec<(i64, Vec<f32>)>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(
        "SELECT seq_num, samples FROM audio_chunks
         WHERE session_id = ?1 AND source = ?2 AND seq_num > ?3
         ORDER BY seq_num ASC"
    )?;
    let mut rows = stmt.query(params![session_id, source, after_seq_num])?;
    let mut result = Vec::new();
    let mut accumulated = 0usize;

    while let Some(row) = rows.next()? {
        let seq_num: i64 = row.get(0)?;
        let bytes: Vec<u8> = row.get(1)?;
        let samples: Vec<f32> = bytes.chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        accumulated += samples.len();
        result.push((seq_num, samples));
        if accumulated >= target_samples {
            break;
        }
    }
    Ok(result)
}

pub fn delete_processed_chunks(
    db: &Database,
    session_id: &str,
    source: &str,
    up_to_seq_num: i64,
) -> SqlResult<usize> {
    let conn = db.lock().unwrap();
    let n = conn.execute(
        "DELETE FROM audio_chunks
         WHERE session_id = ?1 AND source = ?2 AND seq_num <= ?3",
        params![session_id, source, up_to_seq_num],
    )?;
    Ok(n)
}

// ── Transcript segment operations ─────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TranscriptSegmentRow {
    pub segment_id: String,
    pub session_id: String,
    pub source: String,
    pub start_time_sec: f64,
    pub end_time_sec: Option<f64>,
    pub text: String,
    pub is_final: bool,
    pub model_id: Option<String>,
    /// Participant name for system-audio lines; `None` when unknown.
    #[serde(default)]
    pub speaker_name: Option<String>,
}

pub fn save_transcript_segment(db: &Database, seg: &TranscriptSegmentRow) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO transcript_segments
            (segment_id, session_id, source, start_time_sec, end_time_sec,
             text, is_final, model_id, speaker_name)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            seg.segment_id, seg.session_id, seg.source,
            seg.start_time_sec, seg.end_time_sec,
            seg.text, seg.is_final as i32, seg.model_id, seg.speaker_name
        ],
    )?;
    Ok(())
}

/// Swaps a session's final transcript for `segs` in one transaction.
pub fn replace_final_segments(
    db: &Database,
    session_id: &str,
    segs: &[TranscriptSegmentRow],
) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "DELETE FROM transcript_segments WHERE session_id = ?1 AND is_final = 1",
        params![session_id],
    )?;
    for seg in segs {
        tx.execute(
            "INSERT OR REPLACE INTO transcript_segments
                (segment_id, session_id, source, start_time_sec, end_time_sec,
                 text, is_final, model_id, speaker_name)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8)",
            params![
                seg.segment_id, seg.session_id, seg.source,
                seg.start_time_sec, seg.end_time_sec,
                seg.text, seg.model_id, seg.speaker_name
            ],
        )?;
    }
    tx.commit()
}

pub fn save_transcript_segments(db: &Database, segs: &[TranscriptSegmentRow]) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    let tx = conn.unchecked_transaction()?;
    for seg in segs {
        tx.execute(
            "INSERT OR REPLACE INTO transcript_segments
                (segment_id, session_id, source, start_time_sec, end_time_sec,
                 text, is_final, model_id, speaker_name)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                seg.segment_id, seg.session_id, seg.source,
                seg.start_time_sec, seg.end_time_sec,
                seg.text, seg.is_final as i32, seg.model_id, seg.speaker_name
            ],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// The transcript a meeting is read as: the re-transcribed final segments
/// once any exist, otherwise the live segments captured while recording.
pub fn get_meeting_transcript(
    db: &Database,
    session_id: &str,
) -> SqlResult<Vec<TranscriptSegmentRow>> {
    Ok(preferred_segments(get_transcript_segments(db, session_id)?))
}

fn preferred_segments(segments: Vec<TranscriptSegmentRow>) -> Vec<TranscriptSegmentRow> {
    if segments.iter().any(|s| s.is_final) {
        segments.into_iter().filter(|s| s.is_final).collect()
    } else {
        segments
    }
}

pub fn get_transcript_segments(
    db: &Database,
    session_id: &str,
) -> SqlResult<Vec<TranscriptSegmentRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(
        "SELECT segment_id, session_id, source, start_time_sec, end_time_sec,
                text, is_final, model_id, speaker_name
         FROM transcript_segments
         WHERE session_id = ?1
         ORDER BY start_time_sec ASC"
    )?;
    let rows = stmt.query_map(params![session_id], |row| {
        Ok(TranscriptSegmentRow {
            segment_id: row.get(0)?,
            session_id: row.get(1)?,
            source: row.get(2)?,
            start_time_sec: row.get(3)?,
            end_time_sec: row.get(4)?,
            text: row.get(5)?,
            is_final: row.get::<_, i32>(6)? != 0,
            model_id: row.get(7)?,
            speaker_name: row.get(8)?,
        })
    })?;
    rows.collect()
}

pub fn clear_transcript_segments(db: &Database, session_id: &str) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "DELETE FROM transcript_segments WHERE session_id = ?1",
        params![session_id],
    )?;
    Ok(())
}

// ── Audio segment operations (file-based, schema v2) ─────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AudioSegmentRow {
    pub session_id: String,
    pub source: String,
    pub seq_num: i64,
    pub file_path: String,
    pub sha256: Option<String>,
    pub samples_count: i64,
    pub duration_sec: Option<f64>,
    pub status: String,
}

/// Insert a new segment manifest row (status = 'writing'). Returns the rowid.
pub fn insert_audio_segment(db: &Database, seg: &AudioSegmentRow) -> SqlResult<i64> {
    let conn = db.lock().unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO audio_segments
            (session_id, source, seq_num, file_path, samples_count, status)
         VALUES (?1, ?2, ?3, ?4, ?5, 'writing')",
        params![seg.session_id, seg.source, seg.seq_num, seg.file_path, seg.samples_count],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Segments still marked as being written: `(id, file_path)`.
pub fn list_writing_segments(db: &Database) -> SqlResult<Vec<(i64, String)>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare("SELECT id, file_path FROM audio_segments WHERE status = 'writing'")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

pub fn mark_audio_segment_failed(db: &Database, id: i64) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute("UPDATE audio_segments SET status = 'failed' WHERE id = ?1", params![id])?;
    Ok(())
}

/// Mark a segment complete with final sample count, duration, and SHA-256.
pub fn update_audio_segment_complete(
    db: &Database,
    id: i64,
    samples_count: i64,
    duration_sec: f64,
    sha256: &str,
) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "UPDATE audio_segments
         SET status = 'complete', samples_count = ?1, duration_sec = ?2, sha256 = ?3
         WHERE id = ?4",
        params![samples_count, duration_sec, sha256, id],
    )?;
    Ok(())
}

/// List all complete segments for a session in sequence order (for recovery/export).
pub fn list_audio_segments(
    db: &Database,
    session_id: &str,
    source: &str,
) -> SqlResult<Vec<AudioSegmentRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(
        "SELECT session_id, source, seq_num, file_path, sha256,
                samples_count, duration_sec, status
         FROM audio_segments
         WHERE session_id = ?1 AND source = ?2
         ORDER BY seq_num ASC",
    )?;
    let rows = stmt.query_map(params![session_id, source], |row| {
        Ok(AudioSegmentRow {
            session_id: row.get(0)?,
            source: row.get(1)?,
            seq_num: row.get(2)?,
            file_path: row.get(3)?,
            sha256: row.get(4)?,
            samples_count: row.get(5)?,
            duration_sec: row.get(6)?,
            status: row.get(7)?,
        })
    })?;
    rows.collect()
}

// ── Job queue operations ──────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JobRow {
    pub id: i64,
    pub session_id: String,
    pub job_type: String,
    pub state: String,
    pub attempts: i64,
    pub error_detail: Option<String>,
}

/// Enqueue a new job. Returns the new job id.
pub fn insert_job(db: &Database, session_id: &str, job_type: &str) -> SqlResult<i64> {
    let conn = db.lock().unwrap();
    conn.execute(
        "INSERT INTO jobs (session_id, job_type, state, attempts)
         VALUES (?1, ?2, 'queued', 0)",
        params![session_id, job_type],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Atomically claim the oldest queued job: sets state → 'running', increments
/// attempts, and returns the row. Returns None when the queue is empty.
/// Returns jobs left `running` by a previous app process (quit, crash or
/// restart mid-job) to the queue, and their notes to `pending`, so the job
/// runner picks them up again. Call once at startup, before the runner starts;
/// only one app process uses the database. Attempts are kept, so the runner's
/// attempt limit still stops a job that keeps failing. Returns jobs requeued.
pub fn requeue_interrupted_jobs(db: &Database) -> SqlResult<usize> {
    let conn = db.lock().unwrap();
    let tx = conn.unchecked_transaction()?;
    let jobs = tx.execute(
        "UPDATE jobs SET state = 'queued', updated_at = unixepoch() WHERE state = 'running'",
        [],
    )?;
    tx.execute("UPDATE notes SET status = 'pending' WHERE status = 'generating'", [])?;
    tx.commit()?;
    Ok(jobs)
}

pub fn claim_next_job(db: &Database) -> SqlResult<Option<JobRow>> {
    let conn = db.lock().unwrap();
    let row: Option<JobRow> = {
        let mut stmt = conn.prepare(
            "SELECT id, session_id, job_type, state, attempts, error_detail
             FROM jobs WHERE state = 'queued'
             ORDER BY created_at ASC LIMIT 1",
        )?;
        let mut rows = stmt.query_map([], |r| {
            Ok(JobRow {
                id: r.get(0)?,
                session_id: r.get(1)?,
                job_type: r.get(2)?,
                state: r.get(3)?,
                attempts: r.get(4)?,
                error_detail: r.get(5)?,
            })
        })?;
        rows.next().transpose()?
    };

    if let Some(ref j) = row {
        conn.execute(
            "UPDATE jobs SET state = 'running', attempts = attempts + 1,
                             updated_at = unixepoch()
             WHERE id = ?1",
            params![j.id],
        )?;
    }
    Ok(row)
}

pub fn complete_job(db: &Database, id: i64) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "UPDATE jobs SET state = 'complete', updated_at = unixepoch() WHERE id = ?1",
        params![id],
    )?;
    Ok(())
}

pub fn fail_job(db: &Database, id: i64, error: &str) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "UPDATE jobs SET state = 'failed', error_detail = ?1, updated_at = unixepoch()
         WHERE id = ?2",
        params![error, id],
    )?;
    Ok(())
}

pub fn list_jobs(db: &Database, session_id: &str) -> SqlResult<Vec<JobRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(
        "SELECT id, session_id, job_type, state, attempts, error_detail
         FROM jobs WHERE session_id = ?1 ORDER BY created_at ASC",
    )?;
    let rows = stmt.query_map(params![session_id], |r| {
        Ok(JobRow {
            id: r.get(0)?,
            session_id: r.get(1)?,
            job_type: r.get(2)?,
            state: r.get(3)?,
            attempts: r.get(4)?,
            error_detail: r.get(5)?,
        })
    })?;
    rows.collect()
}

// ── Meeting metadata operations ───────────────────────────────────────────────

// The meeting name is read back through `SessionRow::title`.

pub fn upsert_meeting_title(db: &Database, session_id: &str, title: &str) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    write_meeting_title(&conn, session_id, title)
}

fn write_meeting_title(conn: &rusqlite::Connection, session_id: &str, title: &str) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO meetings (session_id, title) VALUES (?1, ?2)
         ON CONFLICT(session_id) DO UPDATE SET title = excluded.title",
        params![session_id, title],
    )?;
    Ok(())
}

// ── FTS5 search ───────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SearchResultRow {
    pub session_id: String,
    pub snippet: String,
    pub start_time_sec: f64,
}

pub fn search_transcript(
    db: &Database,
    query: &str,
    limit: i64,
) -> SqlResult<Vec<SearchResultRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(
        "SELECT ts.session_id,
                snippet(transcript_fts, 0, '<<', '>>', '...', 12) AS snippet,
                ts.start_time_sec
         FROM transcript_fts
         JOIN transcript_segments ts ON ts.rowid = transcript_fts.rowid
         WHERE transcript_fts MATCH ?1
         ORDER BY rank
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![query, limit], |r| {
        Ok(SearchResultRow {
            session_id:    r.get(0)?,
            snippet:       r.get(1)?,
            start_time_sec: r.get(2)?,
        })
    })?;
    rows.collect()
}

// ── Job retry ─────────────────────────────────────────────────────────────────

pub fn retry_job(db: &Database, job_id: i64) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "UPDATE jobs SET state = 'queued', attempts = 0, error_detail = NULL,
                         updated_at = unixepoch()
         WHERE id = ?1 AND state = 'failed'",
        params![job_id],
    )?;
    Ok(())
}

// ── Notes operations ──────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NoteRow {
    pub id: i64,
    pub session_id: String,
    /// Markdown notes: `###` headings with bullets.
    pub summary_md: Option<String>,
    pub provider: String,
    pub model_id: Option<String>,
    pub template: Option<String>,
    pub edited_at: Option<i64>,
    pub status: String,
    pub error_detail: Option<String>,
    pub created_at: i64,
}

pub fn insert_note(db: &Database, session_id: &str, provider: &str, template: Option<&str>) -> SqlResult<i64> {
    let conn = db.lock().unwrap();
    conn.execute(
        "INSERT INTO notes (session_id, provider, template, status) VALUES (?1, ?2, ?3, 'pending')",
        params![session_id, provider, template],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn update_note_status(
    db: &Database,
    id: i64,
    status: &str,
    summary_md: Option<&str>,
    model_id: Option<&str>,
    error_detail: Option<&str>,
) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "UPDATE notes SET status = ?1,
                          summary_md = COALESCE(?2, summary_md),
                          model_id = COALESCE(?3, model_id),
                          error_detail = ?4
         WHERE id = ?5",
        params![status, summary_md, model_id, error_detail, id],
    )?;
    Ok(())
}

pub fn list_notes(db: &Database, session_id: &str) -> SqlResult<Vec<NoteRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(
        "SELECT id, session_id, summary_md, provider, model_id, status, error_detail, created_at, template, edited_at
         FROM notes WHERE session_id = ?1 ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map(params![session_id], map_note_row)?;
    rows.collect()
}

/// Returns the oldest pending/generating notes row for a session (used by job runner).
pub fn get_pending_note(db: &Database, session_id: &str) -> SqlResult<Option<NoteRow>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare(
        "SELECT id, session_id, summary_md, provider, model_id, status, error_detail, created_at, template, edited_at
         FROM notes WHERE session_id = ?1 AND status IN ('pending', 'generating')
         ORDER BY created_at ASC LIMIT 1",
    )?;
    let mut rows = stmt.query_map(params![session_id], map_note_row)?;
    rows.next().transpose()
}

fn map_note_row(r: &rusqlite::Row<'_>) -> SqlResult<NoteRow> {
    Ok(NoteRow {
        id:           r.get(0)?,
        session_id:   r.get(1)?,
        summary_md:   r.get(2)?,
        provider:     r.get(3)?,
        model_id:     r.get(4)?,
        status:       r.get(5)?,
        error_detail: r.get(6)?,
        created_at:   r.get(7)?,
        template:     r.get(8)?,
        edited_at:    r.get(9)?,
    })
}

/// Replaces the text of finished notes with the user's edit. Returns false
/// when no finished notes with this id exist.
pub fn update_note_text(db: &Database, id: i64, summary_md: &str) -> SqlResult<bool> {
    let conn = db.lock().unwrap();
    let changed = conn.execute(
        "UPDATE notes SET summary_md = ?1, edited_at = unixepoch() WHERE id = ?2 AND status = 'complete'",
        params![summary_md, id],
    )?;
    Ok(changed == 1)
}

// ── User's own notes (schema v4) ──────────────────────────────────────────────

pub fn get_user_notes(db: &Database, session_id: &str) -> SqlResult<String> {
    let conn = db.lock().unwrap();
    let notes: Option<Option<String>> = conn
        .query_row(
            "SELECT user_notes FROM sessions WHERE session_id = ?1",
            params![session_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(notes.flatten().unwrap_or_default())
}

pub fn set_user_notes(db: &Database, session_id: &str, notes: &str) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "UPDATE sessions SET user_notes = ?1 WHERE session_id = ?2",
        params![notes, session_id],
    )?;
    Ok(())
}

// ── Speaker events (schema v3) ────────────────────────────────────────────────

/// One active-speaker change point: from `t_sec` on, `name` was shown as
/// speaking (or nobody, when `name` is `None`).
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct SpeakerEventRow {
    pub t_sec: f64,
    pub name: Option<String>,
}

pub fn insert_speaker_event(
    db: &Database,
    session_id: &str,
    t_sec: f64,
    name: Option<&str>,
    app: Option<&str>,
) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    conn.execute(
        "INSERT INTO speaker_events (session_id, t_sec, name, app) VALUES (?1, ?2, ?3, ?4)",
        params![session_id, t_sec, name, app],
    )?;
    Ok(())
}

/// Change points needed to attribute `[start_sec, end_sec]`: the last event at
/// or before `start_sec` (the state in force when the line began) plus every
/// event inside the range, in time order.
pub fn speaker_events_for_range(
    db: &Database,
    session_id: &str,
    start_sec: f64,
    end_sec: f64,
) -> SqlResult<Vec<SpeakerEventRow>> {
    let conn = db.lock().unwrap();
    let mut out: Vec<SpeakerEventRow> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT t_sec, name FROM speaker_events
             WHERE session_id = ?1 AND t_sec <= ?2
             ORDER BY t_sec DESC, id DESC LIMIT 1",
        )?;
        let mut rows = stmt.query(params![session_id, start_sec])?;
        if let Some(row) = rows.next()? {
            out.push(SpeakerEventRow { t_sec: row.get(0)?, name: row.get(1)? });
        }
    }
    let mut stmt = conn.prepare(
        "SELECT t_sec, name FROM speaker_events
         WHERE session_id = ?1 AND t_sec > ?2 AND t_sec < ?3
         ORDER BY t_sec ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![session_id, start_sec, end_sec], |row| {
        Ok(SpeakerEventRow { t_sec: row.get(0)?, name: row.get(1)? })
    })?;
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

// ── App settings (schema v3) ──────────────────────────────────────────────────

pub fn get_setting(db: &Database, key: &str) -> SqlResult<Option<String>> {
    let conn = db.lock().unwrap();
    let mut stmt = conn.prepare("SELECT value FROM app_settings WHERE key = ?1")?;
    let mut rows = stmt.query(params![key])?;
    match rows.next()? {
        Some(row) => Ok(Some(row.get(0)?)),
        None => Ok(None),
    }
}

/// Stores `value`, or removes the key when `value` is `None`.
pub fn set_setting(db: &Database, key: &str, value: Option<&str>) -> SqlResult<()> {
    let conn = db.lock().unwrap();
    match value {
        Some(v) => conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, v],
        )?,
        None => conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?,
    };
    Ok(())
}

fn chrono_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod v4_tests {
    use super::*;

    #[test]
    fn legacy_json_notes_become_markdown_sections() {
        let json = r#"{"summary":"Agreed launch plan.","decisions":["Ship Friday"],
            "action_items":[{"task":"Draft email","owner":"Ana"},{"task":"Fix bug"}],
            "open_questions":[]}"#;
        assert_eq!(
            legacy_notes_markdown(json).unwrap(),
            "### Summary\n- Agreed launch plan.\n\n### Decisions\n- Ship Friday\n\n### Next steps\n- Ana: Draft email\n- unassigned: Fix bug"
        );
        assert_eq!(legacy_notes_markdown("not json"), None);
        assert_eq!(legacy_notes_markdown(r#"{"summary":" "}"#), None);
    }

    #[test]
    fn v4_user_notes_and_session_participants() {
        let dir = std::env::temp_dir().join(format!("mr-v4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path).unwrap();
            run_migrations(&conn).unwrap();
            conn.execute_batch(
                "INSERT INTO sessions (session_id, status, started_at, has_meeting_audio) VALUES ('s', 'completed', 0, 0);",
            )
            .unwrap();
        }
        let db = Database::open(&path).unwrap();
        {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "INSERT INTO transcript_segments (segment_id, session_id, source, start_time_sec, text, is_final, speaker_name) VALUES
                   ('a', 's', 'system_audio', 0, 'hi', 1, 'Ana'),
                   ('b', 's', 'system_audio', 1, 'yo', 1, 'Ana'),
                   ('c', 's', 'microphone', 2, 'me', 1, 'Sam'),
                   ('d', 's', 'system_audio', 3, 'ok', 1, ' '),
                   ('e', 's', 'system_audio', 4, 'ok', 1, 'Raj');",
            )
            .unwrap();
        }
        let mut names = get_session(&db, "s").unwrap().unwrap().participants;
        names.sort();
        assert_eq!(names, vec!["Ana", "Raj"]);
        assert_eq!(list_sessions(&db).unwrap()[0].participants.len(), 2);
        let ids = |db: &Database| -> Vec<String> {
            get_meeting_transcript(db, "s").unwrap().into_iter().map(|s| s.segment_id).collect()
        };
        {
            let conn = db.lock().unwrap();
            conn.execute("UPDATE transcript_segments SET is_final = 0", []).unwrap();
        }
        assert_eq!(ids(&db).len(), 5, "live lines when nothing is final");
        {
            let conn = db.lock().unwrap();
            conn.execute("UPDATE transcript_segments SET is_final = 1 WHERE segment_id = 'c'", []).unwrap();
        }
        assert_eq!(ids(&db), vec!["c"], "only final lines once any exist");
        let redo = TranscriptSegmentRow {
            segment_id: "final_new".into(),
            session_id: "s".into(),
            source: "microphone".into(),
            start_time_sec: 0.0,
            end_time_sec: Some(1.0),
            text: "fresh".into(),
            is_final: true,
            model_id: None,
            speaker_name: None,
        };
        replace_final_segments(&db, "s", &[redo]).unwrap();
        assert_eq!(ids(&db), vec!["final_new"], "a redo replaces the old final lines");
        assert_eq!(get_transcript_segments(&db, "s").unwrap().len(), 5, "live lines are kept");
        set_user_notes(&db, "s", "- pricing").unwrap();
        assert_eq!(get_user_notes(&db, "s").unwrap(), "- pricing");
        assert_eq!(get_user_notes(&db, "missing").unwrap(), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
