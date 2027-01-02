//! Takes names the game knows out of a note before it is sent. What else a
//! player types goes as it is, and the question says so.

const HIDDEN: &str = "[name]";

/// Replaces whole words that are one of `names`, in any case.
pub(super) fn hide<'a>(text: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let mut text: Vec<char> = text.chars().collect();
    let mut names: Vec<Vec<char>> = names
        .into_iter()
        .map(|name| name.trim().chars().collect())
        .filter(|name: &Vec<char>| name.len() > 1)
        .collect();
    // A longer name first, or its rest would stay.
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    for name in names {
        let mut at = 0;
        while at + name.len() <= text.len() {
            let end = at + name.len();
            let edge = |c: Option<&char>| c.is_none_or(|c| !c.is_alphanumeric());
            let same = (text[at..end].iter().zip(&name)).all(|(&a, &b)| lower(a) == lower(b));
            if same && edge(at.checked_sub(1).and_then(|i| text.get(i))) && edge(text.get(end)) {
                text.splice(at..end, HIDDEN.chars());
                at += HIDDEN.len();
            } else {
                at += 1;
            }
        }
    }
    text.into_iter().collect()
}

/// The names of the account and the computer, as the system gives them.
pub(super) fn of_system() -> Vec<String> {
    ["USER", "USERNAME", "COMPUTERNAME"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .collect()
}

#[test]
fn known_names_go_and_other_words_stay() {
    let names = ["Jules", "DESKTOP-AB12CD3", "\u{c9}va Li", "Al", "x", " "];
    for (typed, sent) in [
        ("jules fell, JULES!", "[name] fell, [name]!"),
        (
            "host desktop-ab12cd3 and \u{e9}va li",
            "host [name] and [name]",
        ),
        ("also all of Al's x", "also all of [name]'s x"),
        ("", ""),
    ] {
        assert_eq!(hide(typed, names), sent);
    }
}
