/// Startup recovery: detect sessions that were interrupted mid-flight.
///
/// On application start, the database is inspected for sessions that were
/// left in non-terminal states (recording, paused, interrupted, recovering,
/// finalizing). These sessions had their status persisted but were not cleanly
/// completed when the process exited. The recovery module marks them as
/// `interrupted` so the frontend can present the resume banner.
use crate::storage::{Database, find_interrupted_session, update_session_status};

#[derive(Debug)]
#[allow(dead_code)]
pub struct RecoveredSession {
    pub session_id: String,
    pub previous_status: String,
}

pub fn check_interrupted_sessions(db: &Database) -> Result<Vec<RecoveredSession>, String> {
    let mut recovered = Vec::new();

    if let Some(session) = find_interrupted_session(db).map_err(|e| e.to_string())? {
        // Transition in-progress states to `interrupted` so recovery is clear
        match session.status.as_str() {
            "recording" | "paused" | "recovering" | "finalizing" => {
                update_session_status(db, &session.session_id, "interrupted")
                    .map_err(|e| e.to_string())?;
                log::info!(
                    "[recovery] Session {} was {} → marked interrupted",
                    session.session_id,
                    session.status
                );
                recovered.push(RecoveredSession {
                    session_id: session.session_id,
                    previous_status: session.status,
                });
            }
            "interrupted" => {
                // Already marked — still surface it to the frontend
                recovered.push(RecoveredSession {
                    session_id: session.session_id,
                    previous_status: session.status,
                });
            }
            _ => {}
        }
    }

    Ok(recovered)
}
