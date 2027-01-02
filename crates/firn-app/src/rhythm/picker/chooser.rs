//! Keep native UI on the window thread and outside the egui pass.
use std::path::PathBuf;

const UNAVAILABLE: &str = "Couldn’t open the file picker. Drop a track here instead.";
/// Nothing when the player cancels.
type Selection = Result<Vec<PathBuf>, &'static str>;

#[cfg(target_os = "macos")]
pub(super) fn choose() -> Selection {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseCancel, NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSArray, NSString};

    let panel = NSOpenPanel::openPanel(MainThreadMarker::new().ok_or(UNAVAILABLE)?);
    panel.setCanChooseDirectories(false);
    panel.setCanChooseFiles(true);
    panel.setAllowsMultipleSelection(true);
    panel.setMessage(Some(&NSString::from_str("Choose tracks for Afterglow")));
    let types = ["mp3", "m4a", "wav"].map(NSString::from_str);
    // The extension filter also works before macOS 11 and avoids linking
    // another framework solely to convert extensions to UTTypes.
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
    let answer = panel.runModal();
    if answer == NSModalResponseCancel {
        return Ok(vec![]);
    }
    if answer != NSModalResponseOK {
        return Err(UNAVAILABLE);
    }
    let files = panel.URLs();
    let files = files.iter().map(|url| url.to_file_path());
    files.collect::<Option<_>>().ok_or(UNAVAILABLE)
}

#[cfg(windows)]
pub(super) fn choose() -> Selection {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_FILEMUSTEXIST,
        OFN_NOCHANGEDIR, OFN_NONETWORKBUTTON, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let filter: Vec<_> = "Afterglow tracks\0*.mp3;*.m4a;*.wav\0\0"
        .encode_utf16()
        .collect();
    let mut file = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_NONETWORKBUTTON,
        ..Default::default()
    };
    // SAFETY: The double-NUL filter and writable UTF-16 buffer of nMaxFile
    // units outlive the synchronous dialog. No callback or hook is installed.
    unsafe {
        if GetOpenFileNameW(&mut dialog) == 0 {
            return if CommDlgExtendedError() == 0 {
                Ok(vec![])
            } else {
                Err(UNAVAILABLE)
            };
        }
    }
    let len = file.iter().position(|&c| c == 0).ok_or(UNAVAILABLE)?;
    Ok(vec![OsString::from_wide(&file[..len]).into()])
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn choose() -> Selection {
    use std::{
        ffi::OsString,
        os::unix::ffi::OsStringExt,
        process::{Command, Stdio},
    };

    // Use a desktop dialog when present. No shell or user-supplied arguments.
    let output = Command::new("/usr/bin/zenity")
        .args([
            "--file-selection",
            "--title=Choose a track for Afterglow",
            "--file-filter=Tracks | *.mp3 *.wav *.MP3 *.WAV",
        ])
        .stderr(Stdio::null())
        .output()
        .or_else(|_| {
            Command::new("/usr/bin/kdialog")
                .args(["--getopenfilename", ".", "*.mp3 *.wav|Tracks"])
                .stderr(Stdio::null())
                .output()
        })
        .map_err(|_| UNAVAILABLE)?;
    if output.status.code() == Some(1) {
        return Ok(vec![]);
    }
    let bytes = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    let file = PathBuf::from(OsString::from_vec(bytes.into()));
    if output.status.success() && file.is_absolute() {
        Ok(vec![file])
    } else {
        Err(UNAVAILABLE)
    }
}
