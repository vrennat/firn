//! No incomplete movies in the photo gallery. A finished file still belongs
//! to its worker until the game accepts the result (the player may cancel).
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn gallery() -> Result<PathBuf, String> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("Pictures folder unavailable")?;
    #[cfg(windows)]
    if !matches!(home.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
    {
        return Err("Choose a local Pictures folder".into());
    }
    let pictures = home.join("Pictures");
    directory(&pictures).map_err(|_| "Can’t open a local Pictures folder")?;
    Ok(pictures.join("Firn"))
}

/// No shell, arbitrary URL or path taken from a label. Only reveal the file
/// the encoder successfully published, on an explicit click.
pub(crate) fn reveal(path: &Path) -> io::Result<()> {
    use std::process::{Command, Stdio};
    if !path.is_absolute() || !path.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    #[cfg(target_os = "macos")]
    let mut show = Command::new("/usr/bin/open");
    #[cfg(target_os = "macos")]
    show.arg("-R").arg(path);
    #[cfg(windows)]
    let mut show = {
        let win = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|root| root.is_absolute())
            .ok_or(io::ErrorKind::NotFound)?;
        let mut cmd = Command::new(win.join("explorer.exe"));
        cmd.arg("/select,").arg(path);
        cmd
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut show = Command::new("/usr/bin/xdg-open");
    #[cfg(not(any(windows, target_os = "macos")))]
    show.arg(path.parent().ok_or(io::ErrorKind::NotFound)?);
    let mut child = show
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// A redirected gallery could put private footage outside the user's folder.
// Verify each newly selected directory before creating anything beneath it.
fn directory(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => (),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => (),
        Err(err) => return Err(err),
    }
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    if !meta.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

pub(super) struct Movie {
    staging: PathBuf,
    pub path: PathBuf,
    stamp: u128,
}

impl Movie {
    pub fn new(folder: &Path) -> Result<Self, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "Check the system clock")?
            .as_millis();
        Self::stage(folder, stamp).map_err(|_| "Can’t write to Pictures/Firn".into())
    }

    fn stage(folder: &Path, stamp: u128) -> io::Result<Self> {
        directory(folder)?;
        let dir = &mut fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        for n in 0..1000 {
            let staging = folder.join(format!(".clip-{stamp}-{n}"));
            match dir.create(&staging) {
                Ok(()) => {
                    return Ok(Self {
                        path: staging.join("movie.mp4"),
                        staging,
                        stamp,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// Link a complete file in the same directory tree, never replacing
    /// an older clip, even when two instances finish in the same millisecond.
    pub fn publish(self) -> Result<String, String> {
        let folder = self.staging.parent().unwrap();
        if !self
            .path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0)
        {
            return Err("The encoder produced no video".into());
        }
        for n in 0..1000 {
            let suffix = if n == 0 {
                String::new()
            } else {
                format!("-{n}")
            };
            let name = format!("Firn-clip-{}{suffix}.mp4", self.stamp);
            let path = folder.join(&name);
            match fs::hard_link(&self.path, &path) {
                Ok(()) => return Ok(name),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err("Can’t save the finished clip in Pictures/Firn".into()),
            }
        }
        Err("No free clip filename".into())
    }
}

impl Drop for Movie {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.staging);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canceled_and_concurrent_exports_do_not_touch_existing_clips() {
        let folder = std::env::temp_dir().join(format!("firn-clips-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let old = folder.join("Firn-clip-5.mp4");
        fs::write(&old, b"mine").unwrap();
        let scratch = Movie::stage(&folder, 5).unwrap();
        fs::write(&scratch.path, b"partial").unwrap();
        let working = scratch.staging.clone();
        drop(scratch);
        assert!(!working.exists());
        let save = |data: &[u8]| {
            let m = Movie::stage(&folder, 5).unwrap();
            fs::write(&m.path, data).unwrap();
            m.publish().unwrap()
        };
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| save(b"alpha"));
            let b = s.spawn(|| save(b"beta"));
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_ne!(a, b);
        assert_eq!(fs::read(folder.join(a)).unwrap(), b"alpha");
        assert_eq!(fs::read(folder.join(b)).unwrap(), b"beta");
        assert_eq!(fs::read(&old).unwrap(), b"mine");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        fs::remove_dir_all(folder).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn a_redirected_gallery_does_not_write_through_the_link() {
        let base = std::env::temp_dir().join(format!("firn-gallery-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let other = base.join("other");
        fs::create_dir(&other).unwrap();
        let gallery = base.join("Firn");
        std::os::unix::fs::symlink(&other, &gallery).unwrap();
        let refused = Movie::stage(&gallery, 23).is_err();
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        fs::remove_file(gallery).unwrap();
        fs::remove_dir(other).unwrap();
        fs::remove_dir(base).unwrap();
        assert!(refused, "the writer followed a redirected gallery");
    }
}
