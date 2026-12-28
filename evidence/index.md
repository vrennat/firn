# Evidence

Captures and metrics by stage. The files themselves are not in Git.

## Mutation testing

On 27 December 2026 the agent ran the [three focused checks](../docs/mutation-testing.md#focused-runs)
against `89323e87` and again with the new tests and fixes. Repeating the
comparison on the branch through Firn 0.4.8 (`dd41bf9c`) gave the same
counts. A change counts as caught when at least one selected test fails.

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

### Checks after integrating the menus

On Firn 0.4.11 (`3bf1c49f`) the agent tried six deliberate changes in
disposable copies. The selected tests caught all six. With `cargo-mutants`
27.1.0, `Pop::begun` always returned true in one run and false in another.
The four manual checks emptied `Sim::step`, removed the pole push event,
disconnected the Back prompt and showed the angle downhill. The stopped
simulation failed both the replay and the jump tests. The [menu and slope
checks](../docs/mutation-testing.md#back-and-the-uphill-warning) failed
at the button and angle assertions. The original code passed the selected
tests. This was a focused check after the merge. The table above covers
the earlier, wider run.

### Cost of a mutation

On `89323e87`, selecting the same targets for the build and the test cut
compiler invocations from 3,551 to 470. All 216 verdicts and sets of
failing test names matched. Across one run per command on a shared Mac,
the mean build time per change fell from 2.95 to 1.21 seconds (216 changes
each, sample variances 0.618 and 0.238 s²). This excludes the initial
build and time spent running tests.

### Simulation checks on 0.4.8

The agent compared `8b989f8d` with `dd41bf9c`. Sharing the approach until
the inputs diverged cut calls to `Sim::step` from 959,373 to 717,306 in
11 tests. Across 23 tests, the fingerprints for inputs, motion and final
snapshots matched for all 584 paths in order. Changing a starting speed
by 0.000001 m/s changed both affected fingerprints.

The agent timed the compiled tests on the same shared Mac with three test
threads, three times per revision. The older version ran first in pairs
one and three. The simulation group includes one more test that calls the
jump helper once per hill. The Expedition test can now run both routes
at once on each of the first five legs. Its mean CPU time barely changed
(25.35 to 25.12 seconds, sample variances 1.72 and 0.36 s²).

| Workload | Mean seconds before → after | Sample variance (s²) before → after |
| --- | ---: | ---: |
| 12 simulation tests | 26.72 → 17.19 | 7.13 → 0.32 |
| Expedition straight tuck | 21.44 → 14.46 | 2.08 → 0.20 |

With an empty `Sim::step` on `8b989f8d`, 88 tests failed, 20 passed despite
the freeze, and 18 reached a probe limit of a million calls each. On the
branch, all 126 failed without that limit. The other 49 of the 175
simulation integration tests never called `step`. The world test still
covered 326 approaches to 248 jumps, and Expedition tried all 11 routes.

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
