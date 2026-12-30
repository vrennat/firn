//! Hold the checked cache directory for all operations. Never follow links,
//! truncate an existing entry, rename over it, or remove a player's files.
use super::super::{Cancel, plain, read};
use std::{
    fs::File,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub(super) struct Cache {
    #[cfg(unix)]
    directory: File,
    #[cfg(windows)]
    directory: PathBuf,
    #[cfg(windows)]
    _parents: Vec<File>,
}

impl Cache {
    pub(super) fn platform() -> Option<Self> {
        let user = |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let path = if cfg!(target_os = "macos") {
            user("HOME")?.join("Library/Caches/local.firn.ski")
        } else if cfg!(windows) {
            user("LOCALAPPDATA")?.join("Firn/cache")
        } else {
            user("XDG_CACHE_HOME")
                .or_else(|| Some(user("HOME")?.join(".cache")))?
                .join("firn")
        };
        Self::open(&path.join("soundtrack"))
    }

    pub(super) fn open(path: &Path) -> Option<Self> {
        if !path.is_absolute()
            || path.as_os_str().as_encoded_bytes().starts_with(b"//")
            || path.components().any(|c| matches!(c, Component::ParentDir))
        {
            return None;
        }
        Self::walk(path)
    }

    // Enforce a single content-addressed component even if future callers
    // supply something other than a catalog entry.
    fn file(&self, name: &str, create: bool) -> Option<File> {
        let stem = name.strip_suffix(".mp3")?;
        let hash = stem.strip_suffix(".1").unwrap_or(stem);
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        self.open_file(name, create)
    }

    pub(super) fn load(&self, name: &str, size: usize, cancel: &Cancel) -> Option<Vec<u8>> {
        let mut file = self.file(name, false)?;
        let meta = file.metadata().ok()?;
        if !plain(&meta) || !meta.is_file() || meta.len() != size as u64 {
            return None;
        }
        read(&mut file, size as u64, cancel)
    }

    pub(super) fn save(&self, name: &str, bytes: &[u8]) -> Option<()> {
        self.file(name, true)?.write_all(bytes).ok()
    }
}

#[cfg(unix)]
impl Cache {
    fn walk(path: &Path) -> Option<Self> {
        use rustix::fs::{Mode, OFlags, mkdirat, open, openat};
        use rustix::io::Errno;
        let flags = OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY;
        let mut parent = open("/", flags, Mode::empty()).ok()?;
        for component in path.components() {
            let Component::Normal(name) = component else {
                continue;
            };
            parent = match openat(&parent, name, flags, Mode::empty()) {
                Err(Errno::NOENT) => {
                    match mkdirat(&parent, name, Mode::RWXU) {
                        Ok(()) | Err(Errno::EXIST) => {}
                        _ => return None,
                    }
                    openat(&parent, name, flags, Mode::empty()).ok()?
                }
                other => other.ok()?,
            };
        }
        Some(Self {
            directory: parent.into(),
        })
    }

    fn open_file(&self, name: &str, create: bool) -> Option<File> {
        use rustix::fs::{AtFlags, FileType, Mode, OFlags, openat, statat};
        let access = if create {
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY
        } else {
            let stat = statat(&self.directory, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
            if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
                return None;
            }
            OFlags::RDONLY
        };
        let flags = access | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        openat(&self.directory, name, flags, Mode::RUSR | Mode::WUSR)
            .ok()
            .map(File::from)
    }
}

#[cfg(windows)]
impl Cache {
    fn walk(path: &Path) -> Option<Self> {
        use std::{fs, os::windows::fs::OpenOptionsExt, path::Prefix};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
            FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        };
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        {
            return None;
        }
        let mut directory = PathBuf::new();
        let mut parents = Vec::new();
        for component in path.components() {
            directory.push(component);
            let Component::Normal(name) = component else {
                continue;
            };
            if name.to_str()?.contains(':') || name.to_str()?.ends_with([' ', '.']) {
                return None;
            }
            // An attributes-only handle does not participate in Windows share
            // checks. Open for listing so denying delete pins each directory.
            let open = || {
                File::options()
                    .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
                    .share_mode(FILE_SHARE_READ)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&directory)
            };
            let handle = match open() {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&directory).ok()?;
                    open().ok()?
                }
                other => other.ok()?,
            };
            let meta = handle.metadata().ok()?;
            if !plain(&meta) || !meta.is_dir() {
                return None;
            }
            parents.push(handle);
        }
        Some(Self {
            directory,
            _parents: parents,
        })
    }

    fn open_file(&self, name: &str, create: bool) -> Option<File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        File::options()
            .create_new(create)
            .write(create)
            .read(!create)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.directory.join(name))
            .ok()
    }
}
