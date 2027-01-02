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

/// What a build without a package stamp calls itself. It must not look like a
/// specific release.
const UNSTAMPED: &str = "dev";

/// The start of a commit, or the name for none.
fn id(commit: Option<&str>) -> &str {
    commit
        .filter(|s| (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or(UNSTAMPED, |s| &s[..s.len().min(8)])
}

/// The commit this build was made from, as it is written into recordings.
#[cfg(not(target_arch = "wasm32"))]
pub fn build() -> &'static str {
    id(option_env!("FIRN_COMMIT"))
}

/// Whether a build could have this name.
#[cfg(not(target_arch = "wasm32"))]
pub fn is_build(name: &str) -> bool {
    name == UNSTAMPED || id(Some(name)) == name
}

/// What to tell somebody about a recording of another build. Every recording is
/// skied with the physics and the mountain of this one.
#[cfg(not(target_arch = "wasm32"))]
pub fn recorded_by(other: Option<&str>) -> Option<String> {
    let this = build();
    let by = match other {
        Some(name) if name == this => return None,
        Some(name) if is_build(name) => format!("build {name}"),
        _ => "a build that left no name".into(),
    };
    Some(format!(
        "Recorded by {by}. This is {this}, so it may go differently."
    ))
}

/// Our own builds and the public nightly carry the number of a release. This
/// mark keeps them from being taken for it.
const OWN: &str = if cfg!(feature = "private-tuning") {
    " dev"
} else if option_env!("FIRN_NIGHTLY").is_some() {
    " nightly"
} else {
    ""
};

fn label(commit: Option<&str>) -> String {
    format!("v{}{OWN} · {}", release(), id(commit))
}

pub static SCREEN_LABEL: LazyLock<String> = LazyLock::new(|| label(option_env!("FIRN_COMMIT")));

#[test]
fn packaged_version_has_three_numbers() {
    assert_eq!(release(), env!("CARGO_PKG_VERSION"));
    let parts: Vec<_> = release().split('.').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|s| s.parse::<u32>().is_ok()));
}

#[test]
fn screenshot_labels_distinguish_builds_of_the_same_release() {
    let version = format!("{}{OWN}", release());
    assert_eq!(label(Some("bc590e3")), format!("v{version} · bc590e3"));
    assert_eq!(
        label(Some("1234abcd5678")),
        format!("v{version} · 1234abcd")
    );
    assert_eq!(label(None), format!("v{version} · dev"));
    assert_eq!(label(Some("no stamp")), label(None));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_recording_of_another_build_is_announced() {
    assert_eq!(recorded_by(Some(build())), None);
    let other = recorded_by(Some("0badcafe")).unwrap();
    assert!(other.starts_with("Recorded by build 0badcafe. This is "));
    for unknown in [None, Some("no stamp")] {
        let note = recorded_by(unknown).unwrap();
        assert!(note.contains("left no name"), "{note}");
    }
}
