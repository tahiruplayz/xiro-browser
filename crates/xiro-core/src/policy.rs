//! Which top-level navigations web content is allowed to make.
//!
//! Applied from WebView2's `NavigationStarting` event, so it also covers links,
//! redirects and `location = ...`, not only what the user types.

use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Block { reason: &'static str },
}

/// Hosts that belong to the application itself. Web content must never load
/// them (they are only meaningful inside XIRO's trusted WebViews).
const APP_HOSTS: &[&str] = &["tauri.localhost", "ipc.localhost", "xiro.localhost"];

pub fn content_navigation(uri: &str) -> Decision {
    let Ok(url) = Url::parse(uri) else {
        return Decision::Block { reason: "unparseable URL" };
    };
    match url.scheme() {
        "http" | "https" => {
            if url.host_str().is_some_and(|h| APP_HOSTS.contains(&h)) {
                Decision::Block { reason: "application origin" }
            } else {
                Decision::Allow
            }
        }
        // about:blank / about:srcdoc; blob: is how pages show generated documents.
        // Chromium itself blocks page-initiated top-level data: navigations.
        "about" | "blob" | "data" => Decision::Allow,
        // "View page source"; Chromium does not let pages open it.
        "view-source" => content_navigation(url.path()),
        // WebView2 asks the user before launching the handler application.
        "mailto" | "tel" | "sms" | "magnet" => Decision::Allow,
        "file" => Decision::Block { reason: "local files" },
        "edge" | "chrome" | "devtools" => Decision::Block { reason: "browser internal page" },
        _ => Decision::Block { reason: "external protocol" },
    }
}

/// HTTPS-only mode: the address to try instead of an `http://` page on a public
/// host. `None` means the navigation can go ahead as is.
pub fn https_upgrade(uri: &str) -> Option<String> {
    let mut url = Url::parse(uri).ok()?;
    if url.scheme() != "http" || crate::address::is_local_host(url.host_str()?) {
        return None;
    }
    url.set_scheme("https").ok()?;
    // Url drops the port when it matches the new default.
    Some(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_web_content() {
        for ok in [
            "https://example.com/",
            "http://127.0.0.1:9/x",
            "about:blank",
            "about:srcdoc",
            "blob:https://a.com/123",
            "mailto:a@b.example",
            "view-source:https://example.com/",
        ] {
            assert_eq!(content_navigation(ok), Decision::Allow, "{ok}");
        }
    }

    #[test]
    fn blocks_local_internal_and_external() {
        for bad in [
            "file:///C:/secret.txt",
            "edge://settings",
            "chrome://gpu",
            "ms-msdt:/id",
            "search-ms:query=x",
            "http://tauri.localhost/index.html",
            "https://ipc.localhost/plugin",
            "https://xiro.localhost/index.html",
            "xiro://settings",
            "view-source:file:///C:/x",
            "not a url",
        ] {
            assert!(matches!(content_navigation(bad), Decision::Block { .. }), "{bad}");
        }
    }

    #[test]
    fn upgrades_public_http() {
        assert_eq!(https_upgrade("http://example.com/a?b"), Some("https://example.com/a?b".into()));
        assert_eq!(https_upgrade("http://example.com:80/"), Some("https://example.com/".into()));
        assert_eq!(https_upgrade("https://example.com/"), None);
        assert_eq!(https_upgrade("http://localhost:3000/"), None);
        assert_eq!(https_upgrade("http://192.168.0.1/"), None);
        assert_eq!(https_upgrade("http://[::1]/"), None);
    }
}
