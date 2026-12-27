//! Lists the miniatures of the places for the menus. A place without one still
//! compiles, so that `cargo xtask world ID` can make it.
use std::{env, fs, path::Path};

fn main() {
    // Cargo may reuse this executable in another checkout with the same target directory.
    let root = env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let dir = Path::new(&root).join("../../data/mountains");
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut list = String::new();
    for file in fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|e| e == "map") {
            let id = path.file_stem().unwrap();
            list += &format!("({id:?}, include_bytes!({path:?})),\n");
        }
    }
    let out = env::var("OUT_DIR").unwrap();
    fs::write(Path::new(&out).join("miniatures.rs"), format!("&[{list}]")).unwrap();
}
