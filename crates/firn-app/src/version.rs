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
fn label(commit: Option<&str>) -> String {
    let id = commit
        .filter(|s| (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or("dev", |s| &s[..s.len().min(8)]);
    format!("v{} · {id}", release())
}

pub static SCREEN_LABEL: LazyLock<String> = LazyLock::new(|| label(option_env!("FIRN_COMMIT")));

#[test]
fn packaged_version_has_three_numbers() {
    let parts: Vec<_> = release().split('.').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|s| s.parse::<u32>().is_ok()));
}

#[test]
fn screenshot_labels_distinguish_builds_of_the_same_release() {
    let version = release();
    assert_eq!(label(Some("bc590e3")), format!("v{version} · bc590e3"));
    assert_eq!(
        label(Some("1234abcd5678")),
        format!("v{version} · 1234abcd")
    );
    assert_eq!(label(None), format!("v{version} · dev"));
    assert_eq!(label(Some("no stamp")), label(None));
}
