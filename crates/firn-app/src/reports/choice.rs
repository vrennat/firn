//! The player's choice, in a file of its own. Every copy of the game reads
//! it again before it keeps or sends anything, and no other setting is
//! saved along with it.
use super::local;
use std::{fs, io, path::Path};

const FILE: &str = "sharing.txt";

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Choice {
    /// Not answered, or what the file says makes no sense.
    #[default]
    Open,
    No,
    /// With a token made for this yes. Reports belong to one yes and never
    /// go out under another.
    Yes(String),
}

pub(super) fn read(root: &Path) -> Choice {
    let path = root.join(FILE);
    if local::local(&path, false).is_err() {
        return Choice::Open;
    }
    let text = fs::read_to_string(path).unwrap_or_default();
    match text.trim_end().split_once(' ') {
        Some(("yes", t)) if t.len() == 32 && t.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Choice::Yes(t.into())
        }
        None if text.trim_end() == "no" => Choice::No,
        _ => Choice::Open,
    }
}

/// The old answer goes first. If the new one cannot be written, there is
/// none, and nothing is shared.
pub(super) fn write(root: &Path, choice: &Choice) -> io::Result<()> {
    let path = root.join(FILE);
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let text = match choice {
        Choice::Open => return Ok(()),
        Choice::No => "no\n".to_owned(),
        Choice::Yes(token) => format!("yes {token}\n"),
    };
    local::write_new(&path, text.as_bytes())
}

#[test]
fn only_a_whole_yes_counts() {
    let root = std::env::temp_dir().join(format!("firn-choice-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    assert_eq!(read(&root), Choice::Open);
    let yes = Choice::Yes("0123456789abcdef".repeat(2));
    for choice in [&yes, &Choice::No, &yes, &Choice::Open] {
        write(&root, choice).unwrap();
        assert_eq!(read(&root), *choice);
    }
    for text in [
        "",
        "yes",
        "yes ",
        "yes 0123",
        "true",
        "yes 0123456789abcdef0123456789abcde",
    ] {
        fs::write(root.join(FILE), text).unwrap();
        assert_eq!(read(&root), Choice::Open, "{text:?}");
    }
    // Something is in the way that cannot be replaced.
    fs::remove_file(root.join(FILE)).unwrap();
    fs::create_dir(root.join(FILE)).unwrap();
    assert!(write(&root, &Choice::No).is_err());
    assert_eq!(read(&root), Choice::Open);
    fs::remove_dir_all(root).unwrap();
}
