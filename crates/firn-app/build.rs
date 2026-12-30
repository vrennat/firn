//! Only the macOS target needs the small AVFoundation bridge. The other
//! platforms, including cross builds from a Mac, do not need an Apple SDK.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/clips/movie.m");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = out.join("movie.o");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("unsupported Mac architecture"),
    };
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let minimum = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".to_owned());
    let clang = Command::new("xcrun")
        .env("MACOSX_DEPLOYMENT_TARGET", minimum)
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
            "src/clips/movie.m",
            "-o",
        ])
        .arg(&object)
        .status()
        .expect("compile AVFoundation bridge");
    assert!(clang.success(), "building AVFoundation bridge");
    let archive = Command::new("xcrun")
        .args(["ar", "rcs"])
        .arg(out.join("libfirn_movie.a"))
        .arg(object)
        .status()
        .expect("archive AVFoundation bridge");
    assert!(archive.success(), "archiving AVFoundation bridge");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=firn_movie");
    for name in ["AVFoundation", "Foundation", "CoreMedia", "CoreVideo"] {
        println!("cargo:rustc-link-lib=framework={name}");
    }
}
