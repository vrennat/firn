//! Browser bundle builder (`cargo xtask web`), local COOP/COEP static server
//! (`cargo xtask serve [port]`), and native determinism reference checksums
//! (`cargo xtask web --determinism [seconds]`).

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Recording, Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::{SkierMode, Snapshot};
use firn_sim::test_hill::{Lane, TestHill};
use firn_world::{Mountain, World, is_current};
use glam::DVec3;

pub fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("--determinism") => {
            let secs = args
                .get(1)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(65);
            let json = run_determinism_native(secs);
            println!("{json}");
            Ok(())
        }
        Some("--help" | "-h") => {
            println!("usage: cargo xtask web [--determinism [seconds]]");
            Ok(())
        }
        None => build_web_bundle(),
        Some(other) => Err(format!("unknown web option: {other}")),
    }
}

fn find_wasm_bindgen() -> Result<PathBuf, String> {
    let tool =
        PathBuf::from(".tools/bin").join(format!("wasm-bindgen{}", std::env::consts::EXE_SUFFIX));
    if tool.is_file() {
        Ok(tool)
    } else {
        Err(format!(
            "Missing {}. See the Browser section of README.md for the pinned CLI.",
            tool.display()
        ))
    }
}

fn ensure_world_cache(mountain: &Arc<Mountain>) -> Result<PathBuf, String> {
    let cache = PathBuf::from(format!("cache/{}.bin", mountain.id));
    if fs::read(&cache).is_ok_and(|bytes| is_current(mountain, &bytes)) {
        return Ok(cache);
    }
    println!("Generating {} at {}...", mountain.name, cache.display());
    let t0 = Instant::now();
    fs::create_dir_all("cache").map_err(|e| format!("create cache/: {e}"))?;
    let world = World::build(mountain)?;
    let bytes = world.to_bytes();
    let tmp = cache.with_extension("bin.tmp");
    fs::write(&tmp, &bytes).map_err(|e| format!("write world cache: {e}"))?;
    fs::rename(&tmp, &cache).map_err(|e| format!("rename world cache: {e}"))?;
    println!(
        "Generated {} ({:.2} MB) in {:.2} s",
        cache.display(),
        bytes.len() as f64 / (1024.0 * 1024.0),
        t0.elapsed().as_secs_f64()
    );
    Ok(cache)
}

fn gzip_file(src: &Path, dst: &Path) -> Result<u64, String> {
    let output = Command::new("gzip")
        .args(["-9", "-c"])
        .arg(src)
        .output()
        .map_err(|e| format!("gzip {}: {e}", src.display()))?;
    if !output.status.success() {
        return Err(format!(
            "gzip {} failed: {}",
            src.display(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    fs::write(dst, &output.stdout).map_err(|e| format!("write {}: {e}", dst.display()))?;
    Ok(output.stdout.len() as u64)
}

const WEB_MEDIA: [&str; 3] = ["loading.webp", "loading.mp4", "share.png"];

// Only the canonical and social tags need absolute URLs. Match complete lines
// so an asset or script on the same host still fails the offline bundle check.
const SHARE_TAGS: [&str; 4] = [
    r#"<link rel="canonical" href="https://firn.vrennat.com/" />"#,
    r#"<meta property="og:url" content="https://firn.vrennat.com/" />"#,
    r#"<meta property="og:image" content="https://firn.vrennat.com/share.png" />"#,
    r#"<meta name="twitter:image" content="https://firn.vrennat.com/share.png" />"#,
];

fn has_external_url(name: &str, text: &str) -> bool {
    text.lines().any(|line| {
        (line.contains("http://") || line.contains("https://"))
            && !(name == "index.html" && SHARE_TAGS.contains(&line.trim()))
    })
}

fn build_web_bundle() -> Result<(), String> {
    let started = Instant::now();
    let wasm_bindgen = find_wasm_bindgen()?;
    let home = firn_world::home();
    let cache = ensure_world_cache(home)?;

    crate::run(
        "cargo",
        &[
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "firn-app",
            "--lib",
        ],
    )?;

    let dist = Path::new("dist");
    let pkg = dist.join("pkg");
    fs::create_dir_all(&pkg).map_err(|e| format!("create dist/pkg: {e}"))?;

    let wasm_in = Path::new("target/wasm32-unknown-unknown/release/firn_app.wasm");
    if !wasm_in.exists() {
        return Err(format!("missing wasm artifact {}", wasm_in.display()));
    }

    crate::run(
        wasm_bindgen.to_str().ok_or("non-utf8 wasm-bindgen path")?,
        &[
            "--target",
            "web",
            "--no-typescript",
            "--out-dir",
            "dist/pkg",
            wasm_in.to_str().ok_or("non-utf8 wasm path")?,
        ],
    )?;

    // Copy static web shell files and verify zero CDN links.
    let web_files = [
        "index.html",
        "style.css",
        "main.js",
        "worker.js",
        "check.html",
    ];
    for name in web_files {
        let src = Path::new("web").join(name);
        let dst = dist.join(name);
        let text = fs::read_to_string(&src).map_err(|e| format!("read {}: {e}", src.display()))?;
        if has_external_url(name, &text) {
            return Err(format!(
                "external URL detected in {} — dist/ must have zero CDN dependencies",
                src.display()
            ));
        }
        let text = text.replace("%FIRST_WORLD%", &home.web_file());
        fs::write(&dst, text).map_err(|e| format!("write {}: {e}", dst.display()))?;
    }

    // Social crawlers fetch the card separately from the first visit.
    for name in WEB_MEDIA {
        fs::copy(Path::new("web").join(name), dist.join(name))
            .map_err(|e| format!("copy {name}: {e}"))?;
    }
    fs::copy("packaging/windows/Firn.ico", dist.join("favicon.ico"))
        .map_err(|e| format!("copy favicon.ico: {e}"))?;
    for name in ["LICENSE", "NOTICE.md", "assets/audio/SOURCES.md"] {
        let src = Path::new(name);
        let dst = dist.join(src.file_name().unwrap());
        fs::copy(src, &dst).map_err(|e| format!("copy {name}: {e}"))?;
    }

    // Names change with the contents. Clear stale versions before compressing.
    let worlds = dist.join("worlds");
    for stale in [&worlds, &dist.join("world.bin.gz"), &dist.join("world.bin")] {
        let _ = if stale.is_dir() {
            fs::remove_dir_all(stale)
        } else {
            fs::remove_file(stale)
        };
    }
    fs::create_dir_all(&worlds).map_err(|e| format!("create dist/worlds: {e}"))?;
    let name = format!("{}.gz", home.web_file());
    let world_gz_size = gzip_file(&cache, &worlds.join(name))?;
    let world_raw_size = fs::metadata(&cache).map_err(|e| e.to_string())?.len();

    let wasm_bg = pkg.join("firn_app_bg.wasm");
    let wasm_bg_gz = pkg.join("firn_app_bg.wasm.gz");
    let wasm_gz_size = gzip_file(&wasm_bg, &wasm_bg_gz)?;
    let wasm_raw_size = fs::metadata(&wasm_bg).map_err(|e| e.to_string())?.len();

    let glue_js = pkg.join("firn_app.js");
    let glue_js_gz = pkg.join("firn_app.js.gz");
    let glue_gz_size = gzip_file(&glue_js, &glue_js_gz)?;
    let glue_raw_size = fs::metadata(&glue_js).map_err(|e| e.to_string())?.len();

    println!(
        "\nFirn web bundle built into dist/ in {:.2} s:\n",
        started.elapsed().as_secs_f64()
    );
    println!("{:<28} {:>12} {:>12}", "asset", "raw", "gzip");
    println!("{}", "-".repeat(54));
    println!(
        "{:<28} {:>12} {:>12}",
        "pkg/firn_app_bg.wasm",
        fmt_bytes(wasm_raw_size),
        fmt_bytes(wasm_gz_size)
    );
    println!(
        "{:<28} {:>12} {:>12}",
        "pkg/firn_app.js",
        fmt_bytes(glue_raw_size),
        fmt_bytes(glue_gz_size)
    );
    println!(
        "{:<28} {:>12} {:>12}",
        format!("worlds/{}", home.id),
        fmt_bytes(world_raw_size),
        fmt_bytes(world_gz_size)
    );
    let mut shell_raw = 0u64;
    for name in web_files {
        let sz = fs::metadata(dist.join(name))
            .map_err(|e| e.to_string())?
            .len();
        shell_raw += sz;
        println!("{:<28} {:>12} {:>12}", name, fmt_bytes(sz), "-");
    }
    // The poster is always shown. Reduced motion and data saving skip the film.
    shell_raw += fs::metadata(dist.join("loading.webp"))
        .map_err(|e| e.to_string())?
        .len();
    let film = fs::metadata(dist.join("loading.mp4"))
        .map_err(|e| e.to_string())?
        .len();
    println!(
        "{:<28} {:>12} {:>12}",
        "loading.mp4 (optional)",
        fmt_bytes(film),
        "-"
    );
    let total_raw = wasm_raw_size + glue_raw_size + world_raw_size + shell_raw;
    let total_transfer = wasm_gz_size + glue_gz_size + world_gz_size + shell_raw;
    println!("{}", "-".repeat(54));
    println!(
        "{:<28} {:>12} {:>12}",
        "FIRST VISIT (one world)",
        fmt_bytes(total_raw),
        fmt_bytes(total_transfer)
    );
    Ok(())
}

fn fmt_bytes(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.2} MiB", n as f64 / (1024.0 * 1024.0))
    } else if n >= 1024 {
        format!("{:.1} KiB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

/// Tiny standard-library static HTTP server for `dist/` on `127.0.0.1` with
/// correct MIME types, precompressed `.gz` negotiation, and COOP/COEP headers.
pub fn serve(args: &[String]) -> Result<(), String> {
    let port: u16 = match args.first() {
        Some(p) => p
            .parse::<u16>()
            .map_err(|_| format!("invalid port '{p}'"))?,
        None => 8080,
    };

    let root = fs::canonicalize("dist")
        .map_err(|_| "dist/ does not exist yet; run `cargo xtask web` first".to_string())?;
    if !root.join("index.html").exists() {
        return Err("dist/index.html is missing; run `cargo xtask web` first".into());
    }

    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            format!("port {port} on 127.0.0.1 is already in use; choose another port")
        } else {
            format!("failed to bind {addr}: {e}")
        }
    })?;

    println!(
        "Serving {} at http://{addr}/ (COOP/COEP enabled)",
        root.display()
    );
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else { continue };
        let root = root.clone();
        std::thread::spawn(move || {
            let _ = handle_connection(stream, &root);
        });
    }
    Ok(())
}

fn handle_connection(mut stream: TcpStream, root: &Path) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("/");

    let mut accept_gzip = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("accept-encoding")
            && v.to_ascii_lowercase().contains("gzip")
        {
            accept_gzip = true;
        }
    }

    if method != "GET" && method != "HEAD" {
        return write_simple(&mut stream, "405 Method Not Allowed", "Method not allowed");
    }

    let path_only = raw_target.split('?').next().unwrap_or("/");
    let rel = path_only.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };

    // Reject path traversal.
    if rel.contains("..") || rel.contains('\\') {
        return write_simple(&mut stream, "403 Forbidden", "Forbidden");
    }

    let candidate = root.join(rel);
    let Ok(canon) = fs::canonicalize(&candidate) else {
        return write_simple(&mut stream, "404 Not Found", "Not found");
    };
    if !canon.starts_with(root) || !canon.is_file() {
        return write_simple(&mut stream, "404 Not Found", "Not found");
    }

    let mime = mime_type(&canon);
    // Negotiate precompressed sibling `.gz` for non-.gz assets when client accepts gzip.
    let mut use_gzip = false;
    let file_to_read = if accept_gzip && canon.extension().and_then(|e| e.to_str()) != Some("gz") {
        let mut gz_os = canon.as_os_str().to_os_string();
        gz_os.push(".gz");
        let gz_path = PathBuf::from(gz_os);
        if gz_path.is_file() {
            use_gzip = true;
            gz_path
        } else {
            canon
        }
    } else {
        canon
    };

    let body = fs::read(&file_to_read)?;
    let mut header = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {mime}\r\n\
         Content-Length: {}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Embedder-Policy: require-corp\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Cache-Control: no-cache\r\n\
         Connection: close\r\n",
        body.len()
    );
    if use_gzip {
        header.push_str("Content-Encoding: gzip\r\nVary: Accept-Encoding\r\n");
    }
    header.push_str("\r\n");

    stream.write_all(header.as_bytes())?;
    if method == "GET" {
        stream.write_all(&body)?;
    }
    stream.flush()
}

fn write_simple(stream: &mut TcpStream, status: &str, msg: &str) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Embedder-Policy: require-corp\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Connection: close\r\n\r\n{msg}",
        msg.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

fn mime_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("webp") => "image/webp",
        Some("mp4") => "video/mp4",
        Some("gz") => "application/gzip",
        Some("bin") => "application/octet-stream",
        Some("json") => "application/json",
        Some("ron" | "txt") => "text/plain; charset=utf-8",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

// ---- Native determinism reference (SPEC section 5.4 & Stage 12) ----
// Matches `firn_app::replay_determinism_default` tick-for-tick.

fn build_determinism_recording(seconds: u32) -> Recording {
    let spawn = Spawn {
        x: Lane::Groomed.centre(),
        z: 35.0,
        heading: DVec3::Z,
        speed: 8.0,
    };
    let setup = Setup {
        ski: SkiPreset::AllMountain,
        wind: DVec3::new(-1.5, 0.0, 0.8),
        seed: 2026,
        ..Setup::default()
    };
    let mut rec = Recording::new(spawn, setup);
    let total_ticks = seconds as usize * 1000;
    for tick in 0..total_ticks {
        let t = tick as f64 * 1e-3;
        // Deterministic multi-phase descent: carve links, stance shifts, edge releases,
        // pole push near start, and varied trigger pressure across 65+ seconds.
        let steer = if t < 1.0 {
            0.0
        } else {
            firn_sim::math::sin((t - 1.0) * 1.15) * 0.45 + firn_sim::math::sin(t * 0.37) * 0.15
        };
        let stance = 0.10 * firn_sim::math::cos(t * 0.8);
        let right = (0.20 + 0.25 * firn_sim::math::fabs(steer)).clamp(0.0, 0.8);
        let left = if ((tick / 4000) % 5) == 4 && (tick % 4000) < 350 {
            0.6
        } else {
            0.0
        };
        let buttons = if tick == 200 {
            Buttons::POLE_PUSH
        } else {
            Buttons::default()
        };
        rec.push(InputFrame::from_axes(steer, stance, right, left, buttons));
    }
    rec
}

fn fnv_u64(hash: &mut u64, v: u64) {
    for b in v.to_le_bytes() {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn fnv_f64(hash: &mut u64, v: f64) {
    fnv_u64(hash, v.to_bits());
}

fn fnv_vec3(hash: &mut u64, v: DVec3) {
    fnv_f64(hash, v.x);
    fnv_f64(hash, v.y);
    fnv_f64(hash, v.z);
}

fn fnv_pose(hash: &mut u64, p: &firn_sim::math::Pose) {
    fnv_vec3(hash, p.p);
    fnv_f64(hash, p.q.x);
    fnv_f64(hash, p.q.y);
    fnv_f64(hash, p.q.z);
    fnv_f64(hash, p.q.w);
}

fn snapshot_checksum(s: &Snapshot) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    fnv_u64(&mut h, s.tick);
    fnv_f64(&mut h, s.time);
    fnv_u64(
        &mut h,
        match s.mode {
            SkierMode::Skiing => 0,
            SkierMode::Airborne => 1,
            SkierMode::Crashed => 2,
        },
    );
    fnv_pose(&mut h, &s.pelvis);
    fnv_pose(&mut h, &s.upper);
    for b in &s.boots {
        fnv_pose(&mut h, b);
    }
    for k in &s.skis {
        fnv_pose(&mut h, &k.pose);
        for n in &k.nodes {
            fnv_f64(&mut h, n.s);
            fnv_f64(&mut h, n.height);
            fnv_f64(&mut h, n.twist);
        }
        fnv_u64(&mut h, u64::from(k.attached));
        fnv_f64(&mut h, k.edge_angle);
        fnv_f64(&mut h, k.load);
        fnv_f64(&mut h, k.side_force);
        fnv_f64(&mut h, k.slip_speed);
        fnv_f64(&mut h, k.slip_angle);
        fnv_f64(&mut h, k.sinkage);
        fnv_f64(&mut h, k.grip_used);
        fnv_f64(&mut h, k.spray_rate);
        fnv_u64(&mut h, k.surface as u64);
        fnv_f64(&mut h, k.hardness);
    }
    for r in &s.ragdoll {
        fnv_pose(&mut h, r);
    }
    fnv_vec3(&mut h, s.com);
    fnv_vec3(&mut h, s.velocity);
    fnv_f64(&mut h, s.control.edge_target);
    fnv_f64(&mut h, s.control.stance);
    fnv_f64(&mut h, s.control.leg_extension[0]);
    fnv_f64(&mut h, s.control.leg_extension[1]);
    fnv_f64(&mut h, s.control.effort);
    fnv_f64(&mut h, s.control.tuck);
    h
}

fn run_determinism_native(seconds: u32) -> String {
    let hill = TestHill::default();
    let rec = build_determinism_recording(seconds);
    let mut sim = Sim::new(&hill, rec.spawn, rec.setup);
    let mut rows = Vec::with_capacity(seconds as usize);
    for (i, inp) in rec.ticks().enumerate() {
        sim.step(&hill, &inp);
        let tick = i + 1;
        if tick % 1000 == 0 {
            let s = sim.snapshot();
            let sec = tick / 1000;
            let hash = snapshot_checksum(s);
            rows.push(format!(
                "{{\"sec\":{sec},\"tick\":{},\"hash\":\"{hash:016x}\",\"com\":[{:.9},{:.9},{:.9}],\"speed\":{:.9},\"mode\":\"{:?}\"}}",
                s.tick,
                s.com.x,
                s.com.y,
                s.com.z,
                s.velocity.length(),
                s.mode
            ));
        }
    }
    format!(
        "{{\"platform\":\"native\",\"seconds\":{seconds},\"checksums\":[{}]}}",
        rows.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_index_metadata_allows_absolute_urls() {
        let index = include_str!("../../web/index.html");
        assert!(!has_external_url("index.html", index));
        assert!(has_external_url("check.html", index));
        for tag in [
            r#"<script src="https://firn.vrennat.com/main.js"></script>"#,
            r#"<img src="http://example.org/photo.png" />"#,
            r#"<meta property="og:image" content="https://example.org/share.png" />"#,
        ] {
            assert!(has_external_url("index.html", &format!("{index}{tag}")));
        }
    }

    #[test]
    fn social_cards_reference_the_packaged_png() {
        let index = include_str!("../../web/index.html");
        assert!(WEB_MEDIA.contains(&"share.png"));
        for tag in SHARE_TAGS {
            assert_eq!(index.matches(tag).count(), 1, "{tag}");
        }
        let card = include_bytes!("../../web/share.png");
        let reader = png::Decoder::new(std::io::Cursor::new(card))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().size(), (1200, 630));
    }
}
