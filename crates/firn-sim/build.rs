//! Makes `data/skier.ron` the `Default` of `SkierTuning`. The simulation has no
//! RON parser, and written as Rust a missing or misspelt number stops the build.
use std::{env, fs, path::Path};

fn main() {
    let file = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../data/skier.ron");
    println!("cargo:rerun-if-changed={}", file.display());
    let ron = fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("skier.rs");
    fs::write(out, rust(&ron)).unwrap();
}

/// The two differ only in brackets here: `Name(a: 1.0)` is a struct, `(1.0, 2.0)` an array.
fn rust(ron: &str) -> String {
    let mut out = String::new();
    let mut open = Vec::new();
    for line in ron.lines() {
        let code = line.split("//").next().unwrap_or_default();
        for c in code.chars() {
            match c {
                '(' => {
                    let named = out.ends_with(|c: char| c.is_ascii_alphanumeric());
                    let (start, end) = if named { (" {", '}') } else { ("[", ']') };
                    out.push_str(start);
                    open.push(end);
                }
                ')' => out.push(
                    open.pop()
                        .expect("data/skier.ron closes a bracket too many"),
                ),
                c => out.push(c),
            }
        }
        out.push('\n');
    }
    assert!(open.is_empty(), "data/skier.ron leaves a bracket open");
    out
}
