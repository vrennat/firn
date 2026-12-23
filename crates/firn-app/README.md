# Firn shell and renderer

Run `cargo run --release -p firn-app` or add `-- --smoke 10` for a timed window with the tuning panel open.

| Keyboard | Controller | Input |
| --- | --- | --- |
| A / D | Left stick X | Turn |
| W / S | Left stick Y | Fore / aft |
| Space / Shift | RT / LT | Right / left trigger |
| Enter / X / Y | A / X / Y | Pole push / hold to restart / set pin |
| Arrows | Right stick | Look |
| C | | Chase, close, first person, scout, look back |
| F1 | | Native tuning panel |
| Escape | | Quit |

Scout uses WASD to fly and Space / Shift for altitude. Both trigger schemes use the same recorded axes. The simulation interprets them. The kinematic Test Hill demo follows a prescribed line and has no input argument.

## Captures

```sh
cargo xtask capture sled
cargo xtask capture groomed-carve --size 1920x1080
cargo xtask capture powder-trench --size 3024x1964 --frames 96
cargo xtask capture backlit-spray --tier medium
cargo xtask capture far-tracks
cargo xtask capture ice
cargo xtask capture vista
```

These commands write to `evidence/3` for sled and `evidence/6` otherwise. Override the directory with `--out`. The direct binary takes `--capture SCENE --out DIR` followed by the same options. Stills advance the simulation at fixed intervals. A supported adapter reports per-pass GPU intervals for the still. Metal can overlap intervals, so adding them overstates frame cost.

`--frames N` continues from the still in moving chase view. It skips 30 warm-up frames and writes N samples to CSV. Wall time includes fixed ticks, interpolation, camera, texture updates, render submission and waiting for GPU completion. The CSV excludes PNG encoding and presentation. Capture uses the configured scale and particle count throughout. Interactive mode adjusts them under load. For a comparison, keep the same build, scene, settings, GPU and output size.

The GPU groove test needs a native adapter. Run it with `cargo test -p firn-app carved_skidded_and_deep_tracks_wrap_and_scroll -- --ignored`.

## Integration

- `ride.rs` owns the simulation, previous snapshot, fixed-step accumulator, terrain and Test Hill dressing. Replace the demo constructor and tick call there. Keep the mark queue independent of the mechanical tiles. Drop the decorative forest when the world supplies its own obstacles. Set the groomer tangent hook from the trail direction in XZ.
- `render.rs` currently creates the test mesh once and samples its pose from the interpolated snapshot. The skin pass consumes the two types in `mesh.rs`. Use the character generator and animator at those call sites when available.
- `Light::baked` accepts an occlusion map with blocked sunlight in red, minimum world XZ in the first two bounds components and reciprocal world size in the last two.
- `data/render.ron` and `data/camera.ron` reload once a second on desktop. The browser embeds defaults and starts on Medium. The F1 A/B slots stay in memory.
