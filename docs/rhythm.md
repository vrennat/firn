# Afterglow

Afterglow is an optional solo mode for native Firn. Choose a track to
build an arcade ridge from its accents and changes of energy. You can also
use the timing and lights on an ordinary run.

## Start a ride

```sh
cargo run --locked -p firn-app --features rhythm --bin firn-app
```

On the **title screen**, choose a track under **Afterglow**. Click its name,
press `[` or `]`, or pull the left or right trigger (**LT / RT** on Xbox,
**L2 / R2** on PlayStation). Wait for **Ready**, then choose **Drop in**.
To change tracks, click **Clear** or press the same key or trigger again.
**J** also cancels a selection. The separate **Soundtrack** controls play
background music without building a ridge.

In the desktop preview, **Firn Soundtrack 1a** and **Mesabi** by
[Seafarer](https://soundcloud.com/seafarer1) appear as each song becomes
available. [Local soundtrack pairs](../README.md#soundtrack) take priority.
Selecting a track pauses background playback so you can hear the start
of the ride.

For empty slots Firn checks its cache, then requests missing recordings
over HTTPS from `firn-music.vrennat.com`. It verifies each MP3 against its
expected size and SHA-256 before use. Clearing these files causes the next
launch to download them again. The cache lives in the following locations.

- Windows — `%LOCALAPPDATA%\Firn\cache\soundtrack`
- Mac — `~/Library/Caches/local.firn.ski/soundtrack`
- Linux — `$XDG_CACHE_HOME/firn/soundtrack`, normally `~/.cache/firn/soundtrack`

With or without installed tracks, you can drop a local MP3 or 16-bit PCM WAV
on the title screen. Wait for **Ready** and choose **Drop in**. For a direct
start, the built application also accepts
`--rhythm FILE`. Use a file drop if you want to keep the path out of command
history and process arguments. Files can be mono or stereo, 8–48 kHz, up to
ten minutes and 128 MiB. A silent or unreadable replacement leaves an active
track playing. Use a regular file on disk. If a cloud shortcut or link fails,
copy the downloaded audio into a local folder and drop that copy.

Firn sets one volume adjustment for each track and limits it to leave
room for ski sounds. Your original file stays untouched.

The first 1.5 seconds are a silent run-up. Start carving **before** the
beat. Aim to pass between the striped poles on the beat, blue to the left
and green to the right. The dot follows your bindings. When it lights up
and you see **Hold line**, keep that line through the opening. Missing a
gate breaks the chain and leaves you upright.

At a box, follow the blue **Air** arrow to take the side jump, stay
between the lime edges for a grind, or steer to the opposite side for
open snow. The jump can be on either side. Mint marks the landing.

On a controller, each gate, rail contact or landing gives a short pulse.
Pausing clears it.

| Move | Keyboard | Classic controller |
| --- | --- | --- |
| Slalom or carve | Steer with A or D | Steer with the left stick |
| Slide sideways on a box | Tap A or D as you get on | Push the left stick sideways at entry |
| Pop off a [grind](rails.md) | Hold Space, then release | Flick the right stick from down to up |
| Spin or backflip on a [jump](freestyle.md) | Press A or D to spin, S to flip back | Flick the left stick sideways or back |
| Grab in flight | Press an arrow key | Use the right stick |
| Rejoin at the current musical time | Press R or X | Press the west face button |

For a trick, make a fresh move just before the lip or once airborne.
Release when **LET GO** appears. The rider gets help opening up in time to
land. A fall briefly softens the high notes. The track keeps playing at
the same speed as you rejoin the ridge.

**Reduced motion** keeps a steady chase camera, turns off animated lighting
and replaces the moving timing marks with text. The posts stay visible.
**J** cancels a load or leaves Afterglow. At the end of the track your
score appears and the original run resumes. Menus, loss of focus and
replay pause the music. Photo mode and replay show the underlying mountain
run. Close them to return to the ridge.

**Settings → Audio → Music** controls both Afterglow and the soundtrack.
At zero, the ridge keeps time in silence. Master volume affects all audio.

For an ordinary mountain run, start skiing first and then drop the track.
Try the boxes and kickers at **Terrain parks → Freight Yard**. You control
speed, line and takeoff as usual. The arcs move over the existing snow.

## Link moves

The upper strip shows a chevron for each slalom turn and a diamond for
an open accent. For a gate, start a fresh turn and cross the opening on
your skis within 180 ms of the beat. You can reverse directly into the next
turn. Steering assist and holding one direction earn no gate points.
On an open accent, turn, launch, grind, pop or land within 180 ms. A slide,
rotation or grab held across it also counts. Each accent scores once. Popping
can upgrade a slide on the same beat. A short hop onto a box counts as one
grind. A linked jump longer than 240 ms carries a bonus to touchdown even
between beats. Firn judges a clean trick after contact and adds the extra
points to that landing. Every three consecutive hits raise the multiplier
for the next one, up to six times. A miss breaks the chain and leaves you
free to start another.

## How the ridge works

One background import decodes stereo PCM and measures changes in three
frequency bands. The device playback clock includes the reported output
delay. It drives the scoring window, snow simulation and light cues. A
local tempo estimate fills in the beats between large accents. A short
pulse runs down each ski trail and spreads over the snow. A slower,
centred window anticipates changes in section and shifts the valley and
northern lights from deep blue to emerald.

The generator ranks launches by the rise into a section, searches for a
second accent within reach of the landing, and puts curved boxes in the
spaces between jumps. Groups of clear beats then become alternating
slalom posts. Firn's normal solver runs on that snow. A tailwind pulls
toward 36 m/s down-course. Short pushes steer straight away, hard holds
ease off and approaches settle before the lip. Bigger jumps get extra
lift and help completing a spin or flip. The camera follows the resulting skier.
Each millisecond of simulation checks for contact and trick timing. The
release prompt stays visible for at least a quarter second while the trick
is held in flight. An independent ride keeps its snow, restarts and tricks
separate from the ordinary run. A file dropped during free skiing leaves
that physics alone.

Firn keeps music, paths, timing maps and rhythm scores out of settings,
run files and multiplayer messages. It never uploads your local songs.
Native preview packages include Afterglow. Standard packages omit it.

## Repeatable tests

```sh
cargo test --locked -p firn-app --features rhythm --lib rhythm::
```

The suite uses diagnostic clicks and silence. The generated course test
drives a continuous 31-second route with the same inputs at both motion
settings. It checks all six test posts, three grinds and two clean tricks.
Other checks cover fast reversals, held tucks, early and late inputs,
tempo changes and rests. The Freight Yard test covers free skiing,
timing offsets and staged approaches.

To render the generated course with clicks, use a fresh local output folder,
a GPU and ffmpeg. Change the folder and set `FIRN_RHYTHM_VIEW=reduced` for
the matching reduced-motion ride.

```sh
FIRN_RHYTHM_OUT="$HOME/firn-descent" FIRN_RHYTHM_MOVIE=1 \
  cargo test --locked -p firn-app --features rhythm --lib \
  rhythm::study::descent::pictures -- --ignored
```

The other ignored checks exercise the GPU pipeline, a muted audio output
with generated WAV and MP3 files, and capture on Freight Yard. For that
capture, set `FIRN_RHYTHM_FLOW=1` to select the continuous route.
