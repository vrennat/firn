use super::*;
use std::io::Read as _;

const RECEIPT: &str = "0123456789abcdef0123456789abcdef";

fn parts(body: &[u8]) -> (Vec<String>, Vec<Vec<u8>>) {
    let end = body.iter().position(|&b| b == b'\n').unwrap();
    let head: Vec<_> = std::str::from_utf8(&body[..end])
        .unwrap()
        .split(' ')
        .map(str::to_owned)
        .collect();
    let mut rest = &body[end + 1..];
    let parts = head[6..]
        .iter()
        .map(|n| {
            let (part, left) = rest.split_at(n.parse().unwrap());
            rest = left;
            part.to_vec()
        })
        .collect();
    assert!(rest.is_empty());
    (head, parts)
}

#[test]
fn statistics_carry_numbers_alone() {
    let body = pack("fab12345", RECEIPT, "0 time 1\n", None).unwrap();
    assert_eq!(receipt(&body), Some(RECEIPT));
    let (head, parts) = parts(&body);
    assert_eq!(head[..2], ["FIRN1", "stats"]);
    assert_eq!(head[3], "fab12345");
    assert_eq!(parts[0], b"0 time 1\n");
    assert!(parts[1..].iter().all(Vec::is_empty));
}

#[test]
fn a_note_keeps_its_parts_and_drops_one_that_is_too_long() {
    let mut note = Note {
        text: " Crest\u{202e} é\u{7} \n".into(),
        log: "1 fault 1 2\n".into(),
        tape: "1,0.1,1*0\n".repeat(1000),
        picture: vec![7; 64],
    };
    let body = pack("fab12345", RECEIPT, "0 time 1\n", Some(&note)).unwrap();
    let (head, found) = parts(&body);
    assert_eq!(head[1], "note");
    assert_eq!(found[1], "Crest é".as_bytes());
    assert_eq!(found[2], note.log.as_bytes());
    assert!(found[3].starts_with(&[31, 139, 8, 0]) && found[3].len() < note.tape.len());
    let mut tape = String::new();
    let mut gz = flate2::read::GzDecoder::new(found[3].as_slice());
    gz.read_to_string(&mut tape).unwrap();
    assert_eq!(tape, note.tape);
    assert_eq!(found[4], note.picture);

    note.picture = vec![7; PICTURE + 1];
    note.text = "é".repeat(NOTE);
    let (_, found) = parts(&pack("fab12345", RECEIPT, "", Some(&note)).unwrap());
    assert!(found[4].is_empty());
    assert_eq!(found[1].len(), NOTE);
    note.text = "\u{7}".into();
    assert!(pack("fab12345", RECEIPT, "", Some(&note)).is_none());
}
