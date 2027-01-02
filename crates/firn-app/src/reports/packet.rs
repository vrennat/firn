//! One report as the receiver takes it: a line with what it is and how long
//! each part is, then the parts. See `reports/README.md` in firn-pair.
use std::io::Write as _;

pub(super) const MOST: usize = 8 << 20;
const METRICS: usize = 64 << 10;
const NOTE: usize = 4096;
const LOG: usize = 256 << 10;
const TAPE: usize = 5 << 20;
const PICTURE: usize = 2 << 20;

/// What goes with a feedback note. Empty where there is nothing.
#[derive(Default)]
pub(crate) struct Note {
    pub(crate) text: String,
    pub(crate) log: String,
    pub(crate) tape: String,
    pub(crate) picture: Vec<u8>,
}

/// The build a report names, or none for one that no package was made of.
pub(crate) fn build() -> Option<&'static str> {
    let id = option_env!("FIRN_COMMIT")?;
    let known = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (id.len() >= 8 && id.bytes().all(known)).then(|| &id[..id.len().min(12)])
}

fn platform() -> &'static str {
    match std::env::consts::OS {
        os @ ("macos" | "windows") => os,
        _ => "linux",
    }
}

/// Text without control characters or marks that turn the reading direction.
fn plain(text: &str) -> String {
    let odd = |c: char| {
        c.is_control() && c != '\n' && c != '\t'
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let mut plain: String = text.chars().filter(|&c| !odd(c)).collect();
    let mut end = plain.len().min(NOTE);
    while !plain.is_char_boundary(end) {
        end -= 1;
    }
    plain.truncate(end);
    plain
}

fn gzip(text: &str) -> Vec<u8> {
    let mut out = flate2::GzBuilder::new().write(Vec::new(), flate2::Compression::default());
    // Writing to memory cannot fail.
    let _ = out.write_all(text.as_bytes());
    out.finish().unwrap_or_default()
}

/// The bytes to send, or none if they would be refused. A part of a note
/// that is too long is left out rather than cut.
pub(crate) fn pack(
    build: &str,
    receipt: &str,
    metrics: &str,
    note: Option<&Note>,
) -> Option<Vec<u8>> {
    if metrics.len() > METRICS || receipt.len() != 32 {
        return None;
    }
    let mut parts = [metrics.as_bytes().to_vec(), vec![], vec![], vec![], vec![]];
    if let Some(note) = note {
        parts[1] = plain(note.text.trim()).into_bytes();
        parts[2] = note.log.as_bytes().to_vec();
        if !note.tape.is_empty() {
            parts[3] = gzip(&note.tape);
        }
        parts[4].clone_from(&note.picture);
        for (part, most) in parts[2..].iter_mut().zip([LOG, TAPE, PICTURE]) {
            if part.len() > most {
                part.clear();
            }
        }
        if parts[1].is_empty() && parts[4].is_empty() {
            return None;
        }
    }
    let kind = if note.is_some() { "note" } else { "stats" };
    let lengths = parts
        .each_ref()
        .map(|part| part.len().to_string())
        .join(" ");
    let version = crate::version::release();
    let mut out = format!(
        "FIRN1 {kind} {version} {build} {} {receipt} {lengths}\n",
        platform()
    )
    .into_bytes();
    parts.iter().for_each(|part| out.extend_from_slice(part));
    (out.len() <= MOST).then_some(out)
}

/// The receipt that a packed report asks for.
pub(super) fn receipt(body: &[u8]) -> Option<&str> {
    let line = body.split(|&b| b == b'\n').next()?;
    let receipt = std::str::from_utf8(line).ok()?.split(' ').nth(5)?;
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (receipt.len() == 32 && receipt.bytes().all(hex)).then_some(receipt)
}

#[cfg(test)]
#[path = "packet_tests.rs"]
mod tests;
