# Afterglow

Afterglow is an optional solo mode for native Firn. Choose a local track to
build an arcade ridge from its accents and changes of energy. You can also
use the timing and lights on an ordinary run.

## Start a ride

```sh
cargo run --locked -p firn-app --features rhythm --bin firn-app
```

Drop a local MP3 or 16-bit PCM WAV on the **title screen**. Wait for **Ready**
and choose **Drop in**. For a direct start, the built application also accepts
`--rhythm FILE`. Use a file drop if you want to keep the path out of command
history and process arguments. Files can be mono or stereo, 8–48 kHz, up to
ten minutes and 128 MiB. A silent or unreadable replacement leaves an active
track playing.

The first 1.5 seconds are a silent run-up. Give the centre line a chance
to carry you onto the first feature. The ridge sweeps from side to side.
Amber marks a box or launch. Mint marks the catch beyond a gap.

| Move | Keyboard | Controller |
| --- | --- | --- |
| Change edge or turn on a box | Tap A or D | Push the left stick sideways |
| Pop off a [grind](rails.md) | Hold Space, then release | Flick the right stick from down to up |
| Spin or backflip on a [jump](freestyle.md) | Hold A or D to spin, S to flip back | Hold the left stick sideways or back |
| Grab in flight | Press an arrow key | Use the right stick |
| Rejoin at the current musical time | Press R or X | Press the west face button |

Release when **LET GO** appears. A missed trick can still put you down.
The ridge automatically gets you back on your skis without stopping the track.

**G** switches the light effects. **Reduced motion** also removes the orbit,
roll and lens changes, keeps the camera behind you and replaces the moving
timing diamonds with text. **J** cancels a load or leaves Afterglow. At the
end of the track your score appears and the original run resumes. Menus,
loss of focus and replay pause the music. Master volume controls playback.

For an ordinary mountain run, start skiing first and then drop the track.
Try the boxes and kickers at **Terrain parks → Freight Yard**. You control
speed, line and takeoff as usual. The arcs move over the existing snow.

## Link moves

A cue reaches the short mark in the score strip as its contour reaches the
boots. Turn, launch, grind, pop or land within 180 ms of the accent. A slide,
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
short envelope lights the ski ribbons and a travelling crest along each
wall. A slower, centred window anticipates changes in section and shifts
the colour of the valley and the eclipse.

The generator ranks launches by the rise into a section, searches for a
second accent within reach of the landing, and puts curved boxes in the
spaces between jumps. Firn's normal solver runs on that snow. This mode
adds a tailwind toward 36 m/s down-course, steering assistance, lift at the
lip and more forgiving landings. The camera follows the resulting skier.
Each millisecond of simulation checks for contact and trick timing. The
release prompt stays visible for at least a quarter second while the trick
is held in flight. An independent ride keeps its snow, restarts and tricks
separate from the ordinary run. A file dropped during free skiing leaves
that physics alone.

Music, paths, timing maps and rhythm scores stay out of settings, run files
and network messages. Native preview packages include this feature. Standard packages omit it.

## Repeatable tests

```sh
cargo test --locked -p firn-app --features rhythm --lib rhythm::
```

The suite uses diagnostic clicks and silence. The generated course test
drives a continuous 31-second route with the same inputs at both motion
settings. A separate Freight Yard test covers free skiing, timing offsets
and staged approaches.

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
