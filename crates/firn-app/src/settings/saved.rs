//! The text of the saved settings: one flat list of keys, whichever part of the game owns
//! them. Every version of the game on a computer reads and writes the same file, so a key
//! keeps its name and its place.

use std::collections::BTreeMap;

use serde::{Serialize, de::DeserializeOwned};

/// The keys that belong to `T`, if they are all in order.
pub(super) fn read<T: DeserializeOwned>(src: &str) -> Option<T> {
    ron::from_str(src).ok()
}

/// The keys that belong to `T`, and the default for those that cannot be read.
pub(super) fn section<T: Serialize + DeserializeOwned + Default>(src: &str) -> T {
    read(src).unwrap_or_else(|| recover(src, None))
}

/// Goes through `src` key by key and keeps what `T` can read. `found` replaces a key.
pub(super) fn recover<T: Serialize + DeserializeOwned + Default>(
    src: &str,
    found: Option<(&str, String)>,
) -> T {
    let clean = uncomment(src);
    let Some(entries) = split_ron_struct_fields(&clean) else {
        return T::default();
    };
    // Damage in a key of another part is not the business of this one.
    let own = ron::to_string(&T::default()).unwrap_or_default();
    let own: Vec<_> = (split_ron_struct_fields(&own).into_iter().flatten())
        .map(|(key, _)| key)
        .collect();
    // Retain the last decodable occurrence of each key. Duplicate keys
    // would otherwise invalidate even the rebuilt, partially recovered RON.
    let mut kept = BTreeMap::new();
    for (key, raw) in entries.into_iter().filter(|(key, _)| own.contains(key)) {
        if read::<T>(&format!("({key}: {raw})")).is_some() {
            kept.insert(key, raw.to_owned());
        } else if let Some(parts) = split_ron_struct_fields(raw) {
            let parts: BTreeMap<_, _> = (parts.into_iter())
                .filter(|(k, v)| read::<T>(&format!("({key}: ({k}: {v}))")).is_some())
                .collect();
            if !parts.is_empty() {
                kept.insert(key, struct_of(&parts));
            }
        }
    }
    kept.extend(found);
    read(&struct_of(&kept)).unwrap_or_default()
}

/// Recovery compares literal field names. Let RON skip nested comments, even
/// when they contain commas or colons, without touching quoted player data.
fn uncomment(src: &str) -> std::borrow::Cow<'_, str> {
    if !src.contains('/') {
        return src.into();
    }
    let mut text = String::new();
    let mut quoted = false;
    let mut cut = 0;
    let mut i = 0;
    while let Some(&b) = src.as_bytes().get(i) {
        match b {
            b'"' => quoted = !quoted,
            b'\\' if quoted => i += 1,
            b'/' if !quoted => {
                let Ok(rest) = ron::de::Deserializer::from_str(&src[i..]) else {
                    break;
                };
                let end = src.len() - rest.remainder().len();
                if end > i {
                    text.push_str(&src[cut..i]);
                    text.push(' ');
                    cut = end;
                    i = end;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if cut == 0 {
        return src.into();
    }
    text.push_str(&src[cut..]);
    text.into()
}

fn struct_of<V: std::fmt::Display>(fields: &BTreeMap<&str, V>) -> String {
    let fields: Vec<_> = fields.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    format!("({})", fields.join(", "))
}

/// The lines of `part` without the brackets around them.
pub(super) fn keys(part: &impl Serialize) -> Result<String, String> {
    let pretty = ron::ser::PrettyConfig::new()
        .depth_limit(4)
        .separate_tuple_members(true);
    let text = ron::ser::to_string_pretty(part, pretty).map_err(|e| e.to_string())?;
    inner_keys(&text)
}

fn inner_keys(text: &str) -> Result<String, String> {
    let inner = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    Ok(inner
        .ok_or("settings are a list of keys")?
        .trim_matches(['\r', '\n'])
        .to_owned())
}

pub(super) fn join(parts: &[String]) -> Result<String, String> {
    Ok(format!("(\n{}\n)", parts.join("\n")))
}

/// Splits a RON struct literal `(a: 1, b: (c: 2))` into top-level `(key, value)`
/// slices while respecting nested delimiters, strings, and comments.
fn split_ron_struct_fields(src: &str) -> Option<Vec<(&str, &str)>> {
    let trimmed = src.trim();
    let start = trimmed.find('(')?;
    // An interrupted write may end between fields or midway through a value.
    let end = trimmed
        .rfind(')')
        .filter(|&i| trimmed[i + 1..].trim().is_empty())
        .unwrap_or(trimmed.len());
    if end <= start {
        return None;
    }
    let inner = &trimmed[start + 1..end];
    let bytes = inner.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(&inner[seg_start..i]);
                seg_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if seg_start < inner.len() {
        parts.push(&inner[seg_start..]);
    }
    let mut out = Vec::new();
    for part in parts {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((k, v)) = p.split_once(':') {
            let k = k.trim();
            let k = k.strip_prefix("r#").unwrap_or(k);
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                out.push((k, v));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_the_first_line_on_both_platforms() {
        for end in ["\r\n", "\n"] {
            let text = format!("({end}    schema_version: 1,{end}    ski: Park,{end})");
            let fields = inner_keys(&text).unwrap();
            assert_eq!(fields.lines().next(), Some("    schema_version: 1,"));
        }
    }

    #[test]
    fn recovery_leaves_comment_markers_in_strings() {
        let src = r#"(name: "quoted \" // /* ", /*, : */ schema_version: 19)"#;
        assert_eq!(
            uncomment(src),
            r#"(name: "quoted \" // /* ",  schema_version: 19)"#
        );
    }
}
