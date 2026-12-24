//! Rules for the local XIRO Search service: where it listens and when the
//! browser is allowed to manage it.
//!
//! The process handling itself lives in the Windows engine; these two functions
//! are the part worth testing everywhere, because getting them wrong would mean
//! starting a service next to a remote search address or on the wrong port.

/// The port of an `http://host:port` address, if it has one.
pub fn port_of(url: &str) -> Option<u16> {
    let rest = url.trim().split("://").nth(1)?;
    let host = rest.split(['/', '?', '#']).next()?;
    // Strip user info, then take the last colon-separated part.
    let host = host.rsplit('@').next()?;
    let (_, port) = host.rsplit_once(':')?;
    let port: u16 = port.parse().ok()?;
    if port == 0 {
        None
    } else {
        Some(port)
    }
}

/// True only for loopback addresses. A search address the user pointed at
/// another machine is never started, watched or killed by the browser.
pub fn is_local(url: &str) -> bool {
    let lowered = url.trim().to_ascii_lowercase();
    let Some(rest) = lowered.split("://").nth(1) else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    let host = host.rsplit_once(':').map_or(host, |(name, _)| name);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1")
}

/// The database file the service should use inside the browser's data folder.
pub fn db_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("xiro-search-index.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_are_read_from_addresses() {
        assert_eq!(port_of("http://127.0.0.1:8720"), Some(8720));
        assert_eq!(port_of("http://127.0.0.1:8720/"), Some(8720));
        assert_eq!(port_of("http://localhost:9000/api/search"), Some(9000));
        assert_eq!(port_of("http://localhost:9000?q=1"), Some(9000));
        assert_eq!(port_of("nonsense"), None);
        assert_eq!(port_of("http://127.0.0.1"), None);
        assert_eq!(port_of("http://127.0.0.1:0"), None);
        assert_eq!(port_of("http://127.0.0.1:notaport"), None);
    }

    #[test]
    fn only_loopback_addresses_are_managed() {
        assert!(is_local("http://127.0.0.1:8720"));
        assert!(is_local("http://localhost:8720"));
        assert!(is_local("http://[::1]:8720"));
        assert!(!is_local("https://example.com/search"));
        assert!(!is_local("http://192.168.1.5:8720"));
        assert!(!is_local("http://127.0.0.1.evil.com:8720"));
        assert!(!is_local("127.0.0.1:8720"));
    }

    #[test]
    fn credentials_in_the_address_do_not_confuse_the_host() {
        assert!(is_local("http://user:pass@127.0.0.1:8720"));
        assert_eq!(port_of("http://user:pass@127.0.0.1:8720"), Some(8720));
    }

    #[test]
    fn the_database_sits_in_the_data_folder() {
        let path = db_path(std::path::Path::new("/data"));
        assert!(path.ends_with("xiro-search-index.db"));
    }
}
