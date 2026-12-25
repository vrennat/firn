//! Rebuilds `data/mountains/*.map` miniatures in parallel without full evidence renders.
use firn_world::{World, mountains};
use std::{fs, path::Path};

fn main() {
    let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/mountains"));
    std::thread::scope(|s| {
        for m in mountains() {
            s.spawn(move || {
                let w = World::build(m).expect(&m.id);
                let bytes = w.miniature_file();
                let out = dir.join(format!("{}.map", m.id));
                fs::write(&out, &bytes).expect("write miniature");
                println!("wrote {} ({} bytes)", out.display(), bytes.len());
            });
        }
    });
}
