//! Only the macOS target needs the Apple audio and movie bridges. Other
//! platforms, including cross builds from a Mac, do not need an Apple SDK.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

// The Windows test binary travels to a machine without a source checkout.
// Embed the same complete, sorted inventory on every test platform. The game
// only includes the shaders its renderer uses.
fn shader_inventory(out: &Path) {
    fn collect(dir: &Path, shaders: &mut Vec<PathBuf>) {
        for item in fs::read_dir(dir).unwrap() {
            let item = item.unwrap();
            let kind = item.file_type().unwrap();
            let path = item.path();
            if kind.is_dir() {
                collect(&path, shaders);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "wgsl") {
                shaders.push(path);
            }
        }
    }
    println!("cargo:rerun-if-changed=src");
    let mut shaders = Vec::new();
    collect(Path::new("src"), &mut shaders);
    shaders.sort();
    let mut entries = String::from("&[\n");
    for path in shaders {
        let name = path.to_str().unwrap().replace('\\', "/");
        entries.push_str(&format!(
            r#"({name:?}, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", {name:?}))),
"#
        ));
    }
    entries.push_str("]\n");
    fs::write(out.join("shader_inventory.rs"), entries).unwrap();
}

// Thin ink lines disappear when the UI samples the original 1080 px print
// directly. Average the paper and ink once, before the texture enters the game.
fn title_art(out: &Path) {
    let file = "../../assets/seafarer.png";
    println!("cargo:rerun-if-changed={file}");
    let mut reader = png::Decoder::new(std::io::BufReader::new(fs::File::open(file).unwrap()))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    assert_eq!((info.width, info.height), (1080, 1080));
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    // The hand lettering occupies its own strip above the contour lines.
    // Keep more resolution here than on the small square album cover. The
    // paper is transparent so the ink can carry the menu's credit colour.
    let mut ink = vec![0_u16; 150 * 18];
    let mut sums = vec![0_u16; 90 * 90 * 3];
    for (y, row) in rgb.as_chunks::<{ 1080 * 3 }>().0.iter().enumerate() {
        for (x, pixel) in row.as_chunks::<3>().0.iter().enumerate() {
            if (192..264).contains(&y) && (240..840).contains(&x) {
                let coverage = 227_u8.saturating_sub(pixel[1]).min(143);
                ink[(y - 192) / 4 * 150 + (x - 240) / 4] += u16::from(coverage);
            }
            let start = (y / 12 * 90 + x / 12) * 3;
            for c in 0..3 {
                sums[start + c] += u16::from(pixel[c]);
            }
        }
    }
    const OPAQUE: u32 = 143 * 4 * 4;
    let alpha: Vec<u8> = ink
        .into_iter()
        .map(|n| ((u32::from(n) * 255 + OPAQUE / 2) / OPAQUE) as u8)
        .collect();
    fs::write(out.join("seafarer.alpha"), alpha).unwrap();
    let print: Vec<u8> = sums.into_iter().map(|n| ((n + 72) / 144) as u8).collect();
    fs::write(out.join("seafarer.rgb"), print).unwrap();
}

fn main() {
    const BRIDGES: &[(&str, &str)] = &[
        ("src/audio/spatial/mixer.m", "space.o"),
        ("src/clips/movie.m", "movie.o"),
        ("src/rhythm/decode/m4a/audio.m", "audio.o"),
    ];
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    title_art(&out);
    shader_inventory(&out);
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("unsupported Mac architecture"),
    };
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let minimum = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".to_owned());
    let objects = BRIDGES.iter().map(|&(source, name)| {
        let object = out.join(name);
        let clang = Command::new("xcrun")
            .env("MACOSX_DEPLOYMENT_TARGET", &minimum)
            .args([
                "--sdk",
                "macosx",
                "clang",
                "-arch",
                arch,
                "-fobjc-arc",
                "-fobjc-arc-exceptions",
                "-fblocks",
                "-O2",
                "-Wall",
                "-Wextra",
                "-c",
                source,
                "-o",
            ])
            .arg(&object)
            .status()
            .expect("compile macOS bridge");
        assert!(clang.success(), "building {source}");
        object
    });
    let archive = Command::new("xcrun")
        .args(["ar", "rcs"])
        .arg(out.join("libfirn_apple.a"))
        .args(objects)
        .status()
        .expect("archive macOS bridges");
    assert!(archive.success(), "archiving macOS bridges");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=firn_apple");
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    for name in ["AVFoundation", "Foundation", "CoreMedia", "CoreVideo"] {
        println!("cargo:rustc-link-lib=framework={name}");
    }
}
