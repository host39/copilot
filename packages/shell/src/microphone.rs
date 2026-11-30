//! The microphone for push to talk (`apps/web/src/audio/recorder.ts` calls
//! `getUserMedia({ audio })`). The web view may use the microphone and nothing else. On Linux the
//! desktop app also turns on WebKitGTK's media streams (`apps/deb/src/microphone.rs`).

use tauri::webview::{PermissionKind, PermissionResponse};

/// Answers the web view's permission requests: the microphone is allowed, everything else is
/// denied.
///
/// - Linux: WebKitGTK grants the microphone at once (the page asks only after a tap on the
///   microphone button). Unanswered, WebKitGTK would deny it.
/// - Android: an allowed microphone request still goes through Android's runtime prompt for
///   `RECORD_AUDIO` and `MODIFY_AUDIO_SETTINGS`, which the manifest declares. Camera, protected
///   media, and MIDI requests are denied without a prompt.
pub fn answer(kind: PermissionKind) -> PermissionResponse {
    match kind {
        PermissionKind::Microphone => PermissionResponse::Allow,
        _ => PermissionResponse::Deny,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_the_microphone() {
        assert_eq!(
            answer(PermissionKind::Microphone),
            PermissionResponse::Allow
        );
    }

    #[test]
    fn denies_everything_else() {
        for kind in [
            PermissionKind::Camera,
            PermissionKind::DisplayCapture,
            PermissionKind::Geolocation,
            PermissionKind::Notifications,
            PermissionKind::ClipboardRead,
            PermissionKind::Midi,
            PermissionKind::Sensors,
            PermissionKind::MediaKeySystemAccess,
            PermissionKind::LocalFonts,
            PermissionKind::WindowManagement,
            PermissionKind::PointerLock,
            PermissionKind::AutomaticDownloads,
            PermissionKind::FileSystemAccess,
            PermissionKind::Autoplay,
            PermissionKind::Other,
        ] {
            assert_eq!(answer(kind), PermissionResponse::Deny, "{kind}");
        }
    }
}
