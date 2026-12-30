//! Screenshots and session logs use the same release number as all three packages.
use std::sync::LazyLock;

pub fn release() -> &'static str {
    let plist = include_str!("../../../packaging/macos/Info.plist");
    plist
        .split_once("<key>CFBundleShortVersionString</key>")
        .and_then(|(_, rest)| rest.trim_start().strip_prefix("<string>"))
        .and_then(|v| v.split_once("</string>"))
        .map_or("unknown", |(v, _)| v)
}

/// Cargo builds without a package stamp must not look like a specific release build.
fn label(commit: Option<&str>, preview: bool) -> String {
    let id = commit
        .filter(|s| (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or("dev", |s| &s[..s.len().min(8)]);
    let channel = if preview { "Preview " } else { "" };
    format!("{channel}v{} · {id}", release())
}

pub static SCREEN_LABEL: LazyLock<String> = LazyLock::new(|| {
    label(
        option_env!("FIRN_COMMIT"),
        option_env!("FIRN_PREVIEW") == Some("1"),
    )
});

#[test]
fn packaged_version_has_three_numbers() {
    assert_eq!(release(), env!("CARGO_PKG_VERSION"));
    let parts: Vec<_> = release().split('.').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|s| s.parse::<u32>().is_ok()));
}

#[test]
fn screenshot_labels_distinguish_builds_of_the_same_release() {
    let version = release();
    assert_eq!(
        label(Some("1234abcd"), true),
        format!("Preview v{version} · 1234abcd")
    );
    assert_eq!(
        label(Some("bc590e3"), false),
        format!("v{version} · bc590e3")
    );
    assert_eq!(
        label(Some("1234abcd5678"), false),
        format!("v{version} · 1234abcd")
    );
    assert_eq!(label(None, false), format!("v{version} · dev"));
    assert_eq!(label(Some("no stamp"), false), label(None, false));
}
