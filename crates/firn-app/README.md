# Firn shell and renderer

Run `cargo run --release -p firn-app` and choose **Drop in** to ski your last run, or Bell Run on Alderhorn the first time. On desktop, the app reads the mountain from `cache/<id>.bin`, or builds and saves it if the file is missing or out of date. The browser downloads it ready built.

```sh
cargo run --release -p firn-app -- --drop 6
cargo run --release -p firn-app -- --mountain alderhorn --drop 8
cargo run --release -p firn-app -- --smoke 10
```

The timed window opens with the tuning panel visible. Drop numbers follow
[the Alderhorn file](../../data/mountains/alderhorn.ron).

| Drop | Start |
| --- | --- |
| 1–4 | Bell Run, North Bowl, The Notch, White Pines |
| 5–7 | Blue Ice, Copper Road, Fox Hollow |
| 8–9 | Freight Yard, Spillway |
| 10–11 | Bobbin, Pendulum |
| 12–13 | Top to Town, Juniper Park |

## Controls

| Keyboard | Controller | Input |
| --- | --- | --- |
| A / D | Left stick left / right | Turn or spin |
| W | RT | Push off and tuck for speed |
| S or Shift | LT | Brake |
| Enter | A | Push off or get up after a fall |
| V | D-pad down | Ski switch or face forward |
| Hold Space, then release | Right stick down, then flick up | Crouch and pop |
| E | Right stick up | Stand tall |
| — | Right stick left / right | Shift weight |
| W / S pressed in the air | Left stick up / down | Flip |
| Arrows pressed in the air | Right stick | Grab |
| Arrows or right mouse drag | LB + right stick | Look around |
| C | RB | Cycle Action cam, Helmet, Ski height and Drone |
| C in replay | D-pad up in replay | Cycle all six views and the director |
| P or Y | Y | Set a pin or watch the replay after a fall |
| R or X | X | Hold to restart from the pin or the top. Tap after a fall |
| M | Touchpad click or D-pad left | Mountain map |
| L | D-pad right | Ride a lift at the base |
| Esc | Menu | Pause |
| Minus / Equals | — | Lower or raise master volume |
| F | View | Write a feedback note on desktop |
| F1 | — | Native tuning panel |

The table shows Classic controls with Xbox names. In **Settings → Controls**, choose **Trigger Turns** to steer with LT and RT, push off with A and brake with RB. Choose **Two Feet** for one ski per stick with RT to go and LT to brake. D-pad Up changes the camera in both. In Two Feet, flick both sticks up to pop. In Trigger Turns, pivot with the left stick and pull the right down to tuck, then flick it up to pop. Spin with a fresh trigger squeeze in the air or use the right stick for spins and flips. The left stick grabs. The game draws the corresponding PlayStation controls when a PlayStation pad is active. Open **Help** from the title or pause menu for skiing tips. The next three pages compare the keyboard and controller side by side. In **Settings → Controls**, the guide opens directly to the bindings.

In **Choose a run → Skis & light**, use Up and Down to focus a row. Left and Right change only that row. Clicking a tile selects it and focuses its row. Enter or the bottom face button starts the run.

On **Pause**, **Restart from pin** takes you back to this run's pin. To remove it without restarting, click **Remove restart pin** or press P, Y or Triangle. Use the same shortcut again before leaving the pause menu to undo. Other runs keep their pins.

In **Skier**, start with a complete look. Q / E or the bumpers switch between Looks, Body, Clothing and Gear. On the top row, Left and Right choose a piece and Down starts editing it. Select a colour row to open its palette. Back returns to that row. **Share outfit** under Looks opens the code for copying or pasting.

On the **Mountain map**, Up and Down preview a run. The same number highlights its trail and marks the row above its profile. Use Y or the top face button beside the track key to cycle overlays. When a lift is in reach, **Board lift** shows where it goes. A change at Bell House takes a second press. Your chosen run stays highlighted on both rides. Hiding button hints removes the boarding prompt on snow and keeps the map controls available.

On desktop, **Ski together** lets one friend join on a trusted local network. Anyone on that network can take the open spot. Type the host’s address, paste a complete one or use the keypad. Pasting replaces partial typing. You still have to choose Join.

Choose any of six starting views under **Settings → Camera**. Choosing Chase or Chest also adds it to the on-snow cycle. Replay always offers all six and the director.

In replay, the controls fade after 2½ seconds of uninterrupted viewing. Move the mouse or use a control to bring them back. The first press works immediately. Pausing keeps the controls visible. Drag the timeline or use Left and Right to seek. A bracket marks airtime and a triangle marks a fall. Changing the view leaves free orbit.

In Settings, Q / E or the bumpers switch sections. Use up and down to choose a row and left and right to adjust it. In Camera, Display or Graphics, Y opens a one-row preview. The title skier keeps moving there. A paused run stays frozen. Changes take effect as you edit. Esc or B returns to the same setting. X resets just the current section after confirmation.

**Display → Render scale** shows the dimensions of the scene and interface. Auto adjusts scene width and height between 50% and 100% to keep up with the frame rate. One step left from Auto selects native size. Menu and HUD text stay at full resolution. **Graphics** sets the base quality and individual effects. Low keeps the player's distant shadow and soft shading preferences for when they raise quality again.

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

For offline comparison, `--capture drop --mountain ID --drop N` draws a start by number, including on retired terrain. Interactive play always uses Alderhorn.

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
firn-app --scenario shell --size 1280x720 --settings --out DIR/settings
firn-app --scenario shell --size 1280x720 --hints --out DIR/hints
FIRN_HINT_FRAMES=switch firn-app --scenario shell --size 1280x720 --hints --out DIR/switch
FIRN_HINT_FRAMES=tricks firn-app --scenario shell --size 1280x720 --hints --out DIR/tricks
firn-app --scenario shell --size 960x540 --large --out DIR/small
firn-app --scenario shell --size 2560x1440 --scale 2 --out DIR/hidpi
```

The main sequence covers the trip from title to snow, playback and settings. `--overview` shows other drops, weather, skis and light. `--menus` fills in the guide, wardrobe, dialogs, expedition and contextual overlays. Some states, including the companion and later expedition outcomes, are staged for visual review. `--large` selects the player's large interface size. `--scale` sets pixels per logical point independently of that setting. Inspect the PNGs at playing size and at native resolution.

Compare `10c-playing` and `10d-scrub` in `--menus` for idle playback and the first seek. Check `10e-fall` in the main sequence and `10f-jump` in `--hints` for timeline markers from recorded simulation events.

`--settings` compares six cameras at the same two moments on Blue Amphitheatre, then pauses to inspect every settings section, previews and pairs of render options. It supplies sample 144 Hz and 60 Hz display reports, an 81.2% Auto step, a sample frame rate and a known amount of snow on the lens. The render scale comparison uses real 75% and 100% scene targets. Compare sharpening at each scale in the `18-upscale` and `18-sharpness` pairs. The flare comparison faces the sun. These captures check layout and visible effects. They do not measure performance or display timing.

`--hints` uses scripted ski inputs on the mountain, in the park and in the pipe. Compare a deliberate pivot with the landing of a 180, then check the grab, release, rail and wall cues. `FIRN_HINT_FRAMES` records either the switch sequence or the two jumps. Play each set of numbered PNGs (`switch-`, `grab-`, `landing-`) in order at 30 fps. The filenames use the original 60 Hz frame numbers and advance by two.

## Integration

- `ride.rs` owns the driver, previous snapshot, fixed-step accumulator, terrain and Test Hill dressing. Add the physical rider to `Driver` there. Keep visual marks separate from mechanical snow tiles.
- `Renderer::wear` dresses the player's skier; `Renderer::others` lists other skiers, set per frame. Animation advances once per interpolated snapshot. The sound engine takes snapshot events, camera yaw, wind, altitude, storm intensity and nearby tree count.
- `range.rs` extends the physical map with a visual apron and an eroded, world-space mesh. It uses the world's precomputed skyline for direct sunlight and evaluates a separate horizon for the distant geometry. The moving clipmap overlaps this mesh. Changes to the sun direction rebuild the lighting and ranges.
- `data/render.ron` and `data/camera.ron` reload once a second on desktop. The browser embeds defaults and starts on Medium. F1 A/B slots stay in memory.
