//! What a browser refuses in a shader and the driver of this machine does not.

/// Operators between two brackets, commas or signs of assignment.
#[derive(Default)]
struct Row {
    /// `&&`, `||` and comparisons.
    outer: Vec<&'static str>,
    /// Those that bind tighter, since the last of the outer ones.
    inner: Vec<&'static str>,
}

impl Row {
    /// Whether WGSL takes `op` after the others without brackets.
    fn takes(&mut self, op: &'static str) -> bool {
        let is_bit = |op: &str| matches!(op, "&" | "|" | "^");
        let bits = self.inner.iter().any(|o| is_bit(o));
        match op {
            "&&" | "||" | "==" => {
                let other = if op == "&&" { "||" } else { "&&" };
                self.inner.clear();
                self.outer.push(op);
                !bits && (op == "==" || !self.outer.contains(&other))
            }
            _ => {
                let fine = match op {
                    "<<" => self.inner.is_empty(),
                    _ if is_bit(op) => self.outer.is_empty() && self.inner.iter().all(|o| *o == op),
                    _ => !bits && !self.inner.contains(&"<<"),
                };
                self.inner.push(op);
                fine
            }
        }
    }
}

/// Lines with operators that WGSL wants brackets between.
fn unclear(source: &str) -> Vec<&str> {
    // Those of one kind stand under the first. With spaces, as `<` and `>` also hold types.
    let kinds: [(&str, &[&str]); 9] = [
        ("&&", &["&&"]),
        ("||", &["||"]),
        ("==", &["==", "!=", "<=", ">=", " < ", " > "]),
        ("<<", &[" << ", " >> "]),
        ("&", &["&"]),
        ("|", &["|"]),
        ("^", &["^"]),
        ("+", &["+", "-", "*", "/", "%"]),
        ("", &["=", ",", ";", ":"]),
    ];
    let mut rows = vec![Row::default()];
    let mut found = vec![];
    // Before a value `-`, `*` and `&` stand for something else.
    let mut value = false;
    for line in source.lines() {
        let code = line.split("//").next().unwrap();
        let mut i = 0;
        while i < code.len() {
            let rest = &code[i..];
            let first = rest.as_bytes()[0];
            let row = rows.last_mut().unwrap();
            let op = (kinds.iter())
                .find_map(|(kind, ops)| Some((*kind, ops.iter().find(|o| rest.starts_with(**o))?)));
            i += op.map_or(1, |(_, text)| text.len());
            match (first, op) {
                (b'(' | b'[' | b'{', _) => {
                    if first == b'{' {
                        *row = Row::default();
                    }
                    rows.push(Row::default());
                    value = false;
                }
                (b')' | b']' | b'}', _) => {
                    rows.pop();
                    if first == b'}' {
                        *rows.last_mut().unwrap() = Row::default();
                    }
                    value = first != b'}';
                }
                (_, Some((kind, _))) => {
                    if kind.is_empty() || code[i..].starts_with('=') {
                        *row = Row::default();
                    } else if value && !row.takes(kind) {
                        found.push(line.trim());
                    }
                    value = false;
                }
                _ if first.is_ascii_whitespace() => {}
                _ => value = true,
            }
        }
    }
    assert_eq!(rows.len(), 1);
    found.dedup();
    found
}

#[test]
fn a_browser_finds_brackets_where_it_wants_them() {
    for fine in [
        "if a && b { c(); } if c || !d { return -x * y + z; }",
        "let v: array<vec2<f32>> = f(&g, -h, *p) & 3u;",
        "h ^= (h >> 15u) * 7u; let e = a < b && c + d == e << 2u;",
        "return (a && b) || (c & 1u) == 0u;",
    ] {
        assert_eq!(unclear(fine), [""; 0]);
    }
    for bad in [
        "if !(a && b || c && d) {}",
        "var h = x * 3u ^ y;",
        "let k = a ^ y * 3u;",
        "let k = a & 1u == 0u;",
        "let k = 0u == a & 1u;",
        "let k = a & b | c;",
        "let k = a + b << 2u;",
    ] {
        assert_eq!(unclear(bad), [bad]);
    }
    // Cargo runs tests in the crate root. Packaged test builds must not
    // embed or depend on an absolute build-machine source directory.
    let files = ["src", "src/render"].map(|dir| std::fs::read_dir(dir).unwrap());
    let mut shaders = 0;
    for file in files.into_iter().flatten().map(|f| f.unwrap().path()) {
        if file.extension().is_some_and(|e| e == "wgsl") {
            shaders += 1;
            let source = std::fs::read_to_string(&file).unwrap();
            assert_eq!(unclear(&source), [""; 0], "{}", file.display());
        }
    }
    assert!(shaders > 15);
}
