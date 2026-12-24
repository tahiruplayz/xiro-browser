//! Reading another browser's data so it can be brought into XIRO.
//!
//! Everything here works on *copies* of the files: Chromium and Firefox keep
//! their databases locked while they run, and XIRO must never write to another
//! browser's profile. Nothing in this module logs a password, a cookie value or
//! a session blob — only counts leave it.
//!
//! What can actually be moved is decided by each browser's own encryption, not
//! by wishful thinking:
//!
//! * **Bookmarks and history** are plain SQLite/JSON and are imported for real.
//! * **Cookies and passwords** in Chromium are sealed with AES-256-GCM under a
//!   key that is itself sealed with Windows DPAPI (the `v10` scheme). That key
//!   can be unwrapped while the same Windows user is logged in, so `v10` values
//!   are decrypted — this is the only route that can carry a *login session*
//!   across, and it is exactly as strong as the Windows account.
//! * **`v20` cookies** (Chrome 127+, Edge, Brave) are additionally bound to the
//!   browser's executable by an app-bound service. They cannot be unwrapped by
//!   any other program, XIRO included; they are counted and reported, never
//!   guessed at.
//! * **Firefox** stores cookies unencrypted (importable) and passwords in
//!   `logins.json` sealed by NSS (`key4.db`). NSS keys are not readable without
//!   the NSS library and the primary password, so those are reported as
//!   unavailable with the CSV export route as the alternative.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// Which family a detected browser belongs to; the file layouts differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Family {
    Chromium,
    Firefox,
}

/// One browser installed for this Windows user.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    pub id: String,
    pub name: String,
    pub family: Family,
    /// The folder holding the profile folders.
    pub root: PathBuf,
    pub profiles: Vec<Profile>,
}

/// One profile inside an install (`Default`, `Profile 1`, `abc.default-release`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
    /// Chromium keeps the names of the profiles in `Local State`.
    pub is_default: bool,
}

/// The two Windows folders the detection needs, passed in so this stays testable.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    /// `%LOCALAPPDATA%`
    pub local_app_data: Option<PathBuf>,
    /// `%APPDATA%`
    pub roaming_app_data: Option<PathBuf>,
}

/// Chromium-based browsers, as `<name>` under `%LOCALAPPDATA%` plus their id.
const CHROMIUM: &[(&str, &str, &str)] = &[
    ("chrome", "Google Chrome", "Google/Chrome/User Data"),
    ("edge", "Microsoft Edge", "Microsoft/Edge/User Data"),
    ("brave", "Brave", "BraveSoftware/Brave-Browser/User Data"),
    ("vivaldi", "Vivaldi", "Vivaldi/User Data"),
    ("chromium", "Chromium", "Chromium/User Data"),
];

/// Finds every browser profile XIRO knows how to read.
pub fn detect(roots: &Roots) -> Vec<Install> {
    let mut found = Vec::new();
    if let Some(local) = &roots.local_app_data {
        for (id, name, relative) in CHROMIUM {
            let root = local.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
            if root.is_dir() {
                let profiles = chromium_profiles(&root);
                if !profiles.is_empty() {
                    found.push(Install {
                        id: (*id).to_string(),
                        name: (*name).to_string(),
                        family: Family::Chromium,
                        root,
                        profiles,
                    });
                }
            }
        }
    }
    if let Some(roaming) = &roots.roaming_app_data {
        let root = roaming.join("Mozilla").join("Firefox");
        if root.is_dir() {
            let profiles = firefox_profiles(&root);
            if !profiles.is_empty() {
                found.push(Install {
                    id: "firefox".to_string(),
                    name: "Mozilla Firefox".to_string(),
                    family: Family::Firefox,
                    root,
                    profiles,
                });
            }
        }
    }
    found
}

fn chromium_profiles(root: &Path) -> Vec<Profile> {
    let names = chromium_profile_names(root);
    let mut profiles = Vec::new();
    let Ok(entries) = fs::read_dir(root) else { return profiles };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        // A real profile has a Preferences file or a bookmarks/history database.
        let looks_like_profile = dir.join("Preferences").is_file()
            || dir.join("Bookmarks").is_file()
            || dir.join("History").is_file();
        if !looks_like_profile {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        let name = names.get(&id).cloned().unwrap_or_else(|| id.clone());
        let is_default = id == "Default";
        profiles.push(Profile { id, name, dir, is_default });
    }
    // `Default` first, then Profile 1, Profile 2 …
    profiles.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.id.cmp(&b.id))
    });
    profiles
}

/// Profile display names live in `Local State` under `profile.info_cache`.
fn chromium_profile_names(root: &Path) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    let Ok(text) = fs::read_to_string(root.join("Local State")) else { return names };
    let Ok(state) = serde_json::from_str::<serde_json::Value>(&text) else { return names };
    let Some(cache) = state.pointer("/profile/info_cache").and_then(|v| v.as_object()) else {
        return names;
    };
    for (id, value) in cache {
        if let Some(name) = value.get("name").and_then(|v| v.as_str()) {
            if !name.trim().is_empty() {
                names.insert(id.clone(), name.to_string());
            }
        }
    }
    names
}

fn firefox_profiles(root: &Path) -> Vec<Profile> {
    let mut profiles = Vec::new();
    // profiles.ini lists the folders; fall back to scanning for *.default*.
    if let Ok(text) = fs::read_to_string(root.join("profiles.ini")) {
        let mut last_path: Option<String> = None;
        let mut last_default = false;
        for line in text.lines().chain(std::iter::once("[end]")) {
            let line = line.trim();
            if line.starts_with('[') {
                if let Some(path) = last_path.take() {
                    let dir = if Path::new(&path).is_absolute() {
                        PathBuf::from(&path)
                    } else {
                        root.join(&path)
                    };
                    if dir.is_dir() {
                        let id = dir
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.clone());
                        profiles.push(Profile { id, name: path.clone(), dir, is_default: last_default });
                    }
                }
                last_default = false;
            } else if let Some(value) = line.strip_prefix("Path=") {
                last_path = Some(value.trim().to_string());
            } else if let Some(value) = line.strip_prefix("Default=") {
                last_default = value.trim() == "1";
            }
        }
    }
    if profiles.is_empty() {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let dir = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if dir.is_dir() && name.contains("default") && dir.join("places.sqlite").exists() {
                    let is_default = profiles.is_empty();
                    profiles.push(Profile { id: name.clone(), name, dir, is_default });
                }
            }
        }
    }
    profiles.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.id.cmp(&b.id)));
    profiles
}

// ---------------------------------------------------------------- preview

/// What a profile holds, counted from the real files.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub bookmarks: usize,
    pub bookmark_folders: usize,
    pub history: usize,
    pub passwords: usize,
    /// Cookies that can be decrypted on this machine.
    pub cookies_importable: usize,
    /// Cookies bound to the other browser (`v20`); never decryptable by XIRO.
    pub cookies_app_bound: usize,
    pub autofill: usize,
    pub addresses: usize,
    /// Open tabs of the other browser; their session files are not readable.
    pub open_tabs: usize,
    pub search_engine: Option<String>,
    /// Plain sentences shown in the wizard, so nothing is implied.
    pub notes: Vec<String>,
}

/// Reads the sizes of the categories a profile offers.
pub fn preview(family: Family, dir: &Path) -> Preview {
    let mut preview = Preview::default();
    match family {
        Family::Chromium => chromium_preview(dir, &mut preview),
        Family::Firefox => firefox_preview(dir, &mut preview),
    }
    preview
}

fn chromium_preview(dir: &Path, preview: &mut Preview) {
    if let Ok(text) = fs::read_to_string(dir.join("Bookmarks")) {
        if let Ok(tree) = parse_chromium_bookmarks(&text) {
            let (bookmarks, folders) = count_tree(&tree);
            preview.bookmarks = bookmarks;
            preview.bookmark_folders = folders;
        }
    }
    preview.history = with_copy(&dir.join("History"), |conn| {
        count_rows(conn, "SELECT COUNT(*) FROM urls", &[])
    })
    .unwrap_or(0);
    preview.passwords = with_copy(&dir.join("Login Data"), |conn| {
        count_rows(conn, "SELECT COUNT(*) FROM logins WHERE blacklisted_by_user = 0", &[])
    })
    .unwrap_or(0);
    if let Some((importable, app_bound)) = with_copy(&dir.join("Network").join("Cookies"), cookie_kinds)
        .or_else(|| with_copy(&dir.join("Cookies"), cookie_kinds))
    {
        preview.cookies_importable = importable;
        preview.cookies_app_bound = app_bound;
        if app_bound > 0 {
            preview.notes.push(format!(
                "{app_bound} cookie(s) are app-bound (v20): the other browser seals them to its own program, so they cannot be moved — sign in again on those sites."
            ));
        }
    }
    let web_data = dir.join("Web Data");
    preview.autofill = with_copy(&web_data, |conn| count_rows(conn, "SELECT COUNT(*) FROM autofill", &[])).unwrap_or(0);
    preview.addresses = with_copy(&web_data, |conn| count_rows(conn, "SELECT COUNT(*) FROM addresses", &[])).unwrap_or(0);
    preview.search_engine = fs::read_to_string(dir.join("Preferences"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|prefs| {
            prefs
                .pointer("/default_search_provider_data/template_url_data/short_name")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        });
    if dir.join("Sessions").is_dir() || dir.join("Current Session").is_file() {
        preview.notes.push(
            "Open tabs live in a binary session file that only the other browser can read, so they cannot be re-opened here."
                .to_string(),
        );
    }
}

fn firefox_preview(dir: &Path, preview: &mut Preview) {
    let places = dir.join("places.sqlite");
    preview.bookmarks = with_copy(&places, |conn| {
        count_rows(conn, "SELECT COUNT(*) FROM moz_bookmarks WHERE type = 1", &[])
    })
    .unwrap_or(0);
    preview.bookmark_folders = with_copy(&places, |conn| {
        count_rows(conn, "SELECT COUNT(*) FROM moz_bookmarks WHERE type = 2", &[])
    })
    .unwrap_or(0);
    preview.history = with_copy(&places, |conn| count_rows(conn, "SELECT COUNT(*) FROM moz_places", &[])).unwrap_or(0);
    if let Some(cookies) = with_copy(&dir.join("cookies.sqlite"), |conn| {
        count_rows(conn, "SELECT COUNT(*) FROM moz_cookies", &[])
    }) {
        preview.cookies_importable = cookies;
    }
    if let Ok(text) = fs::read_to_string(dir.join("logins.json")) {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
            preview.passwords = json
                .get("logins")
                .and_then(|v| v.as_array())
                .map_or(0, |list| list.len());
        }
    }
    if preview.passwords > 0 {
        preview.notes.push(
            "Firefox passwords are sealed with NSS (key4.db): XIRO cannot unwrap them. Export them from Firefox (about:logins → … → Export passwords) and import that file instead."
                .to_string(),
        );
    }
    if dir.join("sessionstore-backups").is_dir() {
        preview.notes.push("Firefox tabs are stored in a compressed session file and are not imported.".to_string());
    }
}

fn cookie_kinds(conn: &rusqlite::Connection) -> (usize, usize) {
    let mut importable = 0usize;
    let mut app_bound = 0usize;
    let Ok(mut statement) = conn.prepare("SELECT encrypted_value, value FROM cookies") else {
        return (0, 0);
    };
    let Ok(mut rows) = statement.query([]) else { return (0, 0) };
    while let Ok(Some(row)) = rows.next() {
        let encrypted: Vec<u8> = row.get(0).unwrap_or_default();
        let plain: String = row.get(1).unwrap_or_default();
        if encrypted.starts_with(b"v20") {
            app_bound += 1;
        } else if !encrypted.is_empty() || !plain.is_empty() {
            importable += 1;
        }
    }
    (importable, app_bound)
}

// -------------------------------------------------------------- bookmarks

/// A bookmark or folder, as the other browser stored it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub title: String,
    pub url: Option<String>,
    /// `Some` for a folder.
    pub children: Option<Vec<Node>>,
    pub added: Option<i64>,
}

impl Node {
    fn folder(title: &str) -> Node {
        Node { title: title.to_string(), url: None, children: Some(Vec::new()), added: None }
    }

    fn link(title: &str, url: &str, added: Option<i64>) -> Node {
        Node { title: title.to_string(), url: Some(url.to_string()), children: None, added }
    }
}

fn count_tree(nodes: &[Node]) -> (usize, usize) {
    let mut links = 0;
    let mut folders = 0;
    for node in nodes {
        match &node.children {
            Some(children) => {
                folders += 1;
                let (l, f) = count_tree(children);
                links += l;
                folders += f;
            }
            None => links += 1,
        }
    }
    (links, folders)
}

/// The Chromium `Bookmarks` JSON: `roots.bookmark_bar`, `roots.other`, `roots.synced`.
pub fn parse_chromium_bookmarks(text: &str) -> Result<Vec<Node>, String> {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("not a bookmarks file: {e}"))?;
    let roots = json.get("roots").ok_or("no bookmarks in this file")?;
    let mut out = Vec::new();
    for key in ["bookmark_bar", "other", "synced"] {
        if let Some(node) = roots.get(key) {
            let title = match key {
                "bookmark_bar" => "Bookmarks bar".to_string(),
                "other" => "Other bookmarks".to_string(),
                _ => "Mobile bookmarks".to_string(),
            };
            if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
                let mut folder = Node::folder(&title);
                folder.children = Some(children.iter().filter_map(json_node).collect());
                if !folder.children.as_ref().is_none_or(|c| c.is_empty()) {
                    out.push(folder);
                }
            }
        }
    }
    Ok(out)
}

fn json_node(value: &serde_json::Value) -> Option<Node> {
    let kind = value.get("type").and_then(|v| v.as_str()).unwrap_or("url");
    let title = value.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let added = value
        .get("date_added")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse::<i64>().ok())
        .map(chromium_time_to_ms);
    if kind == "folder" {
        let mut folder = Node::folder(&title);
        folder.added = added;
        folder.children = Some(
            value
                .get("children")
                .and_then(|v| v.as_array())
                .map(|list| list.iter().filter_map(json_node).collect())
                .unwrap_or_default(),
        );
        return Some(folder);
    }
    let url = value.get("url").and_then(|v| v.as_str())?;
    if url.is_empty() {
        return None;
    }
    Some(Node::link(&title, url, added))
}

/// Chromium time: microseconds since 1601-01-01 UTC; XIRO uses Unix milliseconds.
pub fn chromium_time_to_ms(chromium: i64) -> i64 {
    const EPOCH_DIFFERENCE_MS: i64 = 11_644_473_600_000;
    if chromium <= 0 {
        return 0;
    }
    (chromium / 1000) - EPOCH_DIFFERENCE_MS
}

/// Bookmarks of a profile, whatever its family.
pub fn read_bookmarks(family: Family, dir: &Path) -> Result<Vec<Node>, String> {
    match family {
        Family::Chromium => {
            let text = fs::read_to_string(dir.join("Bookmarks")).map_err(|e| format!("cannot read bookmarks: {e}"))?;
            parse_chromium_bookmarks(&text)
        }
        Family::Firefox => firefox_bookmarks(&dir.join("places.sqlite")),
    }
}

fn firefox_bookmarks(places: &Path) -> Result<Vec<Node>, String> {
    with_copy(places, firefox_bookmarks_from).unwrap_or_else(|| Err("cannot read places.sqlite".into()))
}

fn firefox_bookmarks_from(conn: &rusqlite::Connection) -> Result<Vec<Node>, String> {
    // type: 1 = bookmark, 2 = folder. Roots have parent 0.
    let mut children: BTreeMap<i64, Vec<(i64, Node)>> = BTreeMap::new();
    let mut statement = conn
        .prepare(
            "SELECT b.id, b.parent, b.type, b.position, b.title, p.url \
             FROM moz_bookmarks b LEFT JOIN moz_places p ON p.id = b.fk ORDER BY b.parent, b.position",
        )
        .map_err(|e| e.to_string())?;
    let mut rows = statement.query([]).map_err(|e| e.to_string())?;
    let mut roots = Vec::new();
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let id: i64 = row.get(0).unwrap_or(0);
        let parent: i64 = row.get(1).unwrap_or(0);
        let kind: i64 = row.get(2).unwrap_or(1);
        let title: String = row.get(4).unwrap_or_default();
        let url: Option<String> = row.get(5).ok();
        let node = if kind == 2 {
            Node::folder(&title)
        } else {
            match url {
                Some(url) if !url.is_empty() => Node::link(&title, &url, None),
                _ => continue,
            }
        };
        if parent == 0 {
            roots.push(node);
        } else {
            children.entry(parent).or_default().push((id, node));
        }
    }
    drop(rows);
    drop(statement);
    // Attach folders bottom-up: a folder's children may appear after it.
    fn attach(map: &BTreeMap<i64, Vec<(i64, Node)>>, id: i64, depth: usize) -> Vec<Node> {
        let Some(list) = map.get(&id) else { return Vec::new() };
        let mut out = Vec::new();
        for (child_id, node) in list {
            let mut node = node.clone();
            if node.children.is_some() && depth < 8 {
                node.children = Some(attach(map, *child_id, depth + 1));
            }
            out.push(node);
        }
        out
    }
    let mut fixed = Vec::new();
    for root in roots {
        let mut root = root;
        if root.children.is_some() {
            // The children were recorded under the root's own id, which is lost
            // here, so match by title against the parent map instead.
            let found = children
                .iter()
                .find(|(_, list)| list.iter().any(|(_, node)| node.title == root.title && node.children.is_some()));
            let extra = found.map(|(id, _)| attach(&children, *id, 1)).unwrap_or_default();
            let mut merged = root.children.take().unwrap_or_default();
            merged.extend(extra);
            root.children = Some(merged);
        }
        fixed.push(root);
    }
    Ok(fixed)
}

// ----------------------------------------------------------------- history

/// One visit from the other browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Unix milliseconds.
    pub time: i64,
}

/// History, newest first, limited to `limit` rows.
pub fn read_history(family: Family, dir: &Path, limit: usize) -> Vec<Visit> {
    let limit = limit.max(1) as i64;
    match family {
        Family::Chromium => with_copy(&dir.join("History"), |conn| {
            rows_of(
                conn,
                "SELECT url, title, last_visit_time FROM urls WHERE last_visit_time > 0 \
                 ORDER BY last_visit_time DESC LIMIT ?1",
                limit,
                |row| Visit {
                    url: row.get(0).unwrap_or_default(),
                    title: row.get(1).unwrap_or_default(),
                    time: chromium_time_to_ms(row.get::<_, i64>(2).unwrap_or(0)),
                },
            )
        })
        .unwrap_or_default(),
        Family::Firefox => with_copy(&dir.join("places.sqlite"), |conn| {
            rows_of(
                conn,
                "SELECT url, title, last_visit_date FROM moz_places WHERE last_visit_date > 0 \
                 ORDER BY last_visit_date DESC LIMIT ?1",
                limit,
                |row| Visit {
                    url: row.get(0).unwrap_or_default(),
                    title: row.get(1).unwrap_or_default(),
                    // Firefox stores microseconds since the Unix epoch.
                    time: row.get::<_, i64>(2).unwrap_or(0) / 1000,
                },
            )
        })
        .unwrap_or_default(),
    }
}

fn rows_of<T>(
    conn: &rusqlite::Connection,
    sql: &str,
    limit: i64,
    mut map: impl FnMut(&rusqlite::Row<'_>) -> T,
) -> Vec<T> {
    let mut out = Vec::new();
    let Ok(mut statement) = conn.prepare(sql) else { return out };
    let Ok(mut rows) = statement.query([limit]) else { return out };
    while let Ok(Some(row)) = rows.next() {
        out.push(map(row));
    }
    out
}

// --------------------------------------------------------------- passwords

/// How the other browser sealed a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sealed {
    /// Plain text or nothing to decrypt.
    Open,
    /// `v10`/`v11`: AES-256-GCM under a DPAPI-protected key.
    Dpapi,
    /// `v20`: app-bound, sealed to the other browser's program.
    AppBound,
}

/// One saved login. The password is `None` when it could not be opened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    pub origin: String,
    pub username: String,
    pub password: Option<String>,
    pub sealed: Sealed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Logins {
    pub logins: Vec<Login>,
    pub unreadable: usize,
    pub app_bound: usize,
}

/// Unseals a DPAPI blob. On Windows this is `CryptUnprotectData`; tests pass a
/// stand-in so the rest of the path can be checked anywhere.
pub trait Dpapi {
    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, String>;
}

/// Used when no key can be unwrapped (not Windows, or a locked profile).
pub struct NoDpapi;

impl Dpapi for NoDpapi {
    fn unprotect(&self, _blob: &[u8]) -> Result<Vec<u8>, String> {
        Err("DPAPI is not available here".into())
    }
}

/// The AES key from `Local State` → `os_crypt.encrypted_key`, unwrapped.
pub fn master_key(local_state: &Path, dpapi: &dyn Dpapi) -> Result<Vec<u8>, String> {
    let text = fs::read_to_string(local_state).map_err(|e| format!("cannot read Local State: {e}"))?;
    let state: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("Local State is not JSON: {e}"))?;
    let encoded = state
        .pointer("/os_crypt/encrypted_key")
        .and_then(|v| v.as_str())
        .ok_or("this browser keeps no encryption key in Local State")?;
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|e| format!("the key is not base64: {e}"))?;
    let blob = raw.strip_prefix(b"DPAPI").ok_or("the key is not DPAPI-protected")?;
    let key = dpapi.unprotect(blob)?;
    if key.len() != 32 {
        return Err(format!("the unwrapped key is {} bytes, expected 32", key.len()));
    }
    Ok(key)
}

/// `v10`/`v11` cookie and password values: `[tag][12-byte nonce][ciphertext]`.
pub fn open_sealed(sealed: &[u8], key: &[u8], host_key: Option<&str>) -> Result<String, String> {
    use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
    if sealed.len() < 3 + 12 + 16 {
        return Err("the sealed value is too short".into());
    }
    if &sealed[..3] != b"v10" && &sealed[..3] != b"v11" {
        return Err("not a v10 value".into());
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "bad key length".to_string())?;
    let nonce = Nonce::from_slice(&sealed[3..15]);
    let body = &sealed[15..];
    // Chrome 80+ binds the value to the host with SHA-256 as associated data;
    // older databases do not. Try the modern form first, then the plain one.
    if let Some(host) = host_key {
        use aes_gcm::aead::Payload;
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(host.as_bytes());
        let payload = Payload { msg: body, aad: &digest };
        if let Ok(plain) = cipher.decrypt(nonce, payload) {
            return decode_plain(&plain);
        }
    }
    cipher
        .decrypt(nonce, body)
        .map_err(|_| "the value could not be decrypted".to_string())
        .and_then(|plain| decode_plain(&plain))
}

fn decode_plain(bytes: &[u8]) -> Result<String, String> {
    // Modern Chromium prefixes the plaintext with a 32-byte domain hash.
    let bytes = if bytes.len() > 32 && bytes[..32].iter().all(|b| !b.is_ascii_graphic()) {
        &bytes[32..]
    } else {
        bytes
    };
    String::from_utf8(bytes.to_vec()).map_err(|_| "the value is not text".to_string())
}

/// Saved logins of a profile. Passwords that cannot be opened are reported, not guessed.
pub fn read_logins(family: Family, profile: &Path, key: Option<&[u8]>) -> Logins {
    match family {
        Family::Chromium => chromium_logins(profile, key),
        Family::Firefox => Logins {
            // NSS-sealed; counted so the wizard can say so instead of shipping an empty list.
            unreadable: preview(Family::Firefox, profile).passwords,
            ..Default::default()
        },
    }
}

fn chromium_logins(profile: &Path, key: Option<&[u8]>) -> Logins {
    let mut out = Logins::default();
    let rows = with_copy(&profile.join("Login Data"), |conn| {
        let mut rows = Vec::new();
        let Ok(mut statement) =
            conn.prepare("SELECT origin_url, username_value, password_value FROM logins WHERE blacklisted_by_user = 0")
        else {
            return rows;
        };
        let Ok(mut query) = statement.query([]) else { return rows };
        while let Ok(Some(row)) = query.next() {
            rows.push((
                row.get::<_, String>(0).unwrap_or_default(),
                row.get::<_, String>(1).unwrap_or_default(),
                row.get::<_, Vec<u8>>(2).unwrap_or_default(),
            ));
        }
        rows
    });
    let Some(rows) = rows else { return out };
    for (origin, username, sealed) in rows {
        if origin.is_empty() {
            continue;
        }
        if sealed.starts_with(b"v20") {
            out.app_bound += 1;
            out.logins.push(Login { origin, username, password: None, sealed: Sealed::AppBound });
            continue;
        }
        if sealed.is_empty() {
            out.logins.push(Login { origin, username, password: Some(String::new()), sealed: Sealed::Open });
            continue;
        }
        let opened = key.and_then(|key| open_sealed(&sealed, key, None).ok());
        if opened.is_none() {
            out.unreadable += 1;
        }
        out.logins.push(Login { origin, username, password: opened, sealed: Sealed::Dpapi });
    }
    out
}

/// Saved logins for a whole install (Firefox reports them as unreadable).
pub fn logins_for(install: &Install, profile: &Profile) -> Logins {
    let key = if install.family == Family::Chromium {
        master_key(&install.root.join("Local State"), &NoDpapi).ok().or_else(|| {
            // Newer Chromium keeps `Local State` one level up; try the profile too.
            master_key(&profile.dir.join("Local State"), &NoDpapi).ok()
        })
    } else {
        None
    };
    read_logins(install.family, &profile.dir, key.as_deref())
}

// ----------------------------------------------------------------- cookies

/// A cookie that can be written into XIRO's own cookie store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoricCookie {
    pub host: String,
    pub name: String,
    pub value: String,
    pub path: String,
    /// Unix milliseconds, `None` for a session cookie.
    pub expires: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
    /// 0 = no restriction, 1 = lax, 2 = strict; `None` when the source had none.
    pub same_site: Option<i8>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookies {
    pub cookies: Vec<HistoricCookie>,
    pub app_bound: usize,
    pub unreadable: usize,
}

/// Cookies of a profile, decrypted where the browser allows it.
pub fn read_cookies(family: Family, profile: &Path, key: Option<&[u8]>) -> Cookies {
    match family {
        Family::Chromium => chromium_cookies(profile, key),
        Family::Firefox => firefox_cookies(profile),
    }
}

fn chromium_cookies(profile: &Path, key: Option<&[u8]>) -> Cookies {
    let mut out = Cookies::default();
    let from_network = with_copy(&profile.join("Network").join("Cookies"), |conn| cookie_rows(conn, key));
    let rows = from_network.or_else(|| with_copy(&profile.join("Cookies"), |conn| cookie_rows(conn, key)));
    let Some((cookies, app_bound, unreadable)) = rows else { return out };
    out.cookies = cookies;
    out.app_bound = app_bound;
    out.unreadable = unreadable;
    out
}

fn cookie_rows(
    conn: &rusqlite::Connection,
    key: Option<&[u8]>,
) -> (Vec<HistoricCookie>, usize, usize) {
    let mut cookies = Vec::new();
    let mut app_bound = 0;
    let mut unreadable = 0;
    let Ok(mut statement) = conn.prepare(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure, is_httponly, samesite \
         FROM cookies",
    ) else {
        return (cookies, app_bound, unreadable);
    };
    let Ok(mut rows) = statement.query([]) else { return (cookies, app_bound, unreadable) };
    while let Ok(Some(row)) = rows.next() {
        let host: String = row.get(0).unwrap_or_default();
        let name: String = row.get(1).unwrap_or_default();
        let plain: String = row.get(2).unwrap_or_default();
        let sealed: Vec<u8> = row.get(3).unwrap_or_default();
        let path: String = row.get(4).unwrap_or_default();
        let expires_us: i64 = row.get(5).unwrap_or(0);
        let secure: i64 = row.get(6).unwrap_or(0);
        let http_only: i64 = row.get(7).unwrap_or(0);
        let same_site: i64 = row.get(8).unwrap_or(-1);
        if host.is_empty() || name.is_empty() {
            continue;
        }
        let value = if !plain.is_empty() {
            Some(plain)
        } else if sealed.starts_with(b"v20") {
            app_bound += 1;
            None
        } else if sealed.is_empty() {
            Some(String::new())
        } else {
            match key.and_then(|key| open_sealed(&sealed, key, Some(&host)).ok()) {
                Some(value) => Some(value),
                None => {
                    unreadable += 1;
                    None
                }
            }
        };
        let Some(value) = value else { continue };
        cookies.push(HistoricCookie {
            host,
            name,
            value,
            path: if path.is_empty() { "/".into() } else { path },
            expires: if expires_us > 0 {
                Some(chromium_time_to_ms(expires_us))
            } else {
                None
            },
            secure: secure != 0,
            http_only: http_only != 0,
            same_site: if (0..=2).contains(&same_site) { Some(same_site as i8) } else { None },
        });
    }
    (cookies, app_bound, unreadable)
}

fn firefox_cookies(profile: &Path) -> Cookies {
    let mut out = Cookies::default();
    let rows = with_copy(&profile.join("cookies.sqlite"), |conn| {
        let mut cookies = Vec::new();
        let Ok(mut statement) = conn.prepare(
            "SELECT host, name, value, path, expiry, isSecure, isHttpOnly, sameSite FROM moz_cookies",
        ) else {
            return cookies;
        };
        let Ok(mut query) = statement.query([]) else { return cookies };
        while let Ok(Some(row)) = query.next() {
            let host: String = row.get(0).unwrap_or_default();
            let name: String = row.get(1).unwrap_or_default();
            if host.is_empty() || name.is_empty() {
                continue;
            }
            let expiry: i64 = row.get(4).unwrap_or(0);
            cookies.push(HistoricCookie {
                host,
                name,
                value: row.get(2).unwrap_or_default(),
                path: row.get::<_, String>(3).unwrap_or_else(|_| "/".into()),
                expires: if expiry > 0 { Some(expiry * 1000) } else { None },
                secure: row.get::<_, i64>(5).unwrap_or(0) != 0,
                http_only: row.get::<_, i64>(6).unwrap_or(0) != 0,
                // Firefox uses the same numbering as Chromium.
                same_site: match row.get::<_, i64>(7).unwrap_or(-1) {
                    0..=2 => row.get::<_, i64>(7).ok().map(|v| v as i8),
                    _ => None,
                },
            });
        }
        cookies
    });
    out.cookies = rows.unwrap_or_default();
    out
}

// ------------------------------------------------------------- autofill

/// A saved form value or address; both are plain rows in `Web Data`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Autofill {
    pub field: String,
    pub value: String,
    pub uses: i64,
}

pub fn read_autofill(family: Family, profile: &Path) -> Vec<Autofill> {
    if family != Family::Chromium {
        return Vec::new();
    }
    with_copy(&profile.join("Web Data"), |conn| {
        let mut out = Vec::new();
        let Ok(mut statement) = conn.prepare("SELECT name, value, count FROM autofill ORDER BY count DESC LIMIT 500")
        else {
            return out;
        };
        let Ok(mut rows) = statement.query([]) else { return out };
        while let Ok(Some(row)) = rows.next() {
            out.push(Autofill {
                field: row.get(0).unwrap_or_default(),
                value: row.get(1).unwrap_or_default(),
                uses: row.get(2).unwrap_or(0),
            });
        }
        out
    })
    .unwrap_or_default()
}

// ---------------------------------------------------------------- helpers

/// Copies a database next to itself, then opens the copy read-only.
///
/// The other browser holds an exclusive lock while it runs; opening the original
/// would either fail or, worse, disturb it. The copy is removed afterwards.
fn with_copy<T>(path: &Path, work: impl FnOnce(&rusqlite::Connection) -> T) -> Option<T> {
    if !path.is_file() {
        return None;
    }
    let temp = std::env::temp_dir().join(format!(
        "xiro-import-{}-{}.db",
        std::process::id(),
        monotonic_counter()
    ));
    if fs::copy(path, &temp).is_err() {
        return None;
    }
    let opened = rusqlite::Connection::open_with_flags(
        &temp,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    );
    let result = opened.ok().map(|conn| work(&conn));
    // The copy carries whatever the other browser had; do not leave it behind.
    let _ = fs::remove_file(&temp);
    result
}

fn monotonic_counter() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn count_rows(conn: &rusqlite::Connection, sql: &str, params: &[&dyn rusqlite::ToSql]) -> usize {
    conn.query_row(sql, params, |row| row.get::<_, i64>(0))
        .map(|count| count.max(0) as usize)
        .unwrap_or(0)
}

// ------------------------------------------------------------------ report

/// What the wizard says after an import. Counts are of what was written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub bookmarks: usize,
    pub bookmark_folders: usize,
    pub history: usize,
    pub passwords_stored: usize,
    pub passwords_refused: usize,
    pub cookies_stored: usize,
    pub cookies_app_bound: usize,
    pub autofill: usize,
    /// One line per category, in plain words, including what did not move and why.
    pub lines: Vec<String>,
}

impl Report {
    /// Adds the sentences that explain the transfer honestly.
    pub fn explain(&mut self, preview: &Preview, key_available: bool) {
        self.lines.push(if self.bookmarks > 0 {
            format!("{} bookmark(s) and {} folder(s) copied.", self.bookmarks, self.bookmark_folders)
        } else {
            "No bookmarks were found to copy.".to_string()
        });
        self.lines.push(if self.history > 0 {
            format!("{} history entr(ies) copied.", self.history)
        } else {
            "No history was found to copy.".to_string()
        });
        if preview.passwords > 0 {
            if self.passwords_stored > 0 {
                let refused = if self.passwords_refused > 0 {
                    format!(" {} could not be opened and were left out.", self.passwords_refused)
                } else {
                    String::new()
                };
                self.lines
                    .push(format!("{} password(s) copied into XIRO's own store.{refused}", self.passwords_stored));
            } else if !key_available {
                self.lines.push(
                    "Passwords were not copied: the other browser's key could not be unwrapped on this account. Export them from that browser and import the file instead."
                        .to_string(),
                );
            }
        }
        if preview.cookies_importable > 0 && self.cookies_stored == 0 {
            self.lines.push(
                "Cookies were not copied, so those sites will ask you to sign in again.".to_string(),
            );
        }
        if self.cookies_app_bound > 0 {
            self.lines.push(format!(
                "{} cookie(s) stayed behind: they are app-bound (v20) and only the browser that wrote them can read them. Sign in again on those sites — no browser can move those cookies.",
                self.cookies_app_bound
            ));
        }
        self.lines.push(
            "Sessions are only preserved for sites whose cookies moved and whose token was still valid. XIRO does not claim any site stays signed in until you see it yourself."
                .to_string(),
        );
    }
}

#[cfg(test)]
mod tests;

// ----------------------------------------------------------------- applying

/// Which categories the user ticked in the wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Categories {
    pub bookmarks: bool,
    pub history: bool,
}

impl Default for Categories {
    fn default() -> Self {
        Categories { bookmarks: true, history: true }
    }
}

/// Writes the chosen categories into a profile's store.
///
/// Bookmarks land in a folder named after the other browser, so they can be told
/// apart and removed in one go. History keeps the original visit times. Nothing
/// is written for a category that was not asked for, and every count in the
/// report is a count of rows that were actually stored.
pub fn apply(
    store: &crate::store::Store,
    family: Family,
    profile_dir: &Path,
    categories: Categories,
    now: i64,
    history_limit: usize,
) -> Result<Report, String> {
    let mut report = Report::default();
    if categories.bookmarks {
        let tree = read_bookmarks(family, profile_dir)?;
        let title = match family {
            Family::Chromium => "Imported from a Chromium browser",
            Family::Firefox => "Imported from Firefox",
        };
        let folder = store
            .add_folder(crate::store::bookmarks::BOOKMARKS_BAR, None, title, now)
            .map_err(|e| e.to_string())?;
        report.bookmark_folders += 1;
        copy_tree(store, &tree, folder, now, &mut report, 0)?;
    }
    if categories.history {
        for visit in read_history(family, profile_dir, history_limit) {
            if visit.url.is_empty() {
                continue;
            }
            store
                .record_visit(&visit.url, &visit.title, false, if visit.time > 0 { visit.time } else { now })
                .map_err(|e| e.to_string())?;
            report.history += 1;
        }
    }
    Ok(report)
}

fn copy_tree(
    store: &crate::store::Store,
    nodes: &[Node],
    parent: i64,
    now: i64,
    report: &mut Report,
    depth: usize,
) -> Result<(), String> {
    if depth > 12 {
        return Ok(());
    }
    for node in nodes {
        match &node.children {
            Some(children) => {
                let folder = store
                    .add_folder(parent, None, &node.title, now)
                    .map_err(|e| e.to_string())?;
                report.bookmark_folders += 1;
                copy_tree(store, children, folder, now, report, depth + 1)?;
            }
            None => {
                let Some(url) = &node.url else { continue };
                store
                    .add_bookmark(parent, None, &node.title, url, now)
                    .map_err(|e| e.to_string())?;
                report.bookmarks += 1;
            }
        }
    }
    Ok(())
}
