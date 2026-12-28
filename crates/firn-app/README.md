# Firn shell and renderer

Run `cargo run --release -p firn-app` to start at the place and drop skied last, or Blue Amphitheatre on Mount Firn the first time. On desktop, the app reads the mountain from `cache/<id>.bin`, or builds and saves it if the file is missing or out of date. The browser downloads it ready built.

```sh
cargo run --release -p firn-app -- --drop 6
cargo run --release -p firn-app -- --mountain firn --drop 2
cargo run --release -p firn-app -- --test-hill
cargo run --release -p firn-app -- --smoke 10
```

The timed window opens with the tuning panel visible. Drop numbers follow the file of the place. On Mount Firn:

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
| C | RB | Change camera |
| M | Touchpad click or D-pad left | Mountain map |
| Esc | Start | Pause or resume rider and audio |
| Minus / Equals | | Lower or raise master volume |
| F1 | | Native tuning panel |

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
| World launches | `drop-1` and on, looking along the first part of the line |
| Jumps | `jump-1` and on, in the order of `jumps` in the place's file |
| World panoramas | `summit-` and `valley-` followed by `north`, `east`, `south` or `west` |
| World details | `couloir`, `forest`, `piste`, `powder`, `backlit-spray`, `character`, `valley` |
| Snow spray | `spray-all`, or `spray-` followed by `straight-powder`, `turns-powder`, `stop-powder`, `stop-groomed`, `carve-groomed`, `turns-ice`, `stop-ice`, `turns-crust`, `turns-corn`, `landing`, `crash-powder`, `crash-groomed` or `turns-storm` |
| Test Hill | `sled`, `groomed-carve`, `powder-trench`, `far-tracks`, `ice`, `vista` |

`--mountain ID` draws another place than the first, and `--capture drop --mountain ID --drop N` one drop of it. The other world scenes stand at fixed positions chosen for that one.

The default size is 1920×1080. Captures go to `evidence/3` for sled and `evidence/6` otherwise. Override the directory with `--out`. The binary takes `--capture SCENE --out DIR` followed by the same options. Stills advance the rider and animator at fixed intervals. The renderer draws twice at the same instant and saves the second image. It prints the maximum RGB difference and counts pixels that differ by more than one code value. No retry depends on the image contents.

For repeatability on Metal, stills pass the three terrain corner indices to the fragment shader and calculate perspective weights from the pixel ray. At partly covered edges the weights are clamped to the face. The still shares geometry, coverage, materials and lighting with moving frames, which use hardware interpolation. The console GPU times cover the still. Use the CSV files for moving frame timings.

The spray scenes save six moments from the player's camera and six from the side. `SHADE=1` turns the sun behind the slope, `TIME=Midday` picks a time of day, `WIND=14` sets the wind in m/s and `STATS=1` prints what the simulation throws and the time of each frame, and `BARE=1` leaves the spray out for comparison.

`--frames N` continues in moving chase view. It skips 30 warm-up frames and writes N samples to CSV. Wall time includes fixed ticks, interpolation, camera, texture updates, render submission and waiting for GPU completion. It excludes PNG encoding and presentation. Capture holds scale and particle count constant. Interactive mode adjusts them under load.

When the adapter supports timestamps, the still prints GPU intervals. The separate `-gpu.csv` contains 24 raw samples during the warm-up. Adjacent intervals may overlap. Zero indicates an inactive pass. Keep the same build, scene, settings, GPU and output size for comparisons.

See [frame and pass measurements](PERFORMANCE.md) for the M2 Max results and reproduction commands.

Run the native adapter test with `cargo test -p firn-app carved_skidded_and_deep_tracks_wrap_and_scroll -- --ignored`.

### Pictures of the skier

`--capture skier` makes a contact sheet, one row for each pose and look, one column for each view. Choose with `POSES` (`stand`, `glide`, `turn`, `tuck`, `stop`, `air`, `crash`, `flight`, `reach`), `VIEWS` (`front`, `quarter`, `side`, `back`, `close`, `chase`, `face`, `nape`, `feet`, `calves`, `hands`, `far`), `LOOKS` (`all` presets, the number of one, a part such as `Jacket` for all its styles, `bodies`, `patterns`, `random7`, or a text code), `SKI`, `COLUMNS`, and `CROWD=15` with `FADE=0.5` for other skiers. `CROWD` works in the scene `character` too.

`RUN=run.csv AT=17.6,18.4 EYE=0.4,-4.2,1.4/3.6,1.6,1.3 firn-app --capture run --out DIR` draws moments of a logged run, each from every place.

## Adding a screen

A screen touches these places. The list of mountains (`Screen::Places`) is a small example of all of them.

1. `game/mod.rs`: a variant of `Screen`, its focus as a field of `GameSession`, a `UiCommand` for everything a click can do, and a line in `step_frame` that calls the screen's step. If it opens from the title and from pause, give the variant a `return_to: ReturnTo` like `Settings`.
2. `game/menus.rs`: the entry in `title_items` or `pause_items`, and a `step_...` method that turns `MenuActions` (keyboard and controller) into the same commands as the mouse.
3. `game/commands.rs`: what each command does, and where `Back` leads.
4. In `ui/screens/NAME.rs`, draw from the session and return a `UiCommand`. Use `menu_button`, `choice_row` and `tab_button` from the theme. Use `action_bar` for clickable shortcuts and `paint_prompt_bar` for hints. Multiply sizes by `scale`. Call the screen from `draw_screen` in `ui/screens.rs`.
5. `shell.rs`: the name of the screen for the browser, and a picture of it in `run_scenario_shell`.
6. What must be kept goes into `UserSettings` in `settings.rs`, with a default so that old files still open.

Add a pointer journey in `ui/screens/navigation.rs` or the screen's tests. Check a key or pad held through a screen change, where Back lands, and which item has focus. The input tests in `controls.rs` use the game's device mapping.

### Reviewing the shell offscreen

Run the release binary from the repository root with a disposable profile and a separate output directory for each pass. These commands render the game without opening a window.

```sh
firn-app --scenario shell --size 1280x720 --out DIR/main
firn-app --scenario shell --size 1280x720 --overview --out DIR/overview
firn-app --scenario shell --size 1280x720 --menus --out DIR/menus
firn-app --scenario shell --size 960x540 --large --out DIR/small
firn-app --scenario shell --size 2560x1440 --scale 2 --out DIR/hidpi
```

The main sequence covers the trip from title to snow, playback and settings. `--overview` shows other drops, weather, skis and light. `--menus` fills in the guide, wardrobe, dialogs, expedition and contextual overlays. Some states, including the companion and later expedition outcomes, are staged for visual review. `--large` selects the player's large interface size. `--scale` sets pixels per logical point independently of that setting. Inspect the PNGs at playing size and at native resolution.

## Integration

- `ride.rs` owns the driver, previous snapshot, fixed-step accumulator, terrain and Test Hill dressing. Add the physical rider to `Driver` there. Keep visual marks separate from mechanical snow tiles.
- `Renderer::wear` dresses the player's skier; `Renderer::others` lists other skiers, set per frame. Animation advances once per interpolated snapshot. The sound engine takes snapshot events, camera yaw, wind, altitude, storm intensity and nearby tree count.
- `range.rs` extends the physical map with a visual apron and an eroded, world-space mesh. It uses the world's precomputed skyline for direct sunlight and evaluates a separate horizon for the distant geometry. The moving clipmap overlaps this mesh. Changes to the sun direction rebuild the lighting and ranges.
- `data/render.ron` and `data/camera.ron` reload once a second on desktop. The browser embeds defaults and starts on Medium. F1 A/B slots stay in memory.
