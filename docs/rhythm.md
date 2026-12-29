# Afterglow

Afterglow is an optional solo mode for native Firn. The player picks a line
through the existing mountain. The music sets the timing. The skis decide
what actually happened.

## Play a run

```sh
cargo run --locked -p firn-app --features rhythm --bin firn-app -- --drop 8
```

1. Drop an MP3 or 16-bit PCM WAV on the title screen. The file stays local.
   Mono or stereo, 8–48 kHz, up to ten minutes and 128 MiB. Wait for **Ready**.
2. Drop in. Try **Terrain parks → Freight Yard** on Alderhorn. Start on the
   wide box to the right or aim for the kickers on the left. Other solo
   runs work too. Dropping a file while skiing starts it after loading.
3. The first 1.5 seconds give you time to set up. A coloured arc reaches
   the boots when its dot crosses the short upright mark. Load a new edge,
   get onto a [rail](rails.md), pop off it, or take a [jump](freestyle.md).
   Hold a slide, rotation or grab across an accent and open up for the landing.

An action can be up to 180 ms early or late. A pop can upgrade a slide on
the same beat. A linked jump carries a landing bonus between accents. Firn
judges clean tricks after contact and awards the extra points to that landing.
Every three consecutive hits raise the multiplier for the next hit, up to
six times. Miss one and you can start a new chain on the next pulse.

**G** toggles the lights. **Reduced motion** disables the whole effects pass
and replaces the moving dots with a countdown. **J** cancels loading or stops
the track and score immediately. Skiing continues. Menus, loss of focus
and replay pause the music. An invalid replacement leaves the old track
in place. The master volume controls playback.

## How it works

A native file drop feeds one background decoder. The game keeps stereo PCM,
an intensity curve and a list of attacks in memory. The output callback's
clock accounts for the playback delay reported by the device. Each frame
reads a skier snapshot. Neither the timing map nor the renderer can move a
lip, change the skier's velocity or trigger a jump. The local effects follow
individual attacks. A wider, centred window moves the valley colour ahead
of a sustained change. Long rests return to ordinary daylight.

No track path, decoded audio, timing map or rhythm score goes into settings,
run files or network messages. The normal build omits the feature.

## Repeatable test

```sh
cargo test --locked -p firn-app --features rhythm --lib rhythm::
```

The tests generate diagnostic clicks and silence in memory. The Freight Yard
test runs one continuous route from the usual drop plus shorter fixtures
from staged marks. Its timing controls shift the clock or the skier's input.
The ignored capture test accepts a new output folder in `FIRN_RHYTHM_OUT`.
Set `FIRN_RHYTHM_FLOW=1` for the continuous line and `FIRN_RHYTHM_MOVIE=1`
for a movie with the test clicks. Movies require ffmpeg. Repeat with
`FIRN_RHYTHM_VIEW=reduced` or `normal` in separate folders for comparisons.
