//! The list of XIRO profiles (`profiles.json` in the data folder).

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The first profile; it cannot be deleted.
pub const DEFAULT_ID: &str = "default";
pub const COLORS: [&str; 8] =
    ["#e52e3b", "#f97316", "#eab308", "#22c55e", "#06b6d4", "#3b82f6", "#a855f7", "#94a3b8"];
const MAX_PROFILES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profiles {
    pub profiles: Vec<Profile>,
    pub last_used: String,
    /// Number of the next profile. Ids are never reused, so a new profile can
    /// never see the data of a deleted one.
    #[serde(default)]
    pub next: u32,
}

impl Default for Profiles {
    fn default() -> Self {
        Profiles {
            profiles: vec![Profile { id: DEFAULT_ID.into(), name: "Personal".into(), color: COLORS[0].into() }],
            last_used: DEFAULT_ID.into(),
            next: 1,
        }
    }
}

/// Ids are used as folder and WebView2 profile names.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn clean_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    if name.is_empty() {
        return Err("A profile needs a name".into());
    }
    Ok(name)
}

fn clean_color(color: &str) -> String {
    COLORS.iter().find(|c| c.eq_ignore_ascii_case(color)).unwrap_or(&COLORS[0]).to_string()
}

impl Profiles {
    /// Loads the registry. A damaged file is kept as `profiles.json.bak` and
    /// replaced by the default.
    pub fn load(path: &Path) -> Profiles {
        let Ok(text) = std::fs::read_to_string(path) else { return Profiles::default() };
        match serde_json::from_str::<Profiles>(&text) {
            Ok(p) => p.sanitized(),
            Err(_) => {
                let _ = std::fs::copy(path, path.with_extension("json.bak"));
                Profiles::default()
            }
        }
    }

    fn sanitized(mut self) -> Profiles {
        let mut seen = std::collections::HashSet::new();
        self.profiles.retain(|p| valid_id(&p.id) && seen.insert(p.id.clone()));
        if !self.profiles.iter().any(|p| p.id == DEFAULT_ID) {
            self.profiles.insert(0, Profiles::default().profiles.remove(0));
        }
        if self.get(&self.last_used).is_none() {
            self.last_used = DEFAULT_ID.into();
        }
        self
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| e.to_string())
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn create(&mut self, name: &str, color: &str) -> Result<String, String> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(format!("XIRO supports up to {MAX_PROFILES} profiles"));
        }
        let name = clean_name(name)?;
        let highest = self.profiles.iter().filter_map(|p| p.id.strip_prefix('p')?.parse::<u32>().ok()).max();
        let number = self.next.max(highest.map_or(1, |n| n + 1));
        self.next = number + 1;
        let id = format!("p{number}");
        self.profiles.push(Profile { id: id.clone(), name, color: clean_color(color) });
        Ok(id)
    }

    pub fn update(&mut self, id: &str, name: &str, color: &str) -> Result<(), String> {
        let name = clean_name(name)?;
        let profile = self.profiles.iter_mut().find(|p| p.id == id).ok_or("no such profile")?;
        profile.name = name;
        profile.color = clean_color(color);
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        if id == DEFAULT_ID {
            return Err("The first profile cannot be deleted".into());
        }
        if self.get(id).is_none() {
            return Err("no such profile".into());
        }
        self.profiles.retain(|p| p.id != id);
        if self.last_used == id {
            self.last_used = DEFAULT_ID.into();
        }
        Ok(())
    }

    /// The WebView2 profile name for a XIRO profile.
    pub fn webview_name(id: &str) -> String {
        format!("xiro-{id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_not_reused() {
        let mut p = Profiles::default();
        let first = p.create("A", "#22c55e").unwrap();
        p.delete(&first).unwrap();
        assert_ne!(p.create("B", "#22c55e").unwrap(), first);
    }

    #[test]
    fn create_update_delete_and_reload() {
        let dir = std::env::temp_dir().join(format!("xiro-profiles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profiles.json");
        let mut p = Profiles::load(&path);
        assert_eq!(p.profiles.len(), 1);
        let work = p.create("  Work ", "#3B82F6").unwrap();
        assert_eq!(work, "p1");
        assert!(p.create("   ", "#000").is_err());
        p.update(&work, "Office", "nonsense").unwrap();
        p.last_used = work.clone();
        p.save(&path).unwrap();
        let mut loaded = Profiles::load(&path);
        assert_eq!(loaded.get(&work).unwrap().name, "Office");
        assert_eq!(loaded.get(&work).unwrap().color, COLORS[0]);
        assert_eq!(loaded.last_used, work);
        assert!(loaded.delete(DEFAULT_ID).is_err());
        loaded.delete(&work).unwrap();
        assert_eq!(loaded.last_used, DEFAULT_ID);

        std::fs::write(&path, "{broken").unwrap();
        assert_eq!(Profiles::load(&path), Profiles::default());
        assert!(path.with_extension("json.bak").exists());
        std::fs::write(&path, r#"{"profiles":[{"id":"../x","name":"evil","color":""}],"lastUsed":"../x"}"#).unwrap();
        let p = Profiles::load(&path);
        assert_eq!(p.profiles.len(), 1);
        assert_eq!(p.last_used, DEFAULT_ID);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
