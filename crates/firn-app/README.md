# Firn shell and renderer

Run `cargo run --release -p firn-app` to start at Blue Amphitheatre in Bluebird Powder. On desktop, the app reads `cache/world.bin` if present and generates the default mountain if loading fails. Run `cargo xtask world` to build the cache. The browser builds the world locally.

```sh
cargo run --release -p firn-app -- --drop 6
cargo run --release -p firn-app -- --test-hill
cargo run --release -p firn-app -- --smoke 10
```

The timed window opens with the tuning panel visible. Drop numbers follow the world file.

| Drop | Start |
| --- | --- |
| 1 | Bellwether |
| 2 | Needle Gate |
| 3 | Kestrel Comb |
| 4 | Blue Amphitheatre |
| 5 | Chalk Flute |
| 6 | Lantern Road |

## Controls

| Keyboard | Controller | Input |
| --- | --- | --- |
| A / D | Left stick X | Turn |
| W / S | Left stick Y | Fore / aft |
| Space / Shift | RT / LT | Right / left trigger |
| Enter / X / Y | A / X / Y | Pole push / hold to restart / set pin |
| Arrows | Right stick | Look |
| C | | Chase, close, first person, scout, look back |
| P | | Pause or resume rider and audio |
| Minus / Equals | | Lower or raise master volume |
| F1 | | Native tuning panel |
| Escape | | Quit |

Scout uses WASD to fly and Space / Shift for altitude. Sound starts on first input. DemoSim follows prescribed turns along +Z and ignores rider controls. It can cross obstacles and steep terrain. Camera, sound and tuning controls work independently.

## Captures

```sh
cargo xtask capture drop-4
cargo xtask capture summit-south
cargo xtask capture powder --size 3024x1964 --frames 96
cargo xtask capture powder --size 3024x1964 --tier medium --frames 96 --out evidence/6/medium
```

| Terrain | Scenes |
| --- | --- |
| World launches | `drop-1` through `drop-6` |
| Jumps | `jump-1` and on, in the order of `jumps` in `data/mountain.ron` |
| World panoramas | `summit-` and `valley-` followed by `north`, `east`, `south` or `west` |
| World details | `couloir`, `forest`, `piste`, `powder`, `backlit-spray`, `character`, `valley` |
| Test Hill | `sled`, `groomed-carve`, `powder-trench`, `far-tracks`, `ice`, `vista` |

The default size is 1920×1080. Captures go to `evidence/3` for sled and `evidence/6` otherwise. Override the directory with `--out`. The binary takes `--capture SCENE --out DIR` followed by the same options. Stills advance the rider and animator at fixed intervals. The renderer draws twice at the same instant and saves the second image. It prints the maximum RGB difference and counts pixels that differ by more than one code value. No retry depends on the image contents.

For repeatability on Metal, stills pass the three terrain corner indices to the fragment shader and calculate perspective weights from the pixel ray. At partly covered edges the weights are clamped to the face. The still shares geometry, coverage, materials and lighting with moving frames, which use hardware interpolation. The console GPU times cover the still. Use the CSV files for moving frame timings.

`--frames N` continues in moving chase view. It skips 30 warm-up frames and writes N samples to CSV. Wall time includes fixed ticks, interpolation, camera, texture updates, render submission and waiting for GPU completion. It excludes PNG encoding and presentation. Capture holds scale and particle count constant. Interactive mode adjusts them under load.

When the adapter supports timestamps, the still prints GPU intervals. The separate `-gpu.csv` contains 24 raw samples during the warm-up. Adjacent intervals may overlap. Zero indicates an inactive pass. Keep the same build, scene, settings, GPU and output size for comparisons.

See [frame and pass measurements](PERFORMANCE.md) for the M2 Max results and reproduction commands.

Run the native adapter test with `cargo test -p firn-app carved_skidded_and_deep_tracks_wrap_and_scroll -- --ignored`.

### Pictures of the skier

`--capture skier` makes a contact sheet, one row for each pose and look, one column for each view. Choose with `POSES` (`stand`, `glide`, `turn`, `tuck`, `stop`, `air`, `crash`, `flight`, `reach`), `VIEWS` (`front`, `quarter`, `side`, `back`, `close`, `chase`, `face`, `nape`, `feet`, `calves`, `hands`, `far`), `LOOKS` (`all` presets, the number of one, a part such as `Jacket` for all its styles, `bodies`, `patterns`, `random7`, or a text code), `SKI`, `COLUMNS`, and `CROWD=15` with `FADE=0.5` for other skiers. `CROWD` works in the scene `character` too.

`RUN=run.csv AT=17.6,18.4 EYE=0.4,-4.2,1.4/3.6,1.6,1.3 firn-app --capture run --out DIR` draws moments of a logged run, each from every place.

## Integration

- `ride.rs` owns the driver, previous snapshot, fixed-step accumulator, terrain and Test Hill dressing. Add the physical rider to `Driver` there. Keep visual marks separate from mechanical snow tiles.
- `Renderer::wear` dresses the player's skier; `Renderer::others` lists other skiers, set per frame. Animation advances once per interpolated snapshot. The sound engine takes snapshot events, camera yaw, wind, altitude, storm intensity and nearby tree count.
- `range.rs` extends the physical map with a visual apron and an eroded, world-space mesh. It uses the world's precomputed skyline for direct sunlight and evaluates a separate horizon for the distant geometry. The moving clipmap overlaps this mesh. Changes to the sun direction rebuild the lighting and ranges.
- `data/render.ron` and `data/camera.ron` reload once a second on desktop. The browser embeds defaults and starts on Medium. F1 A/B slots stay in memory.
