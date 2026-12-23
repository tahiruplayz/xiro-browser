//! Per-profile data on disk: the profile list and one database per profile,
//! with its settings cached.

use std::{
    cell::{Ref, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use xiro_core::{profiles::Profiles, settings::Settings, store::Store};

use crate::log_error;

pub struct ProfileData {
    pub store: Store,
    pub settings: RefCell<Settings>,
}

impl ProfileData {
    fn new(store: Store) -> ProfileData {
        let settings = store.settings().unwrap_or_else(|e| {
            log_error!("cannot read settings: {e}");
            Settings::default()
        });
        ProfileData { store, settings: RefCell::new(settings) }
    }
}

pub struct ProfileStores {
    dir: PathBuf,
    registry: RefCell<Profiles>,
    open: RefCell<HashMap<String, Rc<ProfileData>>>,
}

impl ProfileStores {
    pub fn open(dir: &Path) -> Result<ProfileStores, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let registry = Profiles::load(&dir.join("profiles.json"));
        Ok(ProfileStores { dir: dir.to_path_buf(), registry: RefCell::new(registry), open: RefCell::default() })
    }

    pub fn registry(&self) -> Ref<'_, Profiles> {
        self.registry.borrow()
    }

    /// Changes the profile list and writes it.
    pub fn change_registry<T>(&self, f: impl FnOnce(&mut Profiles) -> Result<T, String>) -> Result<T, String> {
        let mut registry = self.registry.borrow_mut();
        let value = f(&mut registry)?;
        registry.save(&self.dir.join("profiles.json"))?;
        Ok(value)
    }

    fn profile_dir(&self, id: &str) -> PathBuf {
        self.dir.join("profiles").join(id)
    }

    /// The data of a profile, opening its database on first use. A database
    /// that cannot be opened is replaced by an in-memory one so the browser
    /// still works.
    pub fn get(&self, id: &str) -> Rc<ProfileData> {
        if let Some(data) = self.open.borrow().get(id) {
            return data.clone();
        }
        let dir = self.profile_dir(id);
        let store = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|()| Store::open(&dir.join("xiro.db")).map_err(|e| e.to_string()))
            .unwrap_or_else(|e| {
                log_error!("cannot open the profile database: {e}");
                Store::open_in_memory().expect("in-memory database")
            });
        let data = Rc::new(ProfileData::new(store));
        self.open.borrow_mut().insert(id.to_string(), data.clone());
        data
    }

    pub fn open_profiles(&self) -> Vec<Rc<ProfileData>> {
        self.open.borrow().values().cloned().collect()
    }

    /// Deletes a profile's database.
    pub fn forget(&self, id: &str) {
        self.open.borrow_mut().remove(id);
        if let Err(e) = std::fs::remove_dir_all(self.profile_dir(id)) {
            if e.kind() != std::io::ErrorKind::NotFound {
                log_error!("cannot delete profile data: {e}");
            }
        }
    }
}
