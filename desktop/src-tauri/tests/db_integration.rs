//! Integration tests for the SQLite storage layer.
//!
//! All tests use an in-memory or temp-file database — no audio hardware, no
//! Whisper model, no network. Safe to run in CI on any platform.

use std::path::PathBuf;
use tempfile::tempdir;
use meeting_recorder_lib::storage::{
    Database,
    // Sessions
    insert_session, update_session_status, get_session, find_interrupted_session,
    delete_session, list_sessions, SessionRow,
    // Transcript
    save_transcript_segment, get_transcript_segments, TranscriptSegmentRow,
    // Audio segments
    insert_audio_segment, update_audio_segment_complete, list_audio_segments, AudioSegmentRow,
    // Jobs
    insert_job, claim_next_job, complete_job, fail_job, list_jobs, retry_job,
    requeue_interrupted_jobs,
    // Notes
    insert_note, update_note_status, list_notes, get_pending_note,
    // Meeting metadata
    upsert_meeting_title,
    // FTS5 search
    search_transcript,
    // Speaker names (v3)
    insert_speaker_event, speaker_events_for_range, SpeakerEventRow,
    get_setting, set_setting,
};

fn temp_db() -> (Database, PathBuf) {
    let dir = tempdir().expect("tempdir").keep();
    let path = dir.join("test.db");
    let db = Database::open(&path).expect("open db");
    (db, dir)
}

fn make_session(id: &str) -> SessionRow {
    SessionRow {
        session_id:        id.to_string(),
        status:            "recording".to_string(),
        started_at:        1_700_000_000,
        ended_at:          None,
        has_meeting_audio: true,
        duration_sec:      None,
        chunk_count:       None,
        live_segment_count: None,
        title: None,
        participants: Vec::new(),
    }
}

// ── Schema migration ──────────────────────────────────────────────────────────

#[test]
fn schema_migrates_to_latest() {
    let (db, _dir) = temp_db();
    // If we can open the DB and query the version table, migrations ran.
    let version: i64 = {
        let conn = db.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(MAX(version), -1) FROM schema_version",
            [],
            |r| r.get(0),
        ).expect("schema_version query")
    };
    assert_eq!(version, 5, "schema should be at version 5");
}

#[test]
fn all_v2_tables_exist() {
    let (db, _dir) = temp_db();
    let conn = db.lock().unwrap();
    let tables: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name",
        ).unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect()
    };
    for expected in &["sessions", "audio_chunks", "transcript_segments",
                      "audio_segments", "meetings", "notes", "jobs"] {
        assert!(
            tables.iter().any(|t| t == expected),
            "missing table: {expected}"
        );
    }
}

// ── Session CRUD ──────────────────────────────────────────────────────────────

#[test]
fn session_insert_and_get() {
    let (db, _dir) = temp_db();
    let s = make_session("sess-001");
    insert_session(&db, &s).unwrap();

    let got = get_session(&db, "sess-001").unwrap().expect("session not found");
    assert_eq!(got.session_id, "sess-001");
    assert_eq!(got.status, "recording");
    assert!(got.has_meeting_audio);
}

#[test]
fn session_status_update() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-002")).unwrap();
    update_session_status(&db, "sess-002", "completed").unwrap();

    let got = get_session(&db, "sess-002").unwrap().unwrap();
    assert_eq!(got.status, "completed");
    assert!(got.ended_at.is_some(), "completed sessions should have ended_at");
}

#[test]
fn find_interrupted_session_returns_recording() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-interrupted")).unwrap();

    let found = find_interrupted_session(&db).unwrap();
    assert!(found.is_some(), "should find interrupted session");
    assert_eq!(found.unwrap().session_id, "sess-interrupted");
}

#[test]
fn find_interrupted_session_ignores_completed() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-done")).unwrap();
    update_session_status(&db, "sess-done", "completed").unwrap();

    let found = find_interrupted_session(&db).unwrap();
    assert!(found.is_none(), "completed session should not appear as interrupted");
}

#[test]
fn delete_session_cascades() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-del")).unwrap();
    save_transcript_segment(&db, &TranscriptSegmentRow {
        segment_id:    "seg-1".into(),
        session_id:    "sess-del".into(),
        source:        "microphone".into(),
        start_time_sec: 0.0,
        end_time_sec:  Some(1.0),
        text:          "hello".into(),
        is_final:      true,
        model_id:      None,
        speaker_name:  None,
    }).unwrap();

    delete_session(&db, "sess-del").unwrap();

    let segs = get_transcript_segments(&db, "sess-del").unwrap();
    assert!(segs.is_empty(), "transcript segments should cascade-delete");
}

// ── Transcript segments ───────────────────────────────────────────────────────

#[test]
fn transcript_segments_ordered_by_time() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-t")).unwrap();

    for (i, t) in [3.0_f64, 1.0, 2.0].iter().enumerate() {
        save_transcript_segment(&db, &TranscriptSegmentRow {
            segment_id:    format!("seg-{i}"),
            session_id:    "sess-t".into(),
            source:        "microphone".into(),
            start_time_sec: *t,
            end_time_sec:  Some(t + 1.0),
            text:          format!("word {i}"),
            is_final:      true,
            model_id:      None,
            speaker_name:  None,
        }).unwrap();
    }

    let segs = get_transcript_segments(&db, "sess-t").unwrap();
    let times: Vec<f64> = segs.iter().map(|s| s.start_time_sec).collect();
    assert_eq!(times, vec![1.0, 2.0, 3.0], "segments should be sorted by start_time_sec");
}

// ── 60-minute soak: insert 7200 segments, verify none dropped ────────────────

#[test]
fn soak_60min_no_segments_dropped() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-soak")).unwrap();

    // 2 sources × 1 segment/sec × 3600 sec = 7200 rows
    const SOURCES: &[&str] = &["microphone", "system_audio"];
    const DURATION_SECS: usize = 3600;

    for source in SOURCES {
        for i in 0..DURATION_SECS {
            save_transcript_segment(&db, &TranscriptSegmentRow {
                segment_id:    format!("soak-{source}-{i}"),
                session_id:    "sess-soak".into(),
                source:        source.to_string(),
                start_time_sec: i as f64,
                end_time_sec:  Some(i as f64 + 1.0),
                text:          format!("segment {i}"),
                is_final:      true,
                model_id:      None,
                speaker_name:  None,
            }).unwrap();
        }
    }

    let all = get_transcript_segments(&db, "sess-soak").unwrap();
    assert_eq!(
        all.len(),
        SOURCES.len() * DURATION_SECS,
        "all {} segments must be persisted", SOURCES.len() * DURATION_SECS
    );
}

// ── Audio segments (file manifest) ───────────────────────────────────────────

#[test]
fn audio_segment_lifecycle() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-wav")).unwrap();

    let row = AudioSegmentRow {
        session_id:    "sess-wav".into(),
        source:        "microphone".into(),
        seq_num:       0,
        file_path:     "/tmp/seg-0.wav".into(),
        sha256:        None,
        samples_count: 0,
        duration_sec:  None,
        status:        "writing".into(),
    };
    let id = insert_audio_segment(&db, &row).unwrap();

    update_audio_segment_complete(&db, id, 480_000, 30.0, "abc123").unwrap();

    let segs = list_audio_segments(&db, "sess-wav", "microphone").unwrap();
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].status, "complete");
    assert_eq!(segs[0].sha256.as_deref(), Some("abc123"));
    assert_eq!(segs[0].duration_sec, Some(30.0));
}

// ── Job queue ─────────────────────────────────────────────────────────────────

#[test]
fn job_queue_claim_complete_cycle() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-jobs")).unwrap();

    insert_job(&db, "sess-jobs", "final_transcribe").unwrap();
    insert_job(&db, "sess-jobs", "summarize").unwrap();

    // Claim first job
    let j1 = claim_next_job(&db).unwrap().expect("should claim job 1");
    assert_eq!(j1.job_type, "final_transcribe");
    assert_eq!(j1.state, "queued"); // state at claim time (before update)

    // Claim second
    let j2 = claim_next_job(&db).unwrap().expect("should claim job 2");
    assert_eq!(j2.job_type, "summarize");

    // Queue empty
    let j3 = claim_next_job(&db).unwrap();
    assert!(j3.is_none(), "queue should be empty");

    complete_job(&db, j1.id).unwrap();

    let jobs = list_jobs(&db, "sess-jobs").unwrap();
    let done = jobs.iter().find(|j| j.id == j1.id).unwrap();
    assert_eq!(done.state, "complete");
}

#[test]
fn job_fail_and_retry() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-retry")).unwrap();
    insert_job(&db, "sess-retry", "summarize").unwrap();

    let j = claim_next_job(&db).unwrap().unwrap();
    fail_job(&db, j.id, "timeout").unwrap();

    let jobs = list_jobs(&db, "sess-retry").unwrap();
    assert_eq!(jobs[0].state, "failed");
    assert_eq!(jobs[0].error_detail.as_deref(), Some("timeout"));

    retry_job(&db, j.id).unwrap();

    let jobs = list_jobs(&db, "sess-retry").unwrap();
    assert_eq!(jobs[0].state, "queued");
    assert_eq!(jobs[0].attempts, 0);
    assert!(jobs[0].error_detail.is_none());
}

// ── Notes ─────────────────────────────────────────────────────────────────────

#[test]
fn notes_insert_update_list() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-notes")).unwrap();

    let id = insert_note(&db, "sess-notes", "local", None).unwrap();

    let pending = get_pending_note(&db, "sess-notes").unwrap();
    assert!(pending.is_some());
    assert_eq!(pending.unwrap().status, "pending");

    let summary = "## Summary\n- Test meeting";
    update_note_status(&db, id, "complete", Some(summary), Some("llama3.2"), None).unwrap();

    let notes = list_notes(&db, "sess-notes").unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].status, "complete");
    assert_eq!(notes[0].summary_md.as_deref(), Some(summary));

    // Completed note should not appear as pending
    let pending2 = get_pending_note(&db, "sess-notes").unwrap();
    assert!(pending2.is_none());
}

// ── Meeting metadata ──────────────────────────────────────────────────────────

#[test]
fn meeting_rename_and_get() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-rename")).unwrap();

    upsert_meeting_title(&db, "sess-rename", "Q4 Planning").unwrap();
    let m = get_session(&db, "sess-rename").unwrap().unwrap();
    assert_eq!(m.title.as_deref(), Some("Q4 Planning"));

    // Upsert again should update
    upsert_meeting_title(&db, "sess-rename", "Q4 Planning — Updated").unwrap();
    let m2 = get_session(&db, "sess-rename").unwrap().unwrap();
    assert_eq!(m2.title.as_deref(), Some("Q4 Planning — Updated"));

    // The session list carries the name, so renames show up in History.
    let listed = list_sessions(&db).unwrap();
    assert_eq!(listed[0].title.as_deref(), Some("Q4 Planning — Updated"));
}

#[test]
fn session_created_with_a_name_lists_it() {
    let (db, _dir) = temp_db();
    let mut named = make_session("sess-named");
    named.title = Some("Design review".to_string());
    insert_session(&db, &named).unwrap();
    insert_session(&db, &make_session("sess-unnamed")).unwrap();

    assert_eq!(get_session(&db, "sess-named").unwrap().unwrap().title.as_deref(), Some("Design review"));
    assert_eq!(get_session(&db, "sess-unnamed").unwrap().unwrap().title, None);
}

// ── FTS5 search ───────────────────────────────────────────────────────────────

#[test]
fn fts5_search_finds_matching_segments() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-fts")).unwrap();

    let texts = [
        ("seg-a", "Let us schedule the deployment for Friday"),
        ("seg-b", "We decided to use Rust for the backend"),
        ("seg-c", "The budget is approved for next quarter"),
    ];
    for (id, text) in &texts {
        save_transcript_segment(&db, &TranscriptSegmentRow {
            segment_id:    id.to_string(),
            session_id:    "sess-fts".into(),
            source:        "microphone".into(),
            start_time_sec: 0.0,
            end_time_sec:  Some(1.0),
            text:          text.to_string(),
            is_final:      true,
            model_id:      None,
            speaker_name:  None,
        }).unwrap();
    }

    let results = search_transcript(&db, "deployment", 10).unwrap();
    assert_eq!(results.len(), 1, "should find exactly one match for 'deployment'");
    assert_eq!(results[0].session_id, "sess-fts");
    assert!(results[0].snippet.contains("deployment"),
            "snippet should contain the search term");

    let no_results = search_transcript(&db, "quantum_xyz_nomatch", 10).unwrap();
    assert!(no_results.is_empty(), "should return empty for no-match query");
}

// ── Crash-recovery path ───────────────────────────────────────────────────────

#[test]
fn interrupted_session_survives_simulated_crash() {
    let dir = tempdir().expect("tempdir").keep();
    let path = dir.join("crash.db");

    // "Process A" creates a session and writes segments, then "crashes"
    {
        let db = Database::open(&path).expect("open db");
        insert_session(&db, &make_session("sess-crash")).unwrap();
        for i in 0..10 {
            save_transcript_segment(&db, &TranscriptSegmentRow {
                segment_id:    format!("pre-crash-{i}"),
                session_id:    "sess-crash".into(),
                source:        "microphone".into(),
                start_time_sec: i as f64,
                end_time_sec:  Some(i as f64 + 1.0),
                text:          format!("before crash {i}"),
                is_final:      false,
                model_id:      None,
                speaker_name:  None,
            }).unwrap();
        }
        // db drops here (simulates crash — WAL mode ensures data is durable)
    }

    // "Process B" reopens the same DB file (simulates restart)
    {
        let db = Database::open(&path).expect("reopen db after crash");

        let interrupted = find_interrupted_session(&db).unwrap();
        assert!(interrupted.is_some(), "interrupted session must survive restart");
        assert_eq!(interrupted.unwrap().session_id, "sess-crash");

        let segs = get_transcript_segments(&db, "sess-crash").unwrap();
        assert_eq!(segs.len(), 10, "all pre-crash segments must be intact");
    }
}

// ── Speaker names (schema v3) ─────────────────────────────────────────────────

fn speaker(t_sec: f64, name: Option<&str>) -> SpeakerEventRow {
    SpeakerEventRow { t_sec, name: name.map(str::to_string) }
}

#[test]
fn speaker_events_for_range_includes_state_at_start() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-spk")).unwrap();
    insert_session(&db, &make_session("sess-other")).unwrap();
    insert_speaker_event(&db, "sess-spk", 1.0, Some("Ana"), Some("zoom")).unwrap();
    insert_speaker_event(&db, "sess-spk", 5.0, Some("Raj"), Some("zoom")).unwrap();
    insert_speaker_event(&db, "sess-spk", 8.0, None, None).unwrap();
    insert_speaker_event(&db, "sess-spk", 12.0, Some("Ana"), Some("zoom")).unwrap();
    insert_speaker_event(&db, "sess-other", 6.0, Some("Elsewhere"), None).unwrap();

    // Raj was speaking when 6.0 began; the 8.0 silence falls inside the range.
    assert_eq!(
        speaker_events_for_range(&db, "sess-spk", 6.0, 10.0).unwrap(),
        vec![speaker(5.0, Some("Raj")), speaker(8.0, None)],
    );
    // Before any event: only events inside the range.
    assert_eq!(
        speaker_events_for_range(&db, "sess-spk", 0.0, 2.0).unwrap(),
        vec![speaker(1.0, Some("Ana"))],
    );
    // After the last event: it stays in force.
    assert_eq!(
        speaker_events_for_range(&db, "sess-spk", 20.0, 25.0).unwrap(),
        vec![speaker(12.0, Some("Ana"))],
    );
}

#[test]
fn speaker_name_round_trips_and_events_cascade() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-name")).unwrap();
    insert_speaker_event(&db, "sess-name", 0.0, Some("Ana"), Some("teams")).unwrap();
    save_transcript_segment(&db, &TranscriptSegmentRow {
        segment_id:    "seg-name".into(),
        session_id:    "sess-name".into(),
        source:        "system_audio".into(),
        start_time_sec: 0.0,
        end_time_sec:  Some(2.0),
        text:          "hello".into(),
        is_final:      true,
        model_id:      None,
        speaker_name:  Some("Ana".into()),
    }).unwrap();
    let segs = get_transcript_segments(&db, "sess-name").unwrap();
    assert_eq!(segs[0].speaker_name.as_deref(), Some("Ana"));

    delete_session(&db, "sess-name").unwrap();
    assert!(speaker_events_for_range(&db, "sess-name", 0.0, 10.0).unwrap().is_empty());
}

#[test]
fn app_settings_set_replace_and_clear() {
    let (db, _dir) = temp_db();
    assert_eq!(get_setting(&db, "speaker.self_name").unwrap(), None);
    set_setting(&db, "speaker.self_name", Some("Sagar M")).unwrap();
    set_setting(&db, "speaker.self_name", Some("Sagar")).unwrap();
    assert_eq!(get_setting(&db, "speaker.self_name").unwrap().as_deref(), Some("Sagar"));
    set_setting(&db, "speaker.self_name", None).unwrap();
    assert_eq!(get_setting(&db, "speaker.self_name").unwrap(), None);
}

#[test]
fn interrupted_running_job_is_requeued_with_its_note() {
    let (db, _dir) = temp_db();
    insert_session(&db, &make_session("sess-int")).unwrap();
    let note_id = insert_note(&db, "sess-int", "local", Some("standup")).unwrap();
    insert_job(&db, "sess-int", "summarize").unwrap();
    let job = claim_next_job(&db).unwrap().expect("claimed");
    update_note_status(&db, note_id, "generating", None, None, None).unwrap();

    // App process dies here. Nothing is claimable until recovery runs.
    assert!(claim_next_job(&db).unwrap().is_none());
    assert_eq!(requeue_interrupted_jobs(&db).unwrap(), 1);

    let again = claim_next_job(&db).unwrap().expect("requeued job is claimable");
    assert_eq!(again.id, job.id);
    // claim_next_job reports attempts made before this claim: the first run counted.
    assert_eq!(again.attempts, 1, "attempts are kept so the retry limit still applies");
    let note = get_pending_note(&db, "sess-int").unwrap().expect("note pending again");
    assert_eq!(note.status, "pending");

    // Completed jobs are untouched.
    complete_job(&db, again.id).unwrap();
    assert_eq!(requeue_interrupted_jobs(&db).unwrap(), 0);
}

// ── Recorded audio cleanup ────────────────────────────────────────────────────
#[test]
fn deleting_a_meeting_removes_its_audio_and_orphans_are_swept() {
    use meeting_recorder_lib::storage::{remove_orphan_audio, session_audio_dir, sessions_dir};

    let (db, _dir) = temp_db();
    let kept = "11111111-1111-4111-8111-111111111111";
    let deleted = "22222222-2222-4222-8222-222222222222";
    let orphan = "33333333-3333-4333-8333-333333333333";
    for id in [kept, deleted] {
        insert_session(&db, &make_session(id)).unwrap();
    }
    for id in [kept, deleted, orphan] {
        let dir = session_audio_dir(&db, id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("microphone_000000.wav"), vec![0u8; 1000]).unwrap();
    }
    let unrelated = sessions_dir(&db).join("notes-backup");
    std::fs::create_dir_all(&unrelated).unwrap();

    delete_session(&db, deleted).unwrap();
    assert!(!session_audio_dir(&db, deleted).exists(), "audio goes with the meeting");

    assert_eq!(remove_orphan_audio(&db).unwrap(), 1000);
    assert!(!session_audio_dir(&db, orphan).exists(), "audio of a meeting that no longer exists is removed");
    assert!(session_audio_dir(&db, kept).exists(), "audio of an existing meeting is kept");
    assert!(unrelated.exists(), "folders not named like a meeting are left alone");

    delete_session(&db, deleted).unwrap();
}
