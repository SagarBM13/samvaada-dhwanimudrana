/// Session state machine.
///
/// Valid transitions:
///   INITIALIZING → RECORDING | FAILED
///   RECORDING    → PAUSED | INTERRUPTED | FINALIZING | FAILED
///   PAUSED       → RECORDING | INTERRUPTED | FINALIZING | FAILED
///   INTERRUPTED  → RECOVERING | FAILED
///   RECOVERING   → RECORDING | FINALIZING | FAILED
///   FINALIZING   → COMPLETED | FAILED
///   COMPLETED    → (terminal)
///   FAILED       → (terminal)
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[allow(dead_code)]
pub enum SessionState {
    Initializing,
    Recording,
    Paused,
    Interrupted,
    Recovering,
    Finalizing,
    Completed,
    Failed,
}

#[allow(dead_code)]
impl SessionState {
    pub fn as_db_str(&self) -> &'static str {
        match self {
            SessionState::Initializing => "recording",
            SessionState::Recording => "recording",
            SessionState::Paused => "paused",
            SessionState::Interrupted => "interrupted",
            SessionState::Recovering => "recovering",
            SessionState::Finalizing => "finalizing",
            SessionState::Completed => "completed",
            SessionState::Failed => "failed",
        }
    }

    pub fn can_transition_to(&self, next: &SessionState) -> bool {
        use SessionState::*;
        matches!(
            (self, next),
            (Initializing, Recording)
                | (Initializing, Failed)
                | (Recording, Paused)
                | (Recording, Interrupted)
                | (Recording, Finalizing)
                | (Recording, Failed)
                | (Paused, Recording)
                | (Paused, Interrupted)
                | (Paused, Finalizing)
                | (Paused, Failed)
                | (Interrupted, Recovering)
                | (Interrupted, Failed)
                | (Recovering, Recording)
                | (Recovering, Finalizing)
                | (Recovering, Failed)
                | (Finalizing, Completed)
                | (Finalizing, Failed)
        )
    }
}
