# Firn

Ski from the summit to the village, catch the gondola and follow your tracks
back down. Firn is a freeride skiing game in Rust. Its mountain, Alderhorn,
connects open bowls, tree runs and terrain parks on one snowpack.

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
Compare the version and the eight characters after it on both title screens. GitHub
dates the page from its first publication. The ZIPs can be newer.
See [Ski together](#ski-together) to join the shared mountain or invite a friend.
For a solo ride, choose a song under [Afterglow](docs/rhythm.md) on the title
screen. The preview plays the [soundtrack](#soundtrack) by default.

On first launch, Firn starts at High on Apple silicon and dedicated graphics
cards, Medium on other hardware and Low on software renderers. Resolution
adjusts as you ski. To check or change the starting detail, open
**Settings → Graphics → Base quality**. An update keeps your saved choices.

## Your first lap

The simulation updates at 1,000 Hz. Each ski flexes and cuts into a layered
snowpack shaped by the weather and previous runs. The renderer uses wgpu
with Metal on macOS, Vulkan on Windows and Linux, and WebGPU in browsers.

**Ride solo** starts your first lap on Bell Run
at Alderhorn's mid-mountain lodge. Open **Mountain map** to preview the
26 starts. Pick a number and choose **Drop in**. Try **Top to Town** for
a continuous descent from North Bowl past Bell House to Village Square.
Cross the divide to explore the far side from North Star. The lifts take
you back up on the same snow.

**Settings → Interface → Crowd** sets how busy solo runs and parks feel.
Choose Off, Quiet, Mixed or Busy. To ski with one computer skier, set
**Practice partner** to Learner, Cruiser or Racer. On groomed runs their
tracks change the snow under your skis. Park skiers give jumps and rails room.

On the public mountain everyone shares the same timetable. Off hides all
computer skiers. Quiet shows up to two, Mixed five and Busy eight. Choosing
a practice partner shows only that computer skier. Hidden skiers cannot bump
into you. Other players stay visible. Invited rides have no computer skiers.

Warm up on low boxes in **Juniper Park**, ride the superpipe at **Spillway**,
or choose a line of jumps or rails at **Freight Yard**. For three long jumps
in succession, choose **Big Air** directly from the title screen. See the
[freestyle guide](docs/freestyle.md) for a first lap.

All runs and park layouts are fictional.

See [SPEC.md](SPEC.md) for the design, [docs/web.md](docs/web.md) for the browser build,
[docs/multiplayer.md](docs/multiplayer.md) for skiing together,
[docs/audits/skier-motion](docs/audits/skier-motion/README.md) for faults in how the
skier moves,
[docs/mountains.md](docs/mountains.md) and [docs/scenery.md](docs/scenery.md) for shaping
and dressing the mountain,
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
for third-party material, including measurements from USGS elevation data and
swissALTI3D (©swisstopo), and CC0 field recordings.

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
- **Linux** is available as a source build. You need Vulkan and either X11
  or a Wayland desktop with XWayland. On Ubuntu, install the development
  packages `libasound2-dev libudev-dev pkg-config`. From the repository root
  on Linux, run `bash packaging/linux/build.sh` to build for the host CPU.
  Unpack `dist/Firn-Linux-<architecture>.tar.gz` and start `firn/bin/firn`.
  The included README gives the glibc requirement for that binary and the
  optional desktop menu install. [Replay export](#replay-and-photo-mode) also needs FFmpeg.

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

- `--drop N` — start at an Alderhorn drop numbered 1–26. Freestyle starts
  are 8 (Freight Yard), 9 (Spillway), 13 (Juniper Park) and 14 (Big Air).
- `--review <path/to/run.csv>` — replay a logged run with the tuning in it and, if that differs, with the stock tuning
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

Use the same build. On the title screen, choose **Ride with others**
for the shared mountain or **Private group** to meet a friend.
Leave room for turns. Brushing shoulders can move you off line, and a hard
collision can send both skiers tumbling. A late network update can make a
close call look different on the two screens.

- **Ride with others** (desktop builds from this branch) — Join one public
  Alderhorn with room for 16. You start at Bell House in Bluebird powder.
  Everyone on the mountain can see your skier, gear and tracks. The map
  shows other skiers, and the arrow follows the nearest one. You can
  arrive first and keep skiing while others join. No code is needed.
  Use **Session → Disconnect** to go back to solo play.
- **Online by invitation** (desktop builds from this branch) — Choose
  **Create and copy invite**. Send the code privately to one friend.
  They choose **Join a friend**, **Paste invite**, then **Join**. The first person
  to use the code gets the spot. Wait there to start with the host or join
  near them if they’re already skiing. **Main menu** keeps the group open.
  From Pause, choose **Leave group** to disconnect or **End group** as
  host to close the invite. Reuse the code for up to 15 minutes between guests.
  Cloudflare relays the game for up to an hour. Neither player needs a VPN
  or an open router port. The 0.1.0 download predates online invites.
- **With Tailscale on Mac or Windows** — Both computers need to be
  on the same trusted Tailscale network and able to reach each other on
  TCP port 47811. Open **Other ways to play**. Pick **Host with Tailscale** on one computer and **Join
  with Tailscale** on the other. Each player enters the other computer’s
  Tailscale IPv4 address and confirms. Use the address beginning with
  `100.` shown in Tailscale. Keep it private. Leave router settings alone.
- **On a trusted home network** — Open **Other ways to play**. Pick **Host on this network**
  on one computer. On the other, pick **Join on this network** and enter the address the host shows.

On a local network or Tailscale, both players can pick **Meet at Bell House** to start on Bell Run in
Bluebird powder. Each can take a different lift.

When your friend finishes a trick, a card shows the trick and how they
landed. Open **Session → Name friend** on the title screen to put their
name on the card. Only you see this label. It clears when the connection
ends, even if someone else joins the same invitation.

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

A third skis every jump of the mountain, gliding and in a tuck, with and without a pop:

```bash
cargo run --release -p firn-world --example jumps
```

Two ride the walls of Spillway. See [the terrain guide](docs/mountains.md).

```bash
cargo run --release -p firn-world --example walls      # robots in the superpipe
cargo run --release -p firn-world --example laps       # the same, played like a person: late and not always right
cargo run --release -p firn-sim --example pipe         # 60 rides down a plain superpipe
```

The last slides every rail and box, straight and crooked. See
[docs/rails.md](docs/rails.md):

```bash
cargo run --release -p firn-world --example rails
```

Robots also race the clock on both courses, Bobbin and Pendulum, see
[docs/courses.md](docs/courses.md):

```bash
cargo run --release -p firn-world --example course
```

## Controls

Prompts follow the last device used. **Settings → Controls → Ski Controls**
offers two gamepad layouts. The table below covers **Classic** and keyboard.

Both layouts carve with the left stick. Squeeze the left trigger to brake.
The right trigger pushes off or tucks.

- **Classic** is the default. Push the right stick sideways to shift your
  weight into a turn or ease out of it.
- **Advanced** lets you turn the skis sideways and choose how hard the edges
  bite. Push the right stick sideways to start a slide. Hold it there and
  squeeze the left trigger to slow down, or ease off to keep sliding.
  For a hard stop, hold RB or R1 and steer across the slope.
  D-pad Up changes the camera. Settings saved with Carve, Two Feet, Twin Edges
  or Trigger Turns open in Advanced.

In either layout, pull the right stick down and flick it up to pop.
In the air, hold a bumper to grab. On snow, hold LB or L1 and move the
right stick to look around. Center the stick before sliding again.

The map, replay, photo controls and keyboard are the same in both.

For a backflip 360, find a jump with room for a full rotation. Pop, then
push the left stick firmly down and to one side while the right stick
returns to center. Ease off to open up for landing.

**Adaptive triggers** adjusts DualSense resistance within **Controller vibration**.
The left trigger stiffens with speed and the right responds to pole pushes.
On macOS and Windows, connect the controller directly. In a browser with
[WebHID](https://developer.chrome.com/docs/capabilities/hid), press a button
on a DualSense or DualSense Edge, then click **Settings → Controls → Connect
DualSense** and choose that controller. **Disconnect DualSense** returns to
ordinary rumble. Connect again after a reload. If the button is missing or
you cancel the chooser, you can still use the browser’s normal gamepad controls.
On Windows and in the browser, use one pad of that model at a time so Firn
can tell which one to drive.

| Action | Xbox | PlayStation | Keyboard / Mouse |
| --- | --- | --- | --- |
| Turn (tip and steer skis) | Left Stick Left/Right | Left Stick Left/Right | `A` / `D` |
| Go: push off when slow, tuck when fast | `RT` or `A` | `R2` or Cross | `W` or `Enter` |
| Slow down: a wedge. Held while turning: a hard stop | `LT` | `L2` | `S` or `Shift` |
| Crouch, then flick up to pop. Letting go only stands up | Right Stick Down, then Up | Right Stick Down, then Up | Hold `Space`, let go to pop |
| Throw your weight to a side | Right Stick Left/Right | Right Stick Left/Right | - |
| Spin, in the air after a pop | Hold Left Stick Left/Right, let go to open up | The same | Hold `A` / `D`, let go to open up |
| Backflip or frontflip, in the air after a pop | Hold Left Stick Down/Up, let go to open up and land | The same | Hold `S` / `W`, pressed in the air, let go to land |
| Grab in the air. Hold the bumper for that hand. Release before landing | Left hand `LB`, right hand `RB` | Left hand `L1`, right hand `R1` | Hold an arrow key |
| Choose the grab as you press. From Safety roll sideways for a Shifty | Right stick centred or same side for Safety, across for Mute, down for Tail, up for Truck Driver | The same | Down for Safety, left for Mute, right for Tail, up for Truck Driver |
| Stand tall | Right Stick Up | Right Stick Up | `E` |
| Turn the skis around, to ski backwards or forwards again | D-pad Down | D-pad Down | `V` |
| Restart / return to pin | Hold `X` | Hold Square | Hold `R` or `X` |
| Set pin | `Y` | Triangle | `P` or `Y` |
| Look around on snow | Hold `LB` + Right Stick | Hold `L1` + Right Stick | Arrow keys / Right-drag |
| Look behind while skiing | Hold the right stick button | Hold R3 | Hold `B` |
| Change camera on snow or in replay | `RB` (replay: D-pad up) | `R1` (replay: D-pad up) | `C` |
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

Ski onto a rail to slide straight. Turn with the left stick or A and D.
Let go to hold that angle. Hold hard to slide off the side, or crouch
and flick up to pop off. A loaded ski takes longer to start turning.
In a pipe, steer left up one wall and right up the next.
Centre the stick to coast or steer down the pipe to leave the line.

### Spatial audio on Mac

Put on AirPods or other stereo headphones and turn on **Settings → Audio →
Spatial audio**. Listen for a skier moving from behind you to the front.
The sound follows the camera, so you can turn to look back without turning
your head. The mix uses [Apple’s spatial mixer](https://developer.apple.com/documentation/audiotoolbox/1584150-mixer_audio_unit_subtypes)
with a fixed listening position. Music, menu sounds and exported movies
stay in stereo. Firn keeps your choice when you switch outputs. Speakers
and devices that macOS cannot identify as headphones play in stereo.

### Soundtrack

The desktop game starts playing music by [Seafarer](https://soundcloud.com/seafarer1)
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

Choose **Pause → Watch replay**. After a restart or a lift ride, choose
**Previous ride** to watch the run you just left. Desktop keeps up to a minute
each of the current ride and the last three rides. The browser keeps up to
20 seconds each of the current and previous ride. These replays stay in memory
until you return to the title or drop in again from Run setup.

On desktop, drag the timeline to the moment you want.
**Save run** (`G` or right stick click) saves that run at replay speed,
including slow motion. It uses the part of the run on the timeline and
stops at a restart. On a marked jump the button changes to **Save jump**,
which includes the whole flight and landing at normal speed.

When the selection or speed differs, **Save full replay** (`N` or left
stick click) saves the selected ride's entire timeline at normal speed,
including the cut back to shore after a fall in the lake.

To pick your own range, leave free orbit and choose **Start trim** (`[`
or left trigger). Scrub to the other end and choose **End trim** (`]`
or right trigger). The white section shows what **Save trim** will export
at normal speed. Use the left trigger or `[` again to clear the selection.
You can return to free orbit to frame the shot before saving.

Look in **Pictures/Firn** or click the saved message to show the file.
Back cancels an export. Both paths return to the same frame and camera.
Firn renders H.264 MP4 at 60 frames per second up to 1920×1080,
even if the game is running at a lower resolution. The file omits overlays,
feedback and music. Mac and Windows recreate the skiing sounds. Linux saves
silent video and needs FFmpeg with libx264 installed in `/usr/bin` or `/usr/local/bin`.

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
| Change lens | LB + RB or L1 + R1 together | `L` or click a lens |
| Switch between camera and focus controls | Click left stick | `N` |
| Pick a focus point in Focus | Click right stick | `B` |
| Focus nearer or farther | D-pad left / right in Focus | `[` / `]` |
| Change aperture | LB / RB or L1 / R1 in Focus | `Q` / `E` |
| Fine adjustment | D-pad down | `Z` |
| Thirds grid | D-pad up | `G` |
| Hide or show tools | X or Square | `H` |
| Restore the starting view | Start or Options | `R` |
| Save photo | A or Cross | Enter |
| Back | B or Circle | Esc |

Choose a lens from 16 to 400 mm, then fine-tune the framing and aperture.
**Tilt 50** tilts the sharp area through your focus point. **Original**
restores the starting lens at f/4. Tap to nudge focus or hold to sweep.

In orbit, push forward or back to change distance. **Save photo** writes
a new PNG to **Pictures/Firn** or starts a browser download. The photo
uses the window's proportions and leaves out the tools and version stamp,
even with the grid on. Feedback always keeps the stamp.

**Settings → Interface → Feedback & logs** saves a copy of a session log for a bug
report, with the last run if you choose. It leaves out names, messages, paths and
pictures. The copy goes to `Reports` in the profile folder. Nothing is sent.

### Mountain map

While skiing, the minimap turns with your path over the snow. Follow turquoise
for the selected run. Nearby runs use their grade colours. Look for the
gondola at a station and the chequered flag at the finish. To hide the map,
turn off **Settings → Interface → Minimap**.

Press the touchpad, D-pad left or `M` while skiing. The 3D map opens with
north up. Turn the mountain with the right stick or the left and right arrow
keys. The compass turns with it. The orange arrow shows your direction of
travel. Move the cursor with the left stick or WASD, zoom with the triggers
or Space / Shift, or drag, scroll and click the terrain. LB / L1 / Q returns
north to the top and switches between the whole mountain and a close view
of your skier. If a driver only exposes Xbox controls, use D-pad left.

- D-pad up / down, the up and down arrows or a click on a run number previews its
  route, profile and terrain notes. This leaves the current run in place.
  Look for green circles, blue squares, red triangles and single or double
  black diamonds. Runs without an authored grade use an estimate from the
  steepest sustained descent. Ungraded parks and races show their type.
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
The prompt appears near the lower station with your skis on the snow.
Lifts are disabled in Expedition and during input recording and playback.

## Expedition

Choose **Expedition** from the solo title screen. Pick one of two lines before
each of the first five descents. Six legs take you from high on Alderhorn
past Bell House into the trees. Each choice influences the next fork.

Follow the diamond to each pair of blue flags. Pass at least 9 of the 12 gates
on each descent, then reach the finish on your skis, or tumble through it from the last 60 m. Jumps through gates
count. The tally keeps going after nine. A fourth miss ends the attempt.
The camera stays with the skier through a fall or a glide past the finish.

Start with your selected skier and skis. Conditions change from Bluebird
powder to a gale as the gates narrow. After descents two and four,
keep your skis or take another unlocked pair at the hut. You have three
recoveries. Retrying after a crash or four missed gates costs one, as does
choosing **Retry line** from pause. If you fail with none left, the trip ends.
Pins and free restarts stay in Free Ride.

Choose **New expedition** on the results screen for a new seed. It varies
the route and gates on Alderhorn. The trip and borrowed skis last only
for this session. Your usual mountain, skis and pins stay available in **Ride solo**.

## Your skier

Open **Skier** from the title or pause menu. Use `Q` / `E` or the bumpers
to move between **Looks**, **Body**, **Face**, **Clothing** and **Gear**.
Try **First Chair** for loose trousers, a colour-blocked shell and lifted
goggles. To make your own skier, set height, build and shape in **Body**.
Under **Face**, use the top row to switch between **Shape**, **Jaw**,
**Brows**, **Eyes**, **Nose**, **Mouth** and **Skin**. Press Down to edit. Once you customize a
person, you can try other kits without replacing the face, body or hair.

From the title, open **Skier → Gear → Skis** to try the pairs you've
unlocked. **Ski type** changes the skis you ride. **Style**, **Pattern**
and colours only change their appearance. On a paused solo run, select
**Ski type** to open **Run setup**. Apply and restart on the new pair,
or cancel to keep skiing from the same spot.

Choose **Body → Proportions → Name** to give your skier a name. Type it
or pick letters with the controller, then choose **Save**. Save a blank
name to clear it. It stays on this device, separate from outfit codes,
recordings and multiplayer.

Drag to turn the skier and use the wheel to move closer. `X` rolls a random
outfit and `Y` undoes a change. Use `[` / `]` or the triggers to browse past
outfits. Open **Share outfit** under **Looks** to copy or paste a code.
The shortcuts `C` and `V` also work while editing a piece.

From **Mountain map**, choose **Run setup → Skis & light → Night** to ski
by moonlight and headlamp. Look for the floodlights in the parks.

In the same tab, try the **90 cm Ultra-compact** on a gentle groomer.
For a closer comparison, pivot to switch on the **178 cm Twin tip** and
**178 cm Flat tail** in powder. Watch the end that leads once you're
skiing backwards. See [How the skis meet the snow](docs/ski-shapes.md)
for the differences in shape and the footage behind them.

You can also compare the 165 cm Compact and the 195 cm Float on the same
line. The default is the 180 cm All-mountain. Every skier weighs 87 kg
including equipment. Height and build in the wardrobe only change appearance.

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

A log is skied with the physics and the mountain of the build that reads it.
If another build recorded it, a line says so, because the run may go differently.
