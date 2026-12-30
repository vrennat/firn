//! Only the macOS target needs the AVFoundation and URLSession bridges. Other
//! platforms, including cross builds from a Mac, do not need an Apple SDK.
use std::{env, path::PathBuf, process::Command};

fn main() {
    const BRIDGES: &[(&str, &str)] = &[
        ("src/clips/movie.m", "movie.o"),
        #[cfg(feature = "rhythm")]
        ("src/rhythm/decode/m4a/audio.m", "audio.o"),
        #[cfg(not(feature = "grpc"))]
        ("src/net/internet/room.m", "room.o"),
    ];
    for (source, _) in BRIDGES {
        println!("cargo:rerun-if-changed={source}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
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
