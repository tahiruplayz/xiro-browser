//! Website permissions: kinds and origins.

use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionKind {
    Microphone,
    Camera,
    Location,
    Notifications,
    Sensors,
    Clipboard,
    AutomaticDownloads,
    FileAccess,
    Autoplay,
    LocalFonts,
    Midi,
    WindowManagement,
    Other,
}

impl PermissionKind {
    pub const ALL: [PermissionKind; 13] = [
        PermissionKind::Camera,
        PermissionKind::Microphone,
        PermissionKind::Location,
        PermissionKind::Notifications,
        PermissionKind::Clipboard,
        PermissionKind::AutomaticDownloads,
        PermissionKind::Autoplay,
        PermissionKind::Sensors,
        PermissionKind::Midi,
        PermissionKind::FileAccess,
        PermissionKind::LocalFonts,
        PermissionKind::WindowManagement,
        PermissionKind::Other,
    ];

    /// From `COREWEBVIEW2_PERMISSION_KIND`.
    pub fn from_webview2(value: i32) -> PermissionKind {
        match value {
            1 => PermissionKind::Microphone,
            2 => PermissionKind::Camera,
            3 => PermissionKind::Location,
            4 => PermissionKind::Notifications,
            5 => PermissionKind::Sensors,
            6 => PermissionKind::Clipboard,
            7 => PermissionKind::AutomaticDownloads,
            8 => PermissionKind::FileAccess,
            9 => PermissionKind::Autoplay,
            10 => PermissionKind::LocalFonts,
            11 => PermissionKind::Midi,
            12 => PermissionKind::WindowManagement,
            _ => PermissionKind::Other,
        }
    }

    /// Stable key used in the database.
    pub fn key(self) -> &'static str {
        match self {
            PermissionKind::Microphone => "microphone",
            PermissionKind::Camera => "camera",
            PermissionKind::Location => "location",
            PermissionKind::Notifications => "notifications",
            PermissionKind::Sensors => "sensors",
            PermissionKind::Clipboard => "clipboard",
            PermissionKind::AutomaticDownloads => "automaticDownloads",
            PermissionKind::FileAccess => "fileAccess",
            PermissionKind::Autoplay => "autoplay",
            PermissionKind::LocalFonts => "localFonts",
            PermissionKind::Midi => "midi",
            PermissionKind::WindowManagement => "windowManagement",
            PermissionKind::Other => "other",
        }
    }

    pub fn from_key(key: &str) -> Option<PermissionKind> {
        PermissionKind::ALL.into_iter().find(|k| k.key() == key)
    }

    /// Phrase used in "`site` wants to …".
    pub fn request_phrase(self) -> &'static str {
        match self {
            PermissionKind::Microphone => "use your microphone",
            PermissionKind::Camera => "use your camera",
            PermissionKind::Location => "know your location",
            PermissionKind::Notifications => "send you notifications",
            PermissionKind::Sensors => "use motion sensors",
            PermissionKind::Clipboard => "read your clipboard",
            PermissionKind::AutomaticDownloads => "download multiple files",
            PermissionKind::FileAccess => "read and change files you choose",
            PermissionKind::Autoplay => "play media automatically",
            PermissionKind::LocalFonts => "use fonts installed on your PC",
            PermissionKind::Midi => "control your MIDI devices",
            PermissionKind::WindowManagement => "manage windows on your displays",
            PermissionKind::Other => "use a device feature",
        }
    }
}

/// `scheme://host[:port]` of a web URL; `None` for anything else.
pub fn origin_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

/// The host of a web URL, used for per-site zoom and favicons.
pub fn host_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for kind in PermissionKind::ALL {
            assert_eq!(PermissionKind::from_key(kind.key()), Some(kind));
            assert_eq!(serde_json::to_value(kind).unwrap(), serde_json::json!(kind.key()));
        }
        assert_eq!(PermissionKind::from_webview2(2), PermissionKind::Camera);
        assert_eq!(PermissionKind::from_webview2(99), PermissionKind::Other);
    }

    #[test]
    fn origins_and_hosts() {
        assert_eq!(origin_of("https://a.example/x?y#z").as_deref(), Some("https://a.example"));
        assert_eq!(origin_of("http://a.example:8080/").as_deref(), Some("http://a.example:8080"));
        assert_eq!(origin_of("about:blank"), None);
        assert_eq!(host_of("http://127.0.0.1:9/a").as_deref(), Some("127.0.0.1:9"));
        assert_eq!(host_of("https://EXAMPLE.com/").as_deref(), Some("example.com"));
        assert_eq!(host_of("data:text/plain,x"), None);
    }
}
