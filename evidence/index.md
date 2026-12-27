# Evidence

Captures and metrics by stage. The files themselves are not in Git.

## Mutation testing

On 27 December 2026 the agent ran the [three focused checks](../docs/mutation-testing.md#focused-runs)
once against `89323e87` and once with the new tests and fixes. A change
counts as caught when at least one selected test fails.

| Rule | Caught before | Caught after | Buildable changes |
| --- | ---: | ---: | ---: |
| Crouch, flick and push | 48 | 61 | 61 |
| Gate crossings and race timing | 71 | 125 | 126 |
| Which ear hears a close pass | 0 | 26 | 27 |

With Rust 1.100.1 and cargo-mutants 27.1.0, two of the 216 changes failed
to compile in both runs. One gate loop timed out before the tests checked
the order of gate events. It now fails on the first repeated gate.

Two changes still passed. Including the previous tick in the timing-line
comparison left the results unchanged on 512 scripted runs down Clatter,
crossing at most one timing line per tick. Switching ears at zero sideways
distance changed neither channel across 52,272 inputs. The gain there is zero.
Reversing left and right as a control changed 32,040 stereo outputs.

## Recorded foley

Run `cargo run --release -p firn-app --example render_audio -- --foley` from
the repository root with FFmpeg on PATH. It writes stereo WAVs and matching
log-frequency spectrograms to `evidence/foley/`. These are scripted inputs to
the game mixer, with 20 ms fades at the file boundaries and no normalisation.
See [recording credits and hashes](../assets/audio/SOURCES.md).

| Scene | Length | What to listen for |
| --- | ---: | --- |
| straight | 20 s | Groomed acceleration from rest to 28 m/s. The hiss brightens without a rising note. |
| turns | 12 s | Six alternating outside-ski loads, with an edge change every two seconds. |
| stop | 7 s | Grip warning, a hard skid and then air alone after 5.15 s. |
| powder | 12 s | The same turns with deeper immersion and a softer wash of snow. |
| jump | 8 s | Air alone from 2.60 to 4.35 s, then a firm landing. |
| fall | 9 s | Fall at 3.05 s, release, three body contacts and a slowing slide. |

### Speed sweep

Run `cargo test --release -p firn-app audio::tests::no_tone_rises_with_speed -- --nocapture`.
Each of the eight surfaces gets 15 two-second straight runs at 2, 4, …, 30 m/s.
The test averages overlapping 8,192-sample Hann-window spectra and compares
each bin from 70 Hz to 12 kHz to the local 25-bin median. Three peaks at
least 10 dB above that median climbing by over 12 Hz per step fail the test.

The baseline at `2ae0b0a` already muted two voices. For the positive control,
the agent restored the previous gains from `3d509c2^` in the test only
(`corduroy_gain = 0.18`, `helmet_res_gain = 0.24`) and ran the sweep against
the old engine. It failed on groomed snow. The line climbed from 82 Hz at
2 m/s through 562.5 Hz at 14 m/s to 879 Hz at 22 m/s. With recorded foley the
largest peak across 120 cases was 6.05 dB above its local median, on powder.
