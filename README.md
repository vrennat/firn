# Firn

Ski from the summit to the village, catch the gondola and follow your tracks
back down. Firn is a freeride skiing game in Rust with 13 connected runs on
Alderhorn, three terrain parks, offline skiers and two-player skiing.

https://github.com/user-attachments/assets/79ad134e-5807-4bd7-8346-f835b7413a5d

## Play Firn 0.1.0

[Download for Apple silicon](https://github.com/vrennat/firn/releases/download/v0.1.0/Firn-Mac-arm64.zip) · [Download for Windows x64](https://github.com/vrennat/firn/releases/download/v0.1.0/Firn-Windows-x86_64.zip) · [Release notes and checksums](https://github.com/vrennat/firn/releases/tag/v0.1.0)

- **Mac** — Unzip, move `Firn.app` to Applications and open it. The app is
  signed and notarized.
- **Windows** — Extract the entire ZIP into a new folder. Open `Firn` and
  run `Firn.exe`. You'll need a Vulkan driver. Windows may warn you because
  the executable is unsigned.

The first public build is free. Create a skier, pick a pair of skis and go
anywhere on Alderhorn. [Earn more gear](#earning-gear) as you ski. If you
want to build your own snow sports game, [start with a turn](#make-a-turn-in-code).

## Play the desktop preview

Both skiers should use the same [Mac or Windows preview](https://github.com/vrennat/firn/releases/tag/preview).
Choose [Ski together](#ski-together) to join the shared mountain or invite a friend.
For a solo ride, choose a song under [Afterglow](docs/rhythm.md) on the title
screen. The preview plays the [soundtrack](#soundtrack) by default.

## Your first lap

The simulation updates at 1,000 Hz. Each ski flexes and cuts into a layered
snowpack shaped by the weather and previous runs. The renderer uses wgpu
with Metal on macOS, Vulkan on Windows and Linux, and WebGPU in browsers.

**Drop in** starts on Bell Run at Alderhorn's mid-mountain lodge the first time
you play. **Choose a run** previews all 13 starts. Try **Top to Town** for a
continuous descent from North Bowl past Bell House to Village Square. The
gondolas take you back up on the same snow. From Pause, Back returns to your
run with your original setup.

**Settings → Gameplay → Local Skiers** brings practice partners onto groomed
runs in offline free skiing. Pick Learner, Cruiser, Racer, Mixed or Off.
Their skis cut into the snow. You can feel their tracks on your next turn.

Choose **Terrain parks** for the same mountain from three different starts.
Warm up on low boxes in **Juniper Park**, ride the superpipe at **Spillway**,
or choose a line of jumps or rails at **Freight Yard**. All three are open
on day one. See the [freestyle guide](docs/freestyle.md) for a first lap.

The [terrain notes](docs/freestyle.md#elevation-data) cover the USGS grids
used in earlier terrain studies. All runs and park layouts are fictional.

See [SPEC.md](SPEC.md) for the design, [docs/build-log.md](docs/build-log.md) for
early milestones and known faults, [docs/web.md](docs/web.md) for the browser build,
[docs/multiplayer.md](docs/multiplayer.md) for skiing together,
[docs/audits/skier-motion](docs/audits/skier-motion/README.md) for faults in how the
skier moves,
[docs/mountains.md](docs/mountains.md) and [docs/scenery.md](docs/scenery.md) for making
and dressing a mountain,
and [assets/audio/SOURCES.md](assets/audio/SOURCES.md) for audio credits.

## Make a turn in code

Firn is free to play. The plan is to keep the base game free and the physics
and engine open source. If you're making another snow sports game, try
[one turn](crates/firn-sim/examples/first_turn.rs) with just the simulation.

```sh
cargo run --locked -p firn-sim --example first_turn
```

The skier rolls onto the edges for a second, then releases. Compare the
same input on a groomer, in cold powder and on ice. Change the slope or
reverse the steering and watch the load move between the skis. At two seconds
in the example, the skier has moved about 6.1 m across the groomer and 3.3 m
across powder. Positive X points to the skier's left at the start. The example
runs without graphics, sound or a controller.

- [Snow](crates/firn-sim/src/snow) models layers and the surface underfoot.
- [Terrain](crates/firn-sim/src/terrain.rs) describes the ground a simulation
  can ride on. Start with the [test hill](crates/firn-sim/src/test_hill.rs).
- [Sim](crates/firn-sim/src/sim.rs) takes one input every millisecond and
  produces a [snapshot](crates/firn-sim/src/snapshot.rs) that another renderer can use.

## License

Firn is available under the [MIT license](LICENSE). See [credits](NOTICE.md)
for third-party material, including USGS elevation data, measurements from
swissALTI3D (©swisstopo) and CC0 field recordings.

## Build and run

To run from a checkout with the prerequisites below, use
`cargo run --locked --release -p firn-app --bin firn-app`.

On macOS, `bash packaging/macos/build.sh` builds the local ad-hoc signed
**Firn.app** in `dist` along with a ZIP and checksum. Copy the app to
Applications. The upper-right corner of the game shows the release and short
commit ID for screenshots and feedback. Unstamped development builds show
`dev` in place of a commit ID.

Requires the Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml)
(`1.100.1`, with `rustfmt`, `clippy`, and the `wasm32-unknown-unknown` target).

Packaging also needs Python 3.9 or newer. The [packaging guide](packaging/README.md)
covers the locked dependency notices, Windows cross-builds, and the Developer ID
signature and notarization of Mac downloads.

### Windows and Linux

The native packaging commands produce an archive and its SHA-256 checksum in `dist`.

- **Windows 10 or 11:** `powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1`
  makes a ZIP with `Firn.exe` and the license and credits. It needs the Visual Studio Build Tools with the
  Windows SDK. The executable is unsigned. Extract the whole ZIP into a fresh folder
  before running it.
- **Linux:** `bash packaging/linux/build.sh` makes a tar.gz. Unpack it and start `firn/bin/firn`, or
  follow the `README` in it to put Firn into the menu of the desktop. Building needs the
  development files of ALSA and udev (`libasound2-dev libudev-dev pkg-config` on Ubuntu). The
  script says which glibc the program needs: 2.35 when built on Ubuntu 24.04.

Both need a graphics card with a driver for Vulkan. Debug symbols stay beside the package.
The simulation gives the same numbers to the last bit on macOS, Windows and Linux.

Before handing out a Windows build, run `powershell -File packaging\windows\smoke.ps1`
on a machine with Vulkan. Pass `-Exe` with the path to an unpacked `Firn.exe` to test
that copy. The test uses a fresh profile, opens a real window and checks that the title
and a run at Freight Yard both draw before the game exits. A hidden desktop can run this
test. Check normal window visibility and input on the interactive desktop separately.

`Firn.exe` opens no terminal, and so it writes nothing to one either. To see what `--host` and the
like say, pass it on: `.\Firn.exe --host --drop 6 | Out-Host`.

For a hands-on Windows check, try fullscreen, sound, controller input and rumble,
copying and pasting, and skiing together between two machines. Scripted captures
and simulation tests can miss problems with the physical display and controller.

### Native

This works the same on all three systems.

```bash
cargo run --release -p firn-app
```

For a particular run or an offline check, use these flags.

- `--drop N` — start at an Alderhorn drop numbered 1–13. The parks are 8, 9 and 13.
- `--mountain alderhorn` — explicitly select the home mountain. Other mountain IDs are for offline captures.
- `--review <path/to/run.csv>` — replay a logged run with its original tuning and this build's tuning
- `--scenario shell [--out DIR]` — run the headless scripted UI/skiing scenario
- `--scenario shell --map ID --out DIR` — ski for nine seconds, open the map, mark a point and check the return to the skier
- `--capture <scene> --out DIR` — render an offscreen capture scene. `--capture run`
  draws moments of a logged run, from any view and in any light. Add `HZ=recorded`
  to follow the original frame timing. For example, `AT=12.5 STRIP=4` saves the
  frame at or just after 12.5 seconds and the next three. Physics and appearance
  still follow the current build. See `crates/firn-app/src/capture/logged.rs`
  for `RUN`, `AT`, `EYE`, `SUN`, `WEATHER`, `STRIP` and `TIMES`.

To see how fresh powder settles, catches light and fills old tracks, try the
[matched snow captures](docs/snow-rendering.md) on Alderhorn.

To compare the same six seconds of powder from two cameras, choose empty
output folders and run both commands. Allow about 1.3 GiB per camera.

```bash
FILM=1 RIG=helmet cargo run --release -p firn-app -- --capture spray-turns-powder --size 1280x720 --out helmet
FILM=1 RIG=chase cargo run --release -p firn-app -- --capture spray-turns-powder --size 1280x720 --out chase
```

Each take has 360 frames of RGBA in `frames.rgba`, stereo game sound at
48 kHz in `sound.f32le` and measurements in `frames.csv`. To watch loose
snow run past the skier, use `--capture spray-sluff` with
`FILM=1 EDGE_RELEASE=1.67 STEER=-0.62` and omit `RIG`. See `crates/firn-app/src/capture/spray.rs`.

### Ski together

Use the same build and open **Ski together** on the title screen.

- **Go online** (desktop builds from this branch) — Join one public
  Alderhorn with room for 16. You start at Bell House in Bluebird powder.
  Everyone on the mountain can see your skier, gear and tracks. The map
  shows other skiers, and the arrow follows the nearest one. You can
  arrive first and keep skiing while others join. No code is needed.
  Use **Ski together → Disconnect** to go back to solo play.
- **Online by invitation** (desktop builds from this branch) — Choose
  **Create invite** and **Copy invite**. Send the code privately to one friend.
  They choose **Use invite**, **Paste**, then **Join**. The first person
  to use the code gets the spot. The code expires after two minutes.
  Cloudflare relays the game for up to an hour. Neither player needs a VPN
  or an open router port. The 0.1.0 download predates online invites.
- **With Tailscale on Mac or Windows** — Both computers need to be
  on the same trusted Tailscale network and able to reach each other on
  TCP port 47811. Pick **Host with Tailscale** on one computer and **Join
  with Tailscale** on the other. Each player enters the other computer’s
  Tailscale IPv4 address and confirms. Use the address beginning with
  `100.` shown in Tailscale. Keep it private. Leave router settings alone.
- **On a trusted home network** — Pick **Host a run** on one computer.
  On the other, pick **Join a friend** and enter the address the host shows.

In a private game, both players can pick **Meet at Bell House** to start on Bell Run in
Bluebird powder. Each can take a different lift.

For a local game at Freight Yard, run this on the first computer.

```bash
cargo run --release -p firn-app -- --host --drop 8
```

Use the address it prints on the second computer.

```bash
cargo run --release -p firn-app -- --join 192.168.1.20 --drop 8
```

If the system asks whether the game may use the local network or accept connections, say
yes. The corner of the picture shows whether you are together, and an arrow points
to the other skier when they are out of sight. Each of you skis, restarts and sets
pins alone. Both skiers leave tracks you can ski across. You share the same
mountain and weather. If one of you leaves, the other skis on. To start another
private online run, disconnect and share a new invite.

Firn has no account or password check. In Tailscale mode it accepts only
the specified peer address over the tunnel. In local mode, anyone on the
same network can take the open spot. A VPN may resemble your home network.
For a local game, check which network you are using before hosting. See
[network checks](docs/multiplayer.md) for details.

### Browser (WebGPU)

Install the CLI version matching `wasm-bindgen` in `Cargo.lock` into the
project's `.tools/bin` directory.

```bash
cargo install --root .tools --locked wasm-bindgen-cli --version 0.2.130
cargo xtask web
cargo xtask serve 8080
```

Then open `http://127.0.0.1:8080/` in a WebGPU-enabled browser.

### Checks

Install `cargo-deny` locally once:

```bash
cargo install --root .tools --locked cargo-deny
```

Then run:

```bash
cargo xtask ci
cargo xtask scenario shell
```

To check that a test catches a broken rule, see [Mutation testing](docs/mutation-testing.md).

Two tables show how the skier behaves. Look at both before and after a change:

```bash
cargo run --release -p firn-sim --example feel       # stopping, turning, linking
cargo run --release -p firn-world --example mountain # falls, hop and beat
```

One measures 264 falls, and `-- draw DIR NAME...` draws them:

```bash
cargo run --release -p firn-sim --example crash
```

`--capture falls` saves the falls of a logged run (`RUN`), `--capture fall` draws one
of them from any view, and `--capture fall-score` measures it with the camera. See
`crates/firn-app/src/capture/falls.rs`.

A third skis every jump of the terrain park at different speeds and with small
steering mistakes. See [docs/parks.md](docs/parks.md):

```bash
cargo run --release -p firn-world --example park
```

Some simulation examples use retired terrain as fixed test fixtures.
Two ride the pipes and walls of Halfmoon. See [the terrain guide](docs/mountains.md).

```bash
cargo run --release -p firn-world --example walls      # robots in the pipes of Halfmoon
cargo run --release -p firn-world --example laps       # the same, played like a person: late and not always right
cargo run --release -p firn-sim --example pipe         # 60 rides down a plain superpipe
```

The last slides every rail and box of the park, straight and crooked. See
[docs/rails.md](docs/rails.md):

```bash
cargo run --release -p firn-world --example rails
```

Robots also race the clock on both courses of Clatter Hill, see
[docs/courses.md](docs/courses.md):

```bash
cargo run --release -p firn-world --example course
```

Alderhorn is the only playable mountain. The earlier mountains and parks
remain as [design studies](docs/places.md) and [test data](docs/mountains.md).
To check one, set `PLACE=kiln` when running the `descents`, `lines` or `jumps`
examples. Old settings retain their pins and reopen on the last Alderhorn run.

## Controls

Prompts follow the last device used. **Settings → Controls → Ski Controls**
offers three gamepad layouts. The table below covers **Classic** and keyboard.

- **Classic** steers with the left stick. The left trigger brakes and the
  right pushes off or tucks. This is the default.
- **Trigger Turns** steers with your fingers. Squeeze left to turn left,
  right to turn right. The bigger the difference, the tighter the turn.
  Let go or pull equally to go straight. The outside ski loads as you turn.
  To skid, point the left stick to either side. Squeeze the trigger on
  that side to dig in. Push the stick all the way across and squeeze
  fully for a hockey stop. Pull the right stick down to tuck and load
  the jump. Flick it up to pop. Cross or A pushes off or tucks. R1 or RB brakes.
  In the air, squeeze a trigger to spin that way. If you were turning,
  release both triggers first. You can also spin or flip with the right
  stick and reach for a grab with the left.
- **Two Feet** gives each ski its own stick. Tip both sticks right for a
  right turn. As in Classic, the left trigger brakes and the right pushes
  off or tucks. Point the sticks inward to wedge. Move one stick forward
  and the other back to stagger the skis. Pull both sticks down and flick
  them up to pop. Older Twin Edges settings open in Two Feet.

In Two Feet, hold the left stick sideways at takeoff to spin and reach
with the right to grab. D-pad Up changes the camera in both layouts.
The map, replay, photo controls and keyboard stay the same.

For a backflip 360, find a jump with room for a full rotation. Pop, then
push the spin stick firmly down and to one side while the other stick
returns to center. Use the right stick in Trigger Turns and the left otherwise. Ease off to open up for landing. In Two Feet, hold
both sticks through a carve to keep the skis turning together.

On macOS and Windows, **Adaptive Triggers** adjusts DualSense resistance
within **Rumble Strength**. In Trigger Turns, the turning finger feels the
outside ski bite or slip. In Classic and Two Feet, the left trigger stiffens
with speed and the right responds to pole pushes.
On Windows, connect a DualSense or DualSense Edge directly. Firn skips direct
output when it cannot distinguish two pads of the same model.

| Action | Xbox | PlayStation | Keyboard / Mouse |
| --- | --- | --- | --- |
| Turn (tip and steer skis) | Left Stick Left/Right | Left Stick Left/Right | `A` / `D` |
| Go: push off when slow, tuck when fast | `RT` or `A` | `R2` or Cross | `W` or `Enter` |
| Slow down: a wedge. Held while turning: a hard stop | `LT` | `L2` | `S` or `Shift` |
| Crouch, then flick up to pop. Letting go only stands up | Right Stick Down, then Up | Right Stick Down, then Up | Hold `Space`, let go to pop |
| Throw your weight to a side | Right Stick Left/Right | Right Stick Left/Right | - |
| Spin, in the air after a pop | Hold Left Stick Left/Right, let go to open up | The same | Hold `A` / `D`, let go to open up |
| Backflip or frontflip, in the air after a pop | Hold Left Stick Down/Up, let go to open up and land | The same | Hold `S` / `W`, pressed in the air, let go to land |
| Grab a ski, in the air. Back to the middle once after a pop, and let go before the snow. Down: safety, left: mute, right: tail, up: truck driver | Hold Right Stick | Hold Right Stick | Hold an arrow key |
| Stand tall | Right Stick Up | Right Stick Up | `E` |
| Turn the skis around, to ski backwards or forwards again | D-pad Down | D-pad Down | `V` |
| Restart / return to pin | Hold `X` | Hold Square | Hold `R` or `X` |
| Set pin | `Y` | Triangle | `P` or `Y` |
| Look around | Hold `LB` + Right Stick | Hold `L1` + Right Stick | Arrow keys / Right-drag |
| Look behind while skiing | Hold the right stick button | Hold R3 | Hold `B` |
| Change camera, also in a replay | `RB` (replay: D-pad up) | `R1` (replay: D-pad up) | `C` |
| Pause / Back | `Start` / `B` | `Options` / Circle | `Esc` (`Backspace` for Back) |
| Menu tabs | `LB` / `RB` | `L1` / `R1` | `Q` / `E` |
| Replay slow-mo / free orbit | `X` / `Y` | Square / Triangle | `T` / `O` |
| Save a clip during replay (native) | Click right stick | R3 | `G` |
| Mountain map | D-pad left | Press touchpad or D-pad left | `M` |
| Board a nearby gondola | D-pad right | D-pad right | `L` |
| Clear tracks dialog on the map | `RB` | `R1` | `C` |
| Feedback note (native) | View | Create | `F` |

Native hotkeys:

- `F1` — toggle live tuning panel and GPU pass timings
- `F2` — A/B swap tuning slots from the same start
- `F11` — toggle fullscreen
- `-` / `=` — lower / raise master volume

Turning is all you need: let go to glide straight, and turn across the hill to
slow down. `RT` / `W` goes faster. `LT` / `S` on its own sets the skis in a wedge.
To stop quickly, hold it together with a turn. Before a lip pull the right stick down, and
flick it up on top of it to jump. On the keyboard hold `Space` and let go.

On rails, ski up to one and the skier gets on by themselves; tap to the side to turn the
skis, hold to spin, crouch and flick up to pop off, to the side you hold. A loaded ski
takes longer to start rotating. In a pipe, steer left up one wall and right up the next.
Centre the stick to coast or steer down the pipe to leave the line.

### Soundtrack

The desktop preview starts playing music by [Seafarer](https://soundcloud.com/seafarer1)
when the game has focus. On the title or pause screen, use **Soundtrack** to
pause, resume or skip a track. Use **Settings → Audio → Music** to adjust
the soundtrack and Afterglow independently of the mountain sounds.
Firn remembers the level, including mute. Master volume affects all audio.

Firn downloads *Firn Soundtrack 1a* and *Mesabi* from
`firn-music.vrennat.com` in the background, about 17 MB in total. It
checks each file and caches it for offline play. You can ski while the
music loads or if you're offline. These recordings are separate from
the MIT-licensed source and stay out of game archives and exported clips.

To supply your own music, put a stereo 48 kHz PCM16 WAV named `01.wav`
and a UTF-8 file named `01.txt` in `Music/Firn` in your home folder.
Put the title on the first line and the artist on the second. A second
pair can use `02.wav` and `02.txt`. A valid local pair takes priority
over the corresponding download. Restart Firn after changing the files.
See [Afterglow](docs/rhythm.md) for other supported files and cache locations.

### Replay and photo mode

To share a jump, open Replay, tap its mark on the timeline and choose a
camera. Click **Save clip**, press `G` or click the right stick. Firn saves
up to 12 seconds around that moment in **Pictures/Firn**. Click the saved
message to show the file. Back cancels an export. Both paths return to the
same frame and camera.

The silent H.264 MP4 keeps the selected speed and framing. Firn renders
60 frames per second at up to 1920×1080, even if the game is running at a
lower resolution. A restart ends the shot. The file omits overlays, feedback
and music. On Linux, clip export needs FFmpeg with libx264 installed in
`/usr/bin` or `/usr/local/bin`.

Choose **Photo mode** from Pause, or press `V` while paused. In a replay,
drag the timeline to pause on a moment. Step one recorded frame at a time
with D-pad left / right or `,` / `.`. Choose **Photo**, press D-pad down or
press `V` to take the current camera with you. Photo mode shows the clip
time and keeps your Free orbit framing, including any pan. **Back to replay**
or `V` returns to the same frame and camera. A paused replay stays paused.

In a replay, press `O` or Y / Triangle to take over the current view. Free
orbit follows the skier without turning when they turn. Pan with WASD or the
left stick, orbit with the arrows, right-drag or the right stick, and zoom
with Space / Shift or the triggers. Press `R` or Start / Options to center
behind the skier. Press `O` or Y / Triangle again to return to Follow.

| Photo control | Controller | Keyboard and mouse |
| --- | --- | --- |
| Move, look | Left stick, right stick | WASD, arrows or right-drag |
| Rise, lower | RT / LT or R2 / L2 | Space / Shift |
| Orbit the skier or fly free | Y or Triangle | `O` |
| Narrow or widen the field of view | D-pad left / right | `[` / `]` |
| Roll | LB / RB or L1 / R1 | `Q` / `E` |
| Fine adjustment | D-pad down | `Z` |
| Thirds grid | D-pad up | `G` |
| Hide or show tools | X or Square | `H` |
| Restore the starting view | Start or Options | `R` |
| Save photo | A or Cross | Enter |
| Back | B or Circle | Esc |

In orbit, push forward or back to change distance. **Save photo** writes
a new PNG to **Pictures/Firn** or starts a browser download. The photo
uses the window's proportions and leaves out the tools and version stamp,
even with the grid on. Feedback always keeps the stamp.

### Mountain map

Press the touchpad, D-pad left or `M` while skiing. The 3D map opens with
north up. Turn the mountain with the right stick or the left and right arrow
keys. The compass turns with it. The orange arrow shows your direction of
travel. Move the cursor with the left stick or WASD, zoom with the triggers
or Space / Shift, or drag, scroll and click the terrain. LB / L1 / Q returns
north to the top and switches between the whole mountain and a close view
of your skier. If a driver only exposes Xbox controls, use D-pad left.

- D-pad up / down, the up and down arrows or a click on a run number previews its
  route and profile. This leaves the current run in place.
- Choose **Go to start**, press `G` or click the right stick (R3 / RS) to ski
  the selected run from the top. You keep your tracks and waypoint. Restart
  uses that run’s pin. Start / Options closes the map without moving you.
- A / Cross / Enter marks the cursor. Right-click also works. Back on snow,
  follow the gold marker. Open the map and press the same button again to
  remove it. A waypoint lasts for one run and never moves your restart pin.
- Y / Triangle / Y changes how the map colours your track. X / Square / X
  plays the replay. Clearing tracks asks for confirmation and is unavailable
  in Expedition.
- Close the map the same way you opened it, or press Back. If you opened it
  from Pause you'll still be paused.

### Ride another lap

Follow **Bell Run** to **Village Square**. Open the map near the station,
select **North Bowl** and press D-pad right or `L`. At **Bell House**, press
it again for the upper gondola. The map remembers your selection through the
transfer. Back cancels a ride. Confirm skips to the top. With reduced motion
you arrive immediately.

You keep your tracks and snow. Each run remembers its own restart pin.
Choosing a new start or finishing a lift ride switches to that run's pin.
Cancelling the ride or previewing a line on the map leaves it alone.
Boarding also works on other mountains with a gondola near a marked start. The prompt appears near
the lower station with your skis on the snow. Lifts are disabled on
dedicated race hills, in Expedition and during input recording and playback.

## Expedition

Choose **Expedition** from the solo title screen. Pick one of two lines before
each of the first five descents. Six legs take you from high on Alderhorn
past Bell House into the trees. Each choice influences the next fork.

Follow the diamond to each pair of blue flags. Pass between at least three
of the four pairs, then reach the finish on your skis. Jumps through gates
count. You can miss one gate and keep going. A second miss ends the attempt.
The camera stays with the skier through a fall or a glide past the finish.

Start with your selected skier and skis. Conditions change from Bluebird
powder to a gale as the gates narrow. After descents two and four,
keep your skis or take another unlocked pair at the hut. You have three
recoveries. Retrying after a crash or two missed gates costs one, as does
choosing **Retry line** from pause. If you fail with none left, the trip ends.
Pins and free restarts stay in Free Ride.

Choose **New expedition** on the results screen for a new seed. It varies
the route and gates on Alderhorn. The trip and borrowed skis last only
for this session. Your usual mountain, skis and pins stay available in **Drop in**.

## Your skier

Open **Skier** from the title or pause menu. Use `Q` / `E` or the bumpers
to move between **Looks**, **Body**, **Face**, **Clothing** and **Gear**.
Try **First Chair** for loose trousers, a colour-blocked shell and lifted
goggles. To make your own skier, set height, build and shape in **Body**.
Under **Face**, use the top row to switch between **Shape**, **Eyes**,
**Nose & lips** and **Skin**. Press Down to edit. Once you customize a
person, you can try other kits without replacing the face, body or hair.

Drag to turn the skier and use the wheel to move closer. `X` rolls a random
outfit and `Y` undoes a change. Use `[` / `]` or the triggers to browse past
outfits. Open **Share outfit** under **Looks** to copy or paste a code.
The shortcuts `C` and `V` also work while editing a piece.

Choose **Skis & light → Night** to ski by moonlight and headlamp.
Floodlights mark the three parks.

In the same tab, try the **90 cm Ultra-compact** on a gentle groomer.
For a closer comparison, pivot to switch on the **178 cm Twin tip** and
**178 cm Flat tail** in powder. Watch the end that leads once you're
skiing backwards. See [How the skis meet the snow](docs/ski-shapes.md)
for the differences in shape and the footage behind them.

You can also compare the 165 cm Compact and the 195 cm Float on the same
line. The default is the 180 cm All-mountain. Every skier weighs 87 kg
including equipment. Height and build in the wardrobe only change appearance.

For a repeatable comparison, run `cargo run --release -p firn-sim --example sizes`.
The CSV gives mean depth under the boots over the last half second of a
straight glide and heading after a second at full stick.

### Earning gear

Start with All-mountain, Carver and Twin tip skis. Every run is open.
Finish your chosen run, clear an expedition leg, finish a race without
missing a gate, or land a clean trick to earn a mark. The title shows
the next reward. Replays earn nothing.

Your first three marks unlock the Puffer jacket, Float skis and Park poles.
There are 15 rewards over 24 marks. The last pair is the 90 cm Ultra-compact.
Progress is local. Returning players keep their existing equipment and
access settings. Character features are always available.

## Settings and run logs

In native **Settings → Display**, choose **FPS** for a single counter or
**Detailed** to include the target, render scale and performance limits.
Set **Build label** to **Menus** to hide the version during runs and replays.

User settings (including saved pins and your skier's look) are stored in:

- **macOS:** `~/Library/Application Support/Firn/settings.ron`
- **Linux:** `$XDG_CONFIG_HOME/firn/settings.ron` (or `~/.config/firn/settings.ron`)
- **Windows:** `%APPDATA%\Firn\settings.ron`
- **Browser:** `localStorage` key `firn:settings.ron`

Native builds automatically write one CSV per skiing run (with RON header/start
comments, body/ski positions, skier and steadying-hand telemetry, and exact
per-tick inputs). Firn keeps up to 40 recent `run-<timestamp>.csv` files,
reserving 128 MiB of its 512 MiB budget for each new run. To keep a log,
give it a custom name or move it out of the folder. Automatic logs live in the
following folders.

- **macOS:** `~/Library/Application Support/Firn/runs/`
- **Linux:** `$XDG_CONFIG_HOME/firn/runs/` (or `~/.config/firn/runs/`)
- **Windows:** `%APPDATA%\Firn\runs\`

What the game itself went through, such as slow frames, errors and crashes, is in the folder
`sessions` beside `runs`, one log for each start. On Windows and Linux a start that came to nothing
is in `sessions/failed-start.log`. `Firn.exe` does not know the names of its functions, so its log
of a crash has numbers. `packaging\windows\names.ps1` finds the names with the `.pdb` that
was kept from the same build.

Re-ski any saved log with:

```bash
cargo run --release -p firn-app -- --review ~/Library/Application\ Support/Firn/runs/run-<timestamp>.csv
```
