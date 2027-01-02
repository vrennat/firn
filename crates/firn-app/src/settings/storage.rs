//! Where settings are kept: a file, or the browser.

/// Platform persistence abstraction (SPEC section 5.1).
pub trait Storage {
    fn load(&self, key: &str) -> Option<String>;
    fn save(&self, key: &str, data: &str) -> Result<(), String>;
}

/// Native filesystem storage under the OS user config directory.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct FileStorage {
    dir: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl FileStorage {
    /// Resolves the platform's standard per-user Firn config directory without
    /// requiring extra dependencies.
    pub fn platform_default() -> Self {
        let base = if cfg!(target_os = "macos") {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|h| h.join("Library").join("Application Support").join("Firn"))
        } else if cfg!(target_os = "windows") {
            std::env::var_os("APPDATA")
                .map(std::path::PathBuf::from)
                .map(|p| p.join("Firn"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|dir| !dir.is_empty())
                .map(std::path::PathBuf::from)
                .map(|p| p.join("firn"))
                .or_else(|| {
                    std::env::var_os("HOME")
                        .map(std::path::PathBuf::from)
                        .map(|h| h.join(".config").join("firn"))
                })
        };
        Self {
            dir: base.unwrap_or_else(|| std::path::PathBuf::from(".firn")),
        }
    }

    /// Root folder (`~/Library/Application Support/Firn` on macOS).
    pub fn root(&self) -> &std::path::Path {
        &self.dir
    }

    /// Where runs are written down.
    pub fn runs(&self) -> std::path::PathBuf {
        self.dir.join("runs")
    }

    fn path_for(&self, key: &str) -> std::path::PathBuf {
        let clean = key.replace(['/', '\\'], "_");
        self.dir.join(clean)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage for FileStorage {
    fn load(&self, key: &str) -> Option<String> {
        std::fs::read_to_string(self.path_for(key)).ok()
    }

    fn save(&self, key: &str, data: &str) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let target = self.path_for(key);
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // Each writer owns its staging file until rename. Sharing one
        // lets a concurrent save continue writing into the live file.
        let (tmp, mut file) = loop {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let tmp = target.with_extension(format!("{}.{}.tmp", std::process::id(), seq));
            match std::fs::File::create_new(&tmp) {
                Ok(file) => break (tmp, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        let result = file
            .write_all(data.as_bytes())
            .and_then(|_| file.sync_all());
        drop(file);
        result
            .and_then(|_| std::fs::rename(&tmp, &target))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            })
    }
}

/// Browser `localStorage` backend on `wasm32`.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug, Default)]
pub struct WebStorage;

#[cfg(target_arch = "wasm32")]
impl Storage for WebStorage {
    fn load(&self, key: &str) -> Option<String> {
        let win = web_sys::window()?;
        let store = win.local_storage().ok()??;
        store.get_item(&format!("firn:{key}")).ok()?
    }

    fn save(&self, key: &str, data: &str) -> Result<(), String> {
        let win = web_sys::window().ok_or("no window")?;
        let store = win
            .local_storage()
            .map_err(|_| "localStorage unavailable")?
            .ok_or("localStorage missing")?;
        store
            .set_item(&format!("firn:{key}"), data)
            .map_err(|_| "localStorage write failed".into())
    }
}

/// In-memory storage for deterministic headless runs and tests.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub struct MemoryStorage {
    entries: std::cell::RefCell<std::collections::BTreeMap<String, String>>,
}

#[cfg(test)]
impl Storage for MemoryStorage {
    fn load(&self, key: &str) -> Option<String> {
        self.entries.borrow().get(key).cloned()
    }

    fn save(&self, key: &str, data: &str) -> Result<(), String> {
        self.entries
            .borrow_mut()
            .insert(key.to_string(), data.to_string());
        Ok(())
    }
}

/// A worker can own a clone of the same directory the game opened.
#[cfg(not(target_arch = "wasm32"))]
pub fn default_storage() -> Box<FileStorage> {
    Box::new(FileStorage::platform_default())
}

#[cfg(target_arch = "wasm32")]
pub fn default_storage() -> Box<dyn Storage> {
    Box::new(WebStorage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SETTINGS_KEY;

    #[test]
    fn atomic_save_does_not_overwrite_another_writers_temp() {
        let store = FileStorage {
            dir: format!("settings-test-{}", std::process::id()).into(),
        };
        std::fs::create_dir(&store.dir).unwrap();
        let other = store.path_for(SETTINGS_KEY).with_extension("tmp");
        std::fs::write(&other, "in progress").unwrap();
        store.save(SETTINGS_KEY, "ours").unwrap();
        let original = std::fs::read_to_string(&other).ok();
        let saved = store.load(SETTINGS_KEY);
        if other.exists() {
            std::fs::remove_file(&other).unwrap();
        }
        std::fs::remove_file(store.path_for(SETTINGS_KEY)).unwrap();
        std::fs::remove_dir(store.dir).unwrap();
        assert_eq!(saved.as_deref(), Some("ours"));
        assert_eq!(original.as_deref(), Some("in progress"));
    }
}
