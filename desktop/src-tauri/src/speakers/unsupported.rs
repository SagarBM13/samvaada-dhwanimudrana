//! Speaker names are read through macOS Accessibility only. On other
//! platforms the tracker finds nothing and meeting lines stay unnamed.

use super::AppLabels;

pub const SUPPORTED: bool = false;

pub fn is_trusted() -> bool {
    false
}

pub fn request_trust() -> bool {
    false
}

pub fn open_settings() {}

pub fn read_meeting_labels() -> Vec<AppLabels> {
    Vec::new()
}
