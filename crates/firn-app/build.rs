//! Only the macOS target needs the AVFoundation and URLSession bridges. Other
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

fn main() {
    const BRIDGES: &[(&str, &str)] = &[
        ("src/clips/movie.m", "movie.o"),
        #[cfg(feature = "rhythm")]
        ("src/rhythm/decode/m4a/audio.m", "audio.o"),
        #[cfg(not(feature = "grpc"))]
        ("src/net/internet/room.m", "room.o"),
    ];
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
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
    #[cfg(feature = "rhythm")]
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    for name in ["AVFoundation", "Foundation", "CoreMedia", "CoreVideo"] {
        println!("cargo:rustc-link-lib=framework={name}");
    }
}
