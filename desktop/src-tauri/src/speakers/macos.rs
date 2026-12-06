//! Reads speaker labels from Zoom, Teams and Google Meet windows through the
//! macOS Accessibility API. Read-only, apart from asking Chromium browsers to
//! expose web content (`AXManualAccessibility`), which they do not do by
//! default.
//!
//! Requires the Accessibility permission (System Settings → Privacy &
//! Security → Accessibility). Without it `is_trusted()` is false and the
//! tracker records nothing.

use std::collections::HashSet;
use std::ptr;
use std::sync::Mutex;

use core_foundation::array::{CFArrayGetCount, CFArrayGetTypeID, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation::base::{CFGetTypeID, CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

use super::AppLabels;

pub const SUPPORTED: bool = true;

type AXError = i32;
const AX_SUCCESS: AXError = 0;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> AXError;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, timeout_seconds: f32) -> AXError;
}

// NSRunningApplication lives in AppKit.
#[link(name = "AppKit", kind = "framework")]
extern "C" {}

/// Upper bounds for one window walk, so a large web page cannot stall polling.
const MAX_NODES: usize = 6000;
const MAX_DEPTH: usize = 60;
const MAX_LABELS: usize = 3000;
/// Per-call Accessibility timeout; a hung app returns an error instead of
/// blocking the tracker.
const AX_TIMEOUT_SECONDS: f32 = 0.25;

/// Attributes that carry participant names and speaking state.
const TEXT_ATTRIBUTES: [&str; 4] = ["AXTitle", "AXDescription", "AXValue", "AXHelp"];

#[derive(Clone, Copy)]
enum Kind {
    /// Native meeting app: read every window.
    Native,
    /// Browser: read only windows showing Google Meet.
    Browser { chromium: bool },
}

struct Target {
    app: &'static str,
    bundle_ids: &'static [&'static str],
    kind: Kind,
}

const TARGETS: [Target; 7] = [
    Target { app: "zoom", bundle_ids: &["us.zoom.xos"], kind: Kind::Native },
    Target {
        app: "teams",
        bundle_ids: &["com.microsoft.teams2", "com.microsoft.teams"],
        kind: Kind::Native,
    },
    Target { app: "meet-chrome", bundle_ids: &["com.google.Chrome"], kind: Kind::Browser { chromium: true } },
    Target { app: "meet-edge", bundle_ids: &["com.microsoft.edgemac"], kind: Kind::Browser { chromium: true } },
    Target { app: "meet-brave", bundle_ids: &["com.brave.Browser"], kind: Kind::Browser { chromium: true } },
    Target { app: "meet-arc", bundle_ids: &["company.thebrowser.Browser"], kind: Kind::Browser { chromium: true } },
    Target { app: "meet-safari", bundle_ids: &["com.apple.Safari"], kind: Kind::Browser { chromium: false } },
];

/// Chromium PIDs already asked to expose web content.
static CHROMIUM_ENABLED: Mutex<Option<HashSet<i32>>> = Mutex::new(None);

pub fn is_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// Shows the system prompt that adds this app to the Accessibility list.
/// Returns whether access is already granted.
pub fn request_trust() -> bool {
    let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
    let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) }
}

pub fn open_settings() {
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
}

/// Labels from every running meeting app's meeting windows.
pub fn read_meeting_labels() -> Vec<AppLabels> {
    if !is_trusted() {
        return Vec::new();
    }
    set_global_timeout();
    let mut out = Vec::new();
    for target in &TARGETS {
        for bundle_id in target.bundle_ids {
            for pid in pids_for_bundle(bundle_id) {
                let labels = read_app(pid, target.kind);
                if !labels.is_empty() {
                    out.push(AppLabels { app: target.app, labels });
                }
            }
        }
    }
    out
}

fn set_global_timeout() {
    unsafe {
        let system = AXUIElementCreateSystemWide();
        if !system.is_null() {
            AXUIElementSetMessagingTimeout(system, AX_TIMEOUT_SECONDS);
            CFType::wrap_under_create_rule(system);
        }
    }
}

fn read_app(pid: i32, kind: Kind) -> Vec<String> {
    let app = unsafe {
        let raw = AXUIElementCreateApplication(pid);
        if raw.is_null() {
            return Vec::new();
        }
        CFType::wrap_under_create_rule(raw)
    };
    unsafe { AXUIElementSetMessagingTimeout(app.as_CFTypeRef(), AX_TIMEOUT_SECONDS) };

    let windows = copy_attribute(&app, "AXWindows").map(|w| elements_of(&w)).unwrap_or_default();
    let windows: Vec<CFType> = match kind {
        Kind::Native => windows,
        Kind::Browser { chromium } => {
            let meet: Vec<CFType> = windows.into_iter().filter(is_meet_window).collect();
            if chromium && !meet.is_empty() {
                enable_chromium_web_accessibility(pid, &app);
            }
            meet
        }
    };

    let mut labels = Vec::new();
    let mut seen = HashSet::new();
    let mut nodes = 0usize;
    for window in windows {
        walk(window, &mut labels, &mut seen, &mut nodes);
        if nodes >= MAX_NODES || labels.len() >= MAX_LABELS {
            break;
        }
    }
    labels
}

/// Google Meet tab titles start with "Meet - " / "Meet – ".
fn is_meet_window(window: &CFType) -> bool {
    copy_string(window, "AXTitle").is_some_and(|t| {
        let t = t.trim_start().to_ascii_lowercase();
        t.starts_with("meet -") || t.starts_with("meet \u{2013}") || t.starts_with("meet:")
    })
}

fn enable_chromium_web_accessibility(pid: i32, app: &CFType) {
    let mut guard = CHROMIUM_ENABLED.lock().unwrap();
    let enabled = guard.get_or_insert_with(HashSet::new);
    if enabled.contains(&pid) {
        return;
    }
    let attr = CFString::from_static_string("AXManualAccessibility");
    let err = unsafe {
        AXUIElementSetAttributeValue(
            app.as_CFTypeRef(),
            attr.as_concrete_TypeRef(),
            CFBoolean::true_value().as_CFTypeRef(),
        )
    };
    if err == AX_SUCCESS {
        log::info!("[speakers] enabled web accessibility for browser pid {pid}");
        enabled.insert(pid);
    } else {
        log::warn!("[speakers] AXManualAccessibility failed for pid {pid}: error {err}");
    }
}

/// Depth-first walk collecting distinct text labels, within node and depth bounds.
fn walk(root: CFType, labels: &mut Vec<String>, seen: &mut HashSet<String>, nodes: &mut usize) {
    let mut stack: Vec<(CFType, usize)> = vec![(root, 0)];
    while let Some((el, depth)) = stack.pop() {
        if *nodes >= MAX_NODES || labels.len() >= MAX_LABELS {
            return;
        }
        *nodes += 1;
        for attr in TEXT_ATTRIBUTES {
            if let Some(text) = copy_string(&el, attr) {
                let text = text.trim();
                if !text.is_empty() && seen.insert(text.to_string()) {
                    labels.push(text.to_string());
                }
            }
        }
        if depth < MAX_DEPTH {
            if let Some(children) = copy_attribute(&el, "AXChildren") {
                for child in elements_of(&children).into_iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
    }
}

fn copy_attribute(el: &CFType, name: &str) -> Option<CFType> {
    let attr = CFString::new(name);
    let mut value: CFTypeRef = ptr::null();
    let err = unsafe {
        AXUIElementCopyAttributeValue(el.as_CFTypeRef(), attr.as_concrete_TypeRef(), &mut value)
    };
    if err != AX_SUCCESS || value.is_null() {
        return None;
    }
    Some(unsafe { CFType::wrap_under_create_rule(value) })
}

fn copy_string(el: &CFType, name: &str) -> Option<String> {
    copy_attribute(el, name)?.downcast::<CFString>().map(|s| s.to_string())
}

/// Elements of a CFArray attribute value; empty for any other type.
fn elements_of(value: &CFType) -> Vec<CFType> {
    let raw = value.as_CFTypeRef();
    unsafe {
        if CFGetTypeID(raw) != CFArrayGetTypeID() {
            return Vec::new();
        }
        let array = raw as CFArrayRef;
        let count = CFArrayGetCount(array).max(0);
        (0..count)
            .filter_map(|i| {
                let item = CFArrayGetValueAtIndex(array, i) as CFTypeRef;
                (!item.is_null()).then(|| CFType::wrap_under_get_rule(item))
            })
            .collect()
    }
}

fn pids_for_bundle(bundle_id: &str) -> Vec<i32> {
    autoreleasepool(|_| unsafe {
        let id = NSString::from_str(bundle_id);
        let apps: *mut AnyObject =
            msg_send![class!(NSRunningApplication), runningApplicationsWithBundleIdentifier: &*id];
        if apps.is_null() {
            return Vec::new();
        }
        let count: usize = msg_send![apps, count];
        (0..count)
            .map(|i| {
                let app: *mut AnyObject = msg_send![apps, objectAtIndex: i];
                let pid: i32 = msg_send![app, processIdentifier];
                pid
            })
            .filter(|pid| *pid > 0)
            .collect()
    })
}
