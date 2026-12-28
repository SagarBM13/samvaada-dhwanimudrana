mod commands;
mod session;
pub mod storage;
mod audio;
mod recovery;
mod stt;
mod recorder;
mod jobs;
mod llm;
mod speakers;
mod download;
mod models;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info"),
    ).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to resolve app data dir");
            std::fs::create_dir_all(&app_data_dir)?;

            // Initialize SQLite database
            let db_path = app_data_dir.join("meeting-recorder.db");
            let db = storage::Database::open(&db_path)
                .expect("Failed to open database");

            let finished = recorder::finish_abandoned_segments(&db);
            if finished > 0 {
                log::info!("[recorder] finished {finished} audio segment(s) left open by an earlier run");
            }

            match storage::remove_orphan_audio(&db) {
                Ok(0) => {}
                Ok(freed) => log::info!("[storage] freed {} MB of audio from deleted meetings", freed / 1_000_000),
                Err(e) => log::warn!("[storage] leftover audio check failed: {e}"),
            }

            // Run startup recovery: detect interrupted sessions
            let recovered = recovery::check_interrupted_sessions(&db)
                .unwrap_or_default();
            if !recovered.is_empty() {
                log::info!(
                    "Recovery: found {} interrupted session(s)",
                    recovered.len()
                );
            }

            // Jobs interrupted by the previous run continue instead of
            // staying "running" (and their notes "generating") forever.
            match storage::requeue_interrupted_jobs(&db) {
                Ok(0) => {}
                Ok(n) => log::info!("Recovery: requeued {n} interrupted job(s)"),
                Err(e) => log::error!("Recovery: requeue_interrupted_jobs failed: {e}"),
            }

            let stt_arc = std::sync::Arc::new(stt::SttProcessor::new());
            let models_dir = models::models_dir(app.handle())?;
            let freed = models::remove_unused(&models_dir);
            if freed > 0 {
                log::info!("[models] freed {} MB of unused models", freed / 1_000_000);
            }
            let local_model = storage::get_setting(&db, commands::local_ai::LOCAL_MODEL_KEY).ok().flatten();
            let local_ai = std::sync::Arc::new(llm::local::LocalAi::new(models_dir, local_model.as_deref()));
            jobs::JobRunner::start(
                db.clone(),
                std::sync::Arc::clone(&stt_arc),
                std::sync::Arc::clone(&local_ai),
            );
            app.manage(local_ai);
            app.manage(db);
            app.manage(audio::AudioCaptureManager::new());
            app.manage(stt_arc);
            app.manage(std::sync::Arc::new(recorder::RecorderManager::new()));
            app.manage(std::sync::Arc::new(speakers::SpeakerTracker::new()));
            let level_meter = std::sync::Arc::new(audio::level::LevelMeter::new());
            level_meter.spawn_emitter(app.handle().clone());
            app.manage(level_meter);
            commands::nub::spawn_hover_watcher(app.handle().clone());
            if let Err(e) = commands::tray::create(app.handle()) {
                log::warn!("[tray] menu bar icon unavailable: {e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::session::cmd_create_session,
            commands::session::cmd_update_session_status,
            commands::session::cmd_update_session_stats,
            commands::session::cmd_get_session,
            commands::session::cmd_list_sessions,
            commands::session::cmd_delete_session,
            commands::session::cmd_find_interrupted_session,
            commands::audio_chunks::cmd_append_audio_chunk,
            commands::audio_chunks::cmd_load_audio_chunks,
            commands::audio_chunks::cmd_get_max_seq_num,
            commands::audio_chunks::cmd_delete_processed_chunks,
            commands::audio_chunks::cmd_estimate_session_duration,
            commands::transcript::cmd_save_transcript_segment,
            commands::transcript::cmd_save_transcript_segments,
            commands::transcript::cmd_get_transcript_segments,
            commands::transcript::cmd_get_meeting_transcript,
            commands::stt::cmd_get_transcription_languages,
            commands::stt::cmd_set_transcription_languages,
            commands::meeting::cmd_retranscribe,
            commands::nub::cmd_set_nub_expanded,
            commands::capture::cmd_get_microphone,
            commands::tray::cmd_set_tray_status,
            commands::capture::cmd_set_microphone,
            commands::meeting::cmd_clean_storage,
            commands::meeting::cmd_delete_downloaded_models,
            commands::transcript::cmd_clear_transcript_segments,
            commands::audio_chunks::cmd_list_audio_segments,
            commands::capture::cmd_start_capture,
            commands::capture::cmd_stop_capture,
            commands::capture::cmd_list_audio_devices,
            commands::capture::cmd_get_capture_status,
            commands::nub::cmd_set_nub_visible,
            commands::nub::cmd_focus_main_window,
            commands::dialogs::cmd_confirm,
            commands::dialogs::cmd_save_text_file,
            commands::export::cmd_export_transcript,
            commands::export::cmd_export_audio,
            commands::permissions::cmd_check_system_audio_permission,
            commands::permissions::cmd_request_system_audio_permission,
            commands::permissions::cmd_open_permission_settings,
            commands::permissions::cmd_check_mic_permission,
            commands::permissions::cmd_request_mic_permission,
            commands::permissions::cmd_open_mic_settings,
            commands::stt::cmd_stt_setup,
            commands::stt::cmd_stt_model_status,
            commands::stt::cmd_poll_stt_segments,
            commands::jobs::cmd_list_jobs,
            commands::notes::cmd_generate_notes,
            commands::notes::cmd_list_notes,
            commands::notes::cmd_set_api_key,
            commands::notes::cmd_has_api_key,
            commands::notes::cmd_set_provider_settings,
            commands::notes::cmd_list_note_templates,
            commands::notes::cmd_update_note,
            commands::local_ai::cmd_set_local_ai_model,
            commands::audio_files::cmd_get_playback_audio,
            commands::audio_files::cmd_import_audio,
            commands::notes::cmd_get_user_notes,
            commands::notes::cmd_set_user_notes,
            commands::meeting::cmd_rename_session,
            commands::meeting::cmd_search_transcript,
            commands::meeting::cmd_retry_job,
            commands::meeting::cmd_list_jobs_for_session,
            commands::meeting::cmd_get_storage_stats,
            commands::export::cmd_export_markdown,
            commands::speakers::cmd_get_speaker_settings,
            commands::speakers::cmd_set_self_name,
            commands::speakers::cmd_request_accessibility_permission,
            commands::speakers::cmd_open_accessibility_settings,
            commands::speakers::cmd_save_speaker_snapshot,
            commands::local_ai::cmd_get_ai_notes_setup,
            commands::local_ai::cmd_set_ai_notes_provider,
            commands::local_ai::cmd_download_local_ai,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
