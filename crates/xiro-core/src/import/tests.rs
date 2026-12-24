//! Tests for the importer, run against synthetic profiles built on disk.
//!
//! The Chromium files are created exactly as the real ones are shaped: a
//! `Bookmarks` JSON, SQLite databases with the same column names, and cookies
//! sealed with the real `v10` scheme (AES-256-GCM, SHA-256 of the host as
//! associated data) under a key we hold in the test.

use super::*;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xiro-import-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// Seals `value` the way Chrome does: `v10` + nonce + AES-256-GCM.
fn seal(value: &str, key: &[u8], host: Option<&str>) -> Vec<u8> {
    use aes_gcm::{aead::Aead, aead::Payload, Aes256Gcm, KeyInit, Nonce};
    use sha2::{Digest, Sha256};
    let cipher = Aes256Gcm::new_from_slice(key).unwrap();
    let nonce_bytes = [7u8; 12];
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plain = value.as_bytes();
    let ciphertext = match host {
        Some(host) => {
            let digest = Sha256::digest(host.as_bytes());
            cipher
                .encrypt(nonce, Payload { msg: plain, aad: &digest })
                .unwrap()
        }
        None => cipher.encrypt(nonce, plain).unwrap(),
    };
    let mut out = b"v10".to_vec();
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    out
}

fn make_history(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, \
         last_visit_time INTEGER);",
    )
    .unwrap();
    // 2024-01-01T00:00:00Z in Chromium microseconds.
    let stamp = (1_704_067_200_000_000i64) + 11_644_473_600_000_000;
    conn.execute(
        "INSERT INTO urls (url, title, visit_count, last_visit_time) VALUES (?1, ?2, 3, ?3)",
        rusqlite::params!["https://example.com/a", "Example A", stamp],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO urls (url, title, visit_count, last_visit_time) VALUES (?1, ?2, 1, ?3)",
        rusqlite::params!["https://example.com/b", "Example B", stamp - 1_000_000],
    )
    .unwrap();
}

fn make_logins(path: &Path, key: &[u8]) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE logins (origin_url TEXT, username_value TEXT, password_value BLOB, \
         blacklisted_by_user INTEGER DEFAULT 0);",
    )
    .unwrap();
    let sealed = seal("hunter2", key, None);
    conn.execute(
        "INSERT INTO logins (origin_url, username_value, password_value) VALUES (?1, ?2, ?3)",
        rusqlite::params!["https://example.com", "ada", sealed],
    )
    .unwrap();
    // An app-bound one, which must never be guessed at.
    let mut app_bound = b"v20".to_vec();
    app_bound.extend_from_slice(&[0u8; 40]);
    conn.execute(
        "INSERT INTO logins (origin_url, username_value, password_value) VALUES (?1, ?2, ?3)",
        rusqlite::params!["https://bank.example", "ada", app_bound],
    )
    .unwrap();
}

fn make_cookies(path: &Path, key: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE cookies (host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB, path TEXT, \
         expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER, samesite INTEGER);",
    )
    .unwrap();
    let sealed = seal("session-token-123", key, Some(".example.com"));
    conn.execute(
        "INSERT INTO cookies VALUES (?1, ?2, '', ?3, '/', 0, 1, 1, 1)",
        rusqlite::params![".example.com", "SID", sealed],
    )
    .unwrap();
    let plain = "plain-value";
    conn.execute(
        "INSERT INTO cookies VALUES (?1, ?2, ?3, x'', '/', 0, 0, 0, -1)",
        rusqlite::params![".example.org", "PREF", plain],
    )
    .unwrap();
    let mut app_bound = b"v20".to_vec();
    app_bound.extend_from_slice(&[0u8; 40]);
    conn.execute(
        "INSERT INTO cookies VALUES (?1, ?2, '', ?3, '/', 0, 0, 0, 0)",
        rusqlite::params![".bank.example", "AUTH", app_bound],
    )
    .unwrap();
}

fn make_web_data(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE autofill (name TEXT, value TEXT, count INTEGER);\
         CREATE TABLE addresses (guid TEXT, company_name TEXT);",
    )
    .unwrap();
    conn.execute("INSERT INTO autofill VALUES ('email', 'ada@example.com', 4)", []).unwrap();
    conn.execute("INSERT INTO autofill VALUES ('name', 'Ada Lovelace', 2)", []).unwrap();
    conn.execute("INSERT INTO addresses VALUES ('1', 'Analytical Engines')", []).unwrap();
}

const BOOKMARKS_JSON: &str = r#"{
  "roots": {
    "bookmark_bar": {
      "type": "folder", "name": "Bookmarks bar",
      "children": [
        {"type": "url", "name": "Example", "url": "https://example.com/", "date_added": "13350000000000000"},
        {"type": "folder", "name": "Tools", "children": [
          {"type": "url", "name": "Docs", "url": "https://docs.example.com/", "date_added": "13350000000000000"}
        ]}
      ]
    },
    "other": {"type": "folder", "name": "Other bookmarks", "children": []}
  }
}"#;

struct ChromiumFixture {
    root: PathBuf,
    profile: PathBuf,
    key: Vec<u8>,
}

fn chromium_fixture(tag: &str) -> ChromiumFixture {
    let root = temp_dir(tag);
    let profile = root.join("Default");
    fs::create_dir_all(&profile).unwrap();
    let key = vec![42u8; 32];
    fs::write(profile.join("Bookmarks"), BOOKMARKS_JSON).unwrap();
    make_history(&profile.join("History"));
    make_logins(&profile.join("Login Data"), &key);
    make_cookies(&profile.join("Network").join("Cookies"), &key);
    make_web_data(&profile.join("Web Data"));
    fs::write(
        profile.join("Preferences"),
        r#"{"default_search_provider_data":{"template_url_data":{"short_name":"Brave"}},"profile":{"name":"Ada"}}"#,
    )
    .unwrap();
    // Local State: the key, DPAPI-sealed. The test wraps it with a stand-in.
    use base64::Engine as _;
    let mut blob = b"DPAPI".to_vec();
    blob.extend_from_slice(&key);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&blob);
    fs::write(
        root.join("Local State"),
        format!(r#"{{"os_crypt":{{"encrypted_key":"{encoded}"}},"profile":{{"info_cache":{{"Default":{{"name":"Ada"}}}}}}}}"#),
    )
    .unwrap();
    ChromiumFixture { root, profile, key }
}

/// Stand-in for `CryptUnprotectData`: the test "unseals" the key by stripping the
/// DPAPI wrapper, which is all the rest of the code needs to see.
struct FakeDpapi;

impl Dpapi for FakeDpapi {
    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, String> {
        if blob.len() == 32 {
            Ok(blob.to_vec())
        } else {
            Err("unexpected blob".into())
        }
    }
}

#[test]
fn detects_chromium_installs_and_their_profiles() {
    let fixture = chromium_fixture("detect");
    let local = temp_dir("detect-root");
    // Lay the fixture out the way Windows does.
    let install = local.join("Google").join("Chrome").join("User Data");
    fs::create_dir_all(install.join("Default")).unwrap();
    fs::copy(fixture.profile.join("Bookmarks"), install.join("Default").join("Bookmarks")).unwrap();
    fs::copy(fixture.root.join("Local State"), install.join("Local State")).unwrap();

    let roots = Roots { local_app_data: Some(local.clone()), roaming_app_data: None };
    let found = detect(&roots);
    assert_eq!(found.len(), 1, "one Chromium install");
    assert_eq!(found[0].id, "chrome");
    assert_eq!(found[0].name, "Google Chrome");
    assert_eq!(found[0].profiles.len(), 1);
    assert_eq!(found[0].profiles[0].id, "Default");
    assert_eq!(found[0].profiles[0].name, "Ada", "the name comes from Local State");
    assert!(found[0].profiles[0].is_default);

    let _ = fs::remove_dir_all(&local);
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn an_empty_machine_detects_nothing() {
    let empty = temp_dir("empty");
    let roots = Roots { local_app_data: Some(empty.clone()), roaming_app_data: Some(empty.clone()) };
    assert!(detect(&roots).is_empty());
    let _ = fs::remove_dir_all(&empty);
}

#[test]
fn bookmarks_keep_their_folders() {
    let tree = parse_chromium_bookmarks(BOOKMARKS_JSON).unwrap();
    assert_eq!(tree.len(), 1, "the empty 'other' folder is dropped");
    let bar = &tree[0];
    assert_eq!(bar.title, "Bookmarks bar");
    let children = bar.children.as_ref().unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].url.as_deref(), Some("https://example.com/"));
    assert_eq!(children[1].title, "Tools");
    assert_eq!(count_tree(&tree), (2, 2));
    // The date is converted from Chromium microseconds to Unix milliseconds.
    assert!(children[0].added.unwrap() > 1_600_000_000_000);
}

#[test]
fn a_broken_bookmarks_file_is_refused() {
    assert!(parse_chromium_bookmarks("not json").is_err());
    assert!(parse_chromium_bookmarks(r#"{"roots":{}}"#).unwrap().is_empty());
}

#[test]
fn chromium_time_conversion_matches_a_known_date() {
    // 2024-01-01T00:00:00Z.
    let chromium = 1_704_067_200_000_000i64 + 11_644_473_600_000_000;
    assert_eq!(chromium_time_to_ms(chromium), 1_704_067_200_000);
    assert_eq!(chromium_time_to_ms(0), 0);
}

#[test]
fn the_preview_counts_what_is_really_there() {
    let fixture = chromium_fixture("preview");
    let preview = preview(Family::Chromium, &fixture.profile);
    assert_eq!(preview.bookmarks, 2);
    assert_eq!(preview.bookmark_folders, 2);
    assert_eq!(preview.history, 2);
    assert_eq!(preview.passwords, 2);
    assert_eq!(preview.autofill, 2);
    assert_eq!(preview.addresses, 1);
    assert_eq!(preview.cookies_importable, 2, "one sealed and one plain");
    assert_eq!(preview.cookies_app_bound, 1);
    assert_eq!(preview.search_engine.as_deref(), Some("Brave"));
    assert!(preview.notes.iter().any(|note| note.contains("app-bound")));
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn history_is_newest_first_and_copied_out() {
    let fixture = chromium_fixture("history");
    let visits = read_history(Family::Chromium, &fixture.profile, 10);
    assert_eq!(visits.len(), 2);
    assert_eq!(visits[0].url, "https://example.com/a");
    assert_eq!(visits[0].title, "Example A");
    assert_eq!(visits[0].time, 1_704_067_200_000);
    assert!(visits[1].time < visits[0].time);
    assert_eq!(read_history(Family::Chromium, &fixture.profile, 1).len(), 1);
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn the_dpapi_key_is_unwrapped_only_with_dpapi() {
    let fixture = chromium_fixture("key");
    let key = master_key(&fixture.root.join("Local State"), &FakeDpapi).unwrap();
    assert_eq!(key, fixture.key);
    assert!(master_key(&fixture.root.join("Local State"), &NoDpapi).is_err());
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn passwords_open_with_the_key_and_app_bound_ones_are_reported() {
    let fixture = chromium_fixture("logins");
    let logins = read_logins(Family::Chromium, &fixture.profile, Some(&fixture.key));
    assert_eq!(logins.logins.len(), 2);
    let opened = logins.logins.iter().find(|login| login.origin == "https://example.com").unwrap();
    assert_eq!(opened.password.as_deref(), Some("hunter2"));
    assert_eq!(opened.sealed, Sealed::Dpapi);
    let bound = logins.logins.iter().find(|login| login.origin == "https://bank.example").unwrap();
    assert_eq!(bound.password, None);
    assert_eq!(bound.sealed, Sealed::AppBound);
    assert_eq!(logins.app_bound, 1);

    // Without the key nothing is invented.
    let locked = read_logins(Family::Chromium, &fixture.profile, None);
    assert!(locked.logins.iter().all(|login| login.password.is_none()));
    assert_eq!(locked.unreadable, 1);
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn cookies_are_decrypted_and_app_bound_ones_counted() {
    let fixture = chromium_fixture("cookies");
    let cookies = read_cookies(Family::Chromium, &fixture.profile, Some(&fixture.key));
    assert_eq!(cookies.app_bound, 1);
    assert_eq!(cookies.unreadable, 0);
    assert_eq!(cookies.cookies.len(), 2);
    let sid = cookies.cookies.iter().find(|cookie| cookie.name == "SID").unwrap();
    assert_eq!(sid.value, "session-token-123");
    assert_eq!(sid.host, ".example.com");
    assert!(sid.secure && sid.http_only);
    assert_eq!(sid.same_site, Some(1), "lax survives the trip");
    let plain = cookies.cookies.iter().find(|cookie| cookie.name == "PREF").unwrap();
    assert_eq!(plain.value, "plain-value");

    // Without a key the sealed cookie is skipped, never stored as gibberish.
    let locked = read_cookies(Family::Chromium, &fixture.profile, None);
    assert_eq!(locked.unreadable, 1);
    assert!(locked.cookies.iter().all(|cookie| cookie.name != "SID"));
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_wrong_key_does_not_produce_rubbish() {
    let fixture = chromium_fixture("wrongkey");
    let cookies = read_cookies(Family::Chromium, &fixture.profile, Some(&[9u8; 32]));
    assert_eq!(cookies.unreadable, 1);
    assert!(cookies.cookies.iter().all(|cookie| cookie.name != "SID"));
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn sealed_values_round_trip_with_and_without_a_host() {
    let key = [5u8; 32];
    let sealed = seal("hello world", &key, Some(".example.com"));
    assert_eq!(open_sealed(&sealed, &key, Some(".example.com")).unwrap(), "hello world");
    let raw = seal("no host", &key, None);
    assert_eq!(open_sealed(&raw, &key, None).unwrap(), "no host");
    assert!(open_sealed(b"v20hello", &key, None).is_err());
    assert!(open_sealed(b"xx", &key, None).is_err());
}

#[test]
fn autofill_rows_are_read() {
    let fixture = chromium_fixture("autofill");
    let rows = read_autofill(Family::Chromium, &fixture.profile);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].uses, 4, "most used first");
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn firefox_cookies_are_plain_and_passwords_are_declared_unreadable() {
    let root = temp_dir("firefox");
    let profile = root.join("abc.default-release");
    fs::create_dir_all(&profile).unwrap();
    let conn = rusqlite::Connection::open(profile.join("cookies.sqlite")).unwrap();
    conn.execute_batch(
        "CREATE TABLE moz_cookies (host TEXT, name TEXT, value TEXT, path TEXT, expiry INTEGER, \
         isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO moz_cookies VALUES ('.example.com', 'FID', 'firefox-session', '/', 1900000000, 1, 0, 2)",
        [],
    )
    .unwrap();
    drop(conn);
    fs::write(profile.join("logins.json"), r#"{"logins":[{"hostname":"https://example.com"},{"hostname":"https://a.example"}]}"#)
        .unwrap();
    fs::write(
        root.join("profiles.ini"),
        "[Profile0]\nName=default\nIsRelative=1\nPath=abc.default-release\nDefault=1\n",
    )
    .unwrap();

    let roots = Roots {
        local_app_data: None,
        roaming_app_data: Some({
            let roaming = temp_dir("firefox-roaming");
            fs::create_dir_all(roaming.join("Mozilla").join("Firefox")).unwrap();
            for name in ["profiles.ini", "abc.default-release"] {
                let from = root.join(name);
                let to = roaming.join("Mozilla").join("Firefox").join(name);
                if from.is_dir() {
                    fs::create_dir_all(&to).unwrap();
                    fs::copy(from.join("cookies.sqlite"), to.join("cookies.sqlite")).unwrap();
                    fs::copy(from.join("logins.json"), to.join("logins.json")).unwrap();
                } else {
                    fs::copy(from, to).unwrap();
                }
            }
            roaming
        }),
    };
    let found = detect(&roots);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].family, Family::Firefox);
    let firefox_profile = &found[0].profiles[0];
    let preview = preview(Family::Firefox, &firefox_profile.dir);
    assert_eq!(preview.passwords, 2);
    assert_eq!(preview.cookies_importable, 1);
    assert!(preview.notes.iter().any(|note| note.contains("NSS")));

    let cookies = read_cookies(Family::Firefox, &firefox_profile.dir, None);
    assert_eq!(cookies.cookies.len(), 1);
    assert_eq!(cookies.cookies[0].value, "firefox-session");
    assert_eq!(cookies.cookies[0].expires, Some(1_900_000_000_000));
    assert_eq!(cookies.cookies[0].same_site, Some(2));

    let logins = read_logins(Family::Firefox, &firefox_profile.dir, None);
    assert_eq!(logins.unreadable, 2);
    assert!(logins.logins.is_empty(), "nothing is claimed for NSS logins");
    let _ = fs::remove_dir_all(&root);
    if let Some(roaming) = roots.roaming_app_data {
        let _ = fs::remove_dir_all(roaming);
    }
}

#[test]
fn the_report_never_promises_a_session() {
    let preview = Preview {
        bookmarks: 2,
        history: 2,
        passwords: 1,
        cookies_importable: 2,
        cookies_app_bound: 3,
        ..Default::default()
    };
    let mut report = Report { bookmarks: 2, bookmark_folders: 1, history: 2, cookies_stored: 2, cookies_app_bound: 3, ..Default::default() };
    report.explain(&preview, false);
    let text = report.lines.join("\n");
    assert!(text.contains("2 bookmark(s)"), "{text}");
    assert!(text.contains("app-bound (v20)"), "{text}");
    assert!(text.contains("does not claim"), "{text}");
    assert!(text.contains("could not be unwrapped"), "{text}");
    // The report counts what was written, not what was found.
    assert_eq!(report.passwords_stored, 0);
}

#[test]
fn a_locked_or_missing_file_is_skipped_without_a_panic() {
    let dir = temp_dir("missing");
    assert_eq!(preview(Family::Chromium, &dir), Preview {
        notes: vec![],
        ..Default::default()
    });
    assert!(read_bookmarks(Family::Chromium, &dir).is_err());
    assert!(read_history(Family::Chromium, &dir, 5).is_empty());
    assert!(read_cookies(Family::Chromium, &dir, None).cookies.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn applying_an_import_writes_bookmarks_and_history_into_a_store() {
    let fixture = chromium_fixture("apply");
    let store = crate::store::Store::open_in_memory().unwrap();
    let report = apply(
        &store,
        Family::Chromium,
        &fixture.profile,
        Categories::default(),
        1_800_000_000_000,
        100,
    )
    .unwrap();
    assert_eq!(report.bookmarks, 2);
    assert_eq!(report.bookmark_folders, 3, "the import folder plus the two from the file");

    // Everything is inside a folder named for the import.
    let roots = store.bookmarks().unwrap();
    let bar = roots.iter().find(|node| node.title == "Bookmarks bar").unwrap();
    let imported = bar
        .children
        .iter()
        .find(|node| node.title.starts_with("Imported from"))
        .expect("an import folder");
    assert_eq!(imported.children.len(), 1);
    let tools = imported.children[0].children.iter().find(|n| n.title == "Tools");
    assert!(tools.is_some(), "the nested folder survived");

    // History kept the original timestamps.
    let history = store.history("", None, 10).unwrap();
    assert_eq!(history.len(), 2);
    assert!(history.iter().any(|entry| entry.time == 1_704_067_200_000));
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn applying_only_what_was_ticked() {
    let fixture = chromium_fixture("apply-partial");
    let store = crate::store::Store::open_in_memory().unwrap();
    let report = apply(
        &store,
        Family::Chromium,
        &fixture.profile,
        Categories { bookmarks: false, history: true },
        1_800_000_000_000,
        100,
    )
    .unwrap();
    assert_eq!(report.bookmarks, 0);
    assert_eq!(report.bookmark_folders, 0);
    assert_eq!(report.history, 2);
    assert_eq!(store.bookmarks().unwrap().iter().map(|n| n.children.len()).sum::<usize>(), 0);
    let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_second_import_does_not_duplicate_history_rows() {
    let fixture = chromium_fixture("apply-twice");
    let store = crate::store::Store::open_in_memory().unwrap();
    let categories = Categories::default();
    apply(&store, Family::Chromium, &fixture.profile, categories, 1_800_000_000_000, 100).unwrap();
    let after_first = store.history("", None, 50).unwrap().len();
    apply(&store, Family::Chromium, &fixture.profile, categories, 1_800_000_000_001, 100).unwrap();
    let after_second = store.history("", None, 50).unwrap().len();
    assert_eq!(after_first, after_second, "visits are merged by URL, not appended twice");
    let _ = fs::remove_dir_all(&fixture.root);
}
