//! Count source annotations even for tests absent from this host or feature set.
//! The desktop counts project the app library with rhythm enabled. The workspace
//! also has a separate firn-sim benchmark. No test binaries are built or run.
use std::{fs, path::Path};

const MAC: u8 = 1;
const WINDOWS: u8 = 2;
const LINUX: u8 = 4;
const ALL: u8 = MAC | WINDOWS | LINUX;
// Source, then desktop app libraries with rhythm. Lower these as tests graduate.
const LIMITS: [usize; 4] = [63, 61, 62, 59];

#[derive(Default)]
struct Inventory {
    rows: Vec<String>,
    app: [usize; 3],
}

pub fn run(detail: bool) -> Result<(), String> {
    let mut tests = Inventory::default();
    for dir in ["crates", "xtask"] {
        tests.visit(Path::new(dir))?;
    }
    tests.rows.sort_unstable();
    if detail {
        for row in &tests.rows {
            println!("{row}");
        }
    }
    println!("{}", tests.check()?);
    Ok(())
}

impl Inventory {
    fn visit(&mut self, dir: &Path) -> Result<(), String> {
        let error = |e| format!("{}: {e}", dir.display());
        let mut files = fs::read_dir(dir)
            .map_err(error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error)?;
        files.sort_by_key(|f| f.file_name());
        for file in files {
            let path = file.path();
            if file.file_type().map_err(error)?.is_dir() {
                self.visit(&path)?;
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.to_string_lossy().replace('\\', "/");
                let text = fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
                self.scan(&name, &text)
                    .map_err(|e| format!("{name}: {e}"))?;
            }
        }
        Ok(())
    }

    // Read the literal attributes used by this workspace. Keep adjacent attributes
    // together across whitespace and handle either order of test and ignore.
    fn scan(&mut self, file: &str, mut text: &str) -> Result<(), String> {
        if !text.contains("ignore") {
            return Ok(());
        }
        let mut group = Vec::new();
        while let Some((prefix, rest)) = text.split_once('#') {
            text = rest;
            let line = prefix.rsplit('\n').next().unwrap();
            if line.contains("//") || line.contains('"') {
                text = rest.split_once('\n').map_or("", |(_, tail)| tail);
                continue;
            }
            let Some((attr, tail)) = text
                .trim_start()
                .strip_prefix('[')
                .and_then(|s| s.split_once(']'))
            else {
                continue;
            };
            text = tail.trim_start();
            let attr = attr.trim().trim_start_matches("r#");
            if let Some(args) = attr.strip_prefix("cfg_attr")
                && let Some((predicate, reason)) = args.split_once("ignore")
            {
                let predicate = predicate
                    .trim()
                    .strip_prefix('(')
                    .and_then(|p| p.trim_end().strip_suffix(','))
                    .ok_or("unknown conditional ignore")?;
                group.push(format!("cfg({predicate})"));
                group.push(format!(
                    "ignore{}",
                    reason
                        .strip_suffix(')')
                        .ok_or("unclosed conditional ignore")?
                ));
            } else {
                group.push(attr.to_owned());
            }
            if text.starts_with('#') {
                continue;
            }
            for ignore in group.iter().filter_map(|a| a.strip_prefix("ignore")) {
                let name = text
                    .strip_prefix("fn ")
                    .and_then(|s| s.split_once('('))
                    .map(|(n, _)| n.trim())
                    .filter(|n| !n.is_empty() && !n.contains(char::is_whitespace))
                    .ok_or("cannot identify ignored test function")?;
                let reason = ignore
                    .trim_start()
                    .strip_prefix('=')
                    .and_then(|s| s.trim().strip_prefix('"'))
                    .and_then(|s| s.strip_suffix('"'))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("{name} needs an ignore reason"))?;
                let targets = platforms(file, &group)?;
                if file.starts_with("crates/firn-app/src/") {
                    for (count, platform) in self.app.iter_mut().zip([MAC, WINDOWS, LINUX]) {
                        *count += usize::from(targets & platform != 0);
                    }
                }
                self.rows.push(format!("{file}::{name} — {reason}"));
            }
            group.clear();
        }
        Ok(())
    }

    fn check(&self) -> Result<String, String> {
        let source = self.rows.len();
        let [mac, windows, linux] = self.app;
        let [total, m, w, l] = LIMITS;
        let summary = format!(
            "Ignored tests: {source}/{total} workspace source, firn-app with rhythm: macOS {mac}/{m}, Windows {windows}/{w}, Linux {linux}/{l}"
        );
        if source > total || mac > m || windows > w || linux > l {
            return Err(format!("{summary}. Ignored test budget exceeded."));
        }
        Ok(summary)
    }
}

// Mirror the platform module names and the cfg predicates on ignored tests.
// Unknown conditions need an explicit count instead of disappearing on this host.
fn platforms(file: &str, group: &[String]) -> Result<u8, String> {
    let mut targets = match file.rsplit('/').next() {
        Some("windows.rs") => WINDOWS,
        Some("macos.rs") => MAC,
        Some("linux.rs" | "ffmpeg.rs") => LINUX,
        _ => ALL,
    };
    for cfg in group.iter().filter(|a| a.starts_with("cfg")) {
        targets &= match cfg.split_whitespace().collect::<String>().as_str() {
            "cfg(windows)" | "cfg(target_os=\"windows\")" => WINDOWS,
            "cfg(target_os=\"macos\")" => MAC,
            "cfg(target_os=\"linux\")" => LINUX,
            "cfg(any(windows,target_os=\"macos\"))" | "cfg(any(target_os=\"macos\",windows))" => {
                MAC | WINDOWS
            }
            "cfg(not(target_arch=\"wasm32\"))" | "cfg(test)" | "cfg(feature=\"rhythm\")" => ALL,
            _ => return Err(format!("unsupported ignored-test condition {cfg}")),
        };
    }
    Ok(targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "crates/firn-app/src/example.rs";

    #[test]
    fn spaced_attributes_and_platforms() {
        let mut tests = Inventory::default();
        tests
            .scan(
                FILE,
                "// #[test] #[ignore] fn example() {}\nlet example = \"#[ignore]\";",
            )
            .unwrap();
        tests
            .scan(
                FILE,
                "#[cfg(windows)] # [ ignore = \"needs Media Foundation\" ] #[test] fn encoder() {}",
            )
            .unwrap();
        tests
            .scan(
                FILE,
                "#[test]\n#\n [ ignore\n = \"needs a WebGPU adapter\" ] fn render() {}",
            )
            .unwrap();
        tests.scan(FILE, "#[test] #[cfg_attr(target_os = \"macos\", ignore = \"needs Metal\")] fn still() {}").unwrap();
        assert_eq!(tests.app, [2, 2, 1]);
        assert_eq!(tests.rows.len(), 3);
        tests.check().unwrap();
    }

    #[test]
    fn bare_and_blank_reasons_fail() {
        for fixture in [
            "#[test] #[ignore] fn bare() {}",
            "#[test]\n# [ ignore ] fn spaced() {}",
            "#[test] #[ignore = \"  \"] fn blank() {}",
            "#[test] #[cfg_attr(windows, ignore)] fn conditional() {}",
        ] {
            assert!(Inventory::default().scan(FILE, fixture).is_err());
        }
    }

    #[test]
    fn a_platform_can_exceed_its_budget_before_the_workspace_does() {
        let mut tests = Inventory::default();
        tests.app[0] = LIMITS[1];
        tests.check().unwrap();
        tests
            .scan(FILE, "#[test] #[ignore = \"needs a device\"] fn extra() {}")
            .unwrap();
        assert!(tests.check().is_err());
    }

    #[test]
    fn an_extra_reasoned_ignore_fails_even_off_platform() {
        let mut tests = Inventory::default();
        tests.rows.resize(LIMITS[0], String::new());
        tests.check().unwrap();
        tests
            .scan(
                FILE,
                "#[cfg(windows)] #[test] # [ ignore = \"needs a device\" ] fn extra() {}",
            )
            .unwrap();
        assert!(tests.check().is_err());
    }
}
