# Frame 583 and two-ski contact cost

The reported 34–63 ms pause on frame 583 did not recur in ten baseline
captures. The largest pauses moved between frames. A tile was created on
that frame, and its creation cost was measurable in isolation. The evidence
doesn't establish the cause of the reported pause.

This comparison uses simulation baseline `52a4574` and optimized simulation
`3cb7780`. Both used the same release profile and cached mountain on a shared
Mac. Loads are the one-minute averages from `uptime`. Wall times include time the process
spent waiting to run.

## Mountain capture

Ten runs per build, 600 measured frames per run at 3024 × 1964, High.
Each entry is the median across runs with the range in parentheses, in ms
of simulation time. Load spans the readings at the run boundaries.

| Build | Load range | Frame 583 | p50 | p95 | Worst |
| --- | ---: | ---: | ---: | ---: | ---: |
| before | 22.37–68.7 | 3.22 (3.04–5.46) | 2.62 (1.91–3.47) | 5.02 (3.58–10.51) | 12.97 (3.90–60.30) |
| after | 35.44–116.91 | 6.69 (2.91–11.79) | 4.79 (2.03–6.73) | 10.65 (6.20–17.00) | 22.60 (9.33–54.22) |

Speed, tick count and mode matched in every recorded frame across the two
builds. The measured p95 exceeded the 4 ms budget in both sets of runs.

The headless trace includes the pilot and 75 warm-up frames. Five replays
per build covered 11,250 ticks each. The load readings at the beginning
and end were about 97 and 84 before, 77 and 99 after. On frame 583, tick
10,968 increased the fine tile count from 76 to 77. Both skis took two
Newton passes with 540 station evaluations in total and no spray parcels.
Its median and maximum were 187 and 194 µs before, 179 and 779 µs after.
The largest single delay in the updated headless run was 93.55 ms on tick
10,433, where the same input took 198 µs at the median.

Ice showed a repeatable cost. In the same five replays per build (load
97 to 84 before and 77 to 99 after), 20 of 1,000
distinct ice ticks reached 12 passes on at least one ski. Their median
per-input time was 210 µs before and 207 µs after. The 291 four-pass ticks
took 86 µs both times. I kept the convergence criteria, iteration limits
and force summation order intact.

## First snow edits

I replaced 256 archive lookups on a new tile with one parent lookup for
the standard 4×4 spacing, skipped empty blocks and reused evicted cell
storage. Each range covers three runs of 1,024 first writes per phase.
Times are in µs.

| Phase | Before p50, load 42.76 | After p50, load 68.70 | Before p99 | After p99 |
| --- | ---: | ---: | ---: | ---: |
| Empty cache | 11.13–15.63 | 2.29–7.04 | 14.38–32.75 | 7.83–23.08 |
| Evict on write | 17.58–18.71 | 7.21–9.04 | 21.88–28.75 | 13.13–17.58 |

The worst empty-cache write increased from 38.17 to 53.63 µs. These timings
didn't justify changing which tiles exist before contact. A separate
three-run check of the committed example at load 87.59 gave empty-cache
medians of 3.17–13.38 µs and a worst write of 368.58 µs.

## Two skis

The paired [solver benchmark](README.md) used the same 60 cases in both
builds. Each case ran in consecutive processes with the order reversed
for alternate cases. Each process measured 30 runs of 160 ticks after
settling and warm-up, giving 288,000 ticks per build. The table shows
medians of the case percentiles in µs, the maximum over all ticks and
the median variance of the 30 run medians in µs². Loads span the readings
at the case boundaries. Other builds and tests ran on the same machine.

| Build | Load range | p50 | p95 | p99 | Worst | Variance |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| before | 50.73–96.88 | 116.75 | 294.88 | 503.73 | 91187.50 | 1956.81 |
| after | 50.73–96.88 | 111.10 | 293.65 | 488.29 | 73546.46 | 1948.36 |

The updated solver had a lower median in 50 of 60 cases and a lower
p99 in 36. Across those processes, user CPU time fell from 59.87 to
56.01 seconds, cycles from 167.4 to 159.4 billion and retired instructions
from 552.6 to 548.8 billion (load 50.73–96.88). Process counters from
`/usr/bin/time -l` include setup and warm-up.

The solver still misses the 60 µs median and 120 µs p99 goals.
I cached the pressure at each old track floor for the duration of a solve
and skipped strips above untouched snow. The same 59,520 per-ski records
from `solver_bench --trace` matched byte for byte. In a separate replay,
native and browser WebAssembly agreed on all 65,000 per-tick snapshot
checksums using the inputs and checksum fields from `xtask/src/web.rs`.
This checked the simulation in a browser harness, excluding rendering.

## Whole simulation

Each comparison used three warm-ups followed by 30 runs of 1,000 ticks per
case per build. The table gives before → after in µs. SD is the population
standard deviation of run means. Load readings are start and finish for
the five-case process. The first comparison used the original runs. The
next two used the saved binaries back to back in opposite orders to check
how sensitive the result was to machine load.

**Initial comparison**, load before 29.70 to 23.47, after 98.62 to 116.91

| Case | p50 | p95 | p99 | Worst | Run SD |
| --- | ---: | ---: | ---: | ---: | ---: |
| firm carve | 87.7 → 86.5 | 112.0 → 114.3 | 123.1 → 159.5 | 1446.2 → 666.4 | 1.3 → 4.2 |
| deep powder | 142.0 → 136.8 | 169.0 → 248.1 | 194.3 → 513.0 | 613.4 → 5350.2 | 3.6 → 32.1 |
| boilerplate ice | 97.9 → 112.1 | 166.8 → 518.2 | 217.6 → 3191.7 | 2808.8 → 105791.8 | 3.6 → 186.9 |
| repeated tracks | 91.8 → 94.4 | 117.6 → 590.6 | 165.9 → 7726.2 | 2997.5 → 78562.9 | 8.0 → 197.7 |
| tile boundaries | 75.0 → 79.8 | 118.2 → 496.0 | 176.9 → 4601.0 | 619.7 → 84304.7 | 3.9 → 223.2 |

**Updated binary first**, load before 94.68 to 74.41, after 84.31 to 94.68

| Case | p50 | p95 | p99 | Worst | Run SD |
| --- | ---: | ---: | ---: | ---: | ---: |
| firm carve | 94.8 → 176.3 | 277.5 → 377.2 | 417.6 → 873.9 | 7269.0 → 21315.1 | 22.0 → 42.4 |
| deep powder | 144.5 → 254.4 | 411.5 → 539.7 | 642.7 → 1076.8 | 7760.9 → 12156.4 | 42.8 → 37.0 |
| boilerplate ice | 105.2 → 234.3 | 251.6 → 590.8 | 379.7 → 1287.5 | 1325.8 → 20586.0 | 32.4 → 67.9 |
| repeated tracks | 102.0 → 216.0 | 294.8 → 463.8 | 483.4 → 1037.8 | 8598.8 → 17629.0 | 42.4 → 36.4 |
| tile boundaries | 76.2 → 134.4 | 189.0 → 473.6 | 340.8 → 1332.5 | 13713.7 → 18473.2 | 32.5 → 73.7 |

**Baseline binary first**, load before 81.72 to 104.36, after 104.36 to 87.59

| Case | p50 | p95 | p99 | Worst | Run SD |
| --- | ---: | ---: | ---: | ---: | ---: |
| firm carve | 107.4 → 136.9 | 293.5 → 296.5 | 1145.8 → 619.3 | 60138.9 → 19775.8 | 96.3 → 34.8 |
| deep powder | 149.4 → 202.0 | 412.1 → 453.0 | 503.6 → 682.7 | 3569.3 → 13698.7 | 33.7 → 27.2 |
| boilerplate ice | 138.2 → 159.1 | 394.0 → 366.8 | 730.4 → 631.8 | 17462.3 → 9019.5 | 53.5 → 24.1 |
| repeated tracks | 140.1 → 130.6 | 281.4 → 278.1 | 402.6 → 419.1 | 7554.6 → 4135.7 | 17.1 → 21.7 |
| tile boundaries | 110.7 → 108.8 | 213.9 → 253.3 | 312.2 → 383.1 | 2773.8 → 4727.0 | 9.9 → 13.7 |

In the first back-to-back whole-simulation comparison, the updated binary
ran first. It took 50.11 s wall time and 40.43 s of user CPU (load
84.31 to 94.68), with 98,342 involuntary context switches. The baseline
took 28.08 s wall time and 26.05 s of user CPU (load 94.68 to 74.41),
with 29,541 involuntary switches. This is evidence of contention.
It cannot identify what interrupted a particular tick. These runs
don't establish a whole-simulation speedup or compliance with the
4 ms p95 frame budget.

Reversing the order gave 36.27 s elapsed and 32.05 s user CPU before
(load 81.72 to 104.36), then 35.68 s and 32.98 s after (load 104.36
to 87.59). Peak resident memory was 10.42 and 10.58 MB respectively.
I counted tile creations in the headless trace. I did not instrument
individual heap allocations.

## Reproduce

Run capture once to populate the mountain cache. Save each run's CSV
before reusing its output directory. The diagnostic command groups by
input tick and writes `evidence/bench/*_ticks.csv`. Read the machine
load around each run and keep the standard benchmark separate from
diagnostic bookkeeping.

```sh
uptime
cargo xtask capture robot-mountain-links --size 3024x1964 --tier high --frames 600
uptime
cargo xtask bench --spikes --runs 5
uptime
cargo xtask bench
uptime
cargo run --release -p firn-sim --example solver_tiles
uptime
cargo build --release -p firn-sim --example solver_bench
target/release/examples/solver_bench --trace > target/solver-trace.csv
FILTER=skier/firm/carve/tracked /usr/bin/time -l target/release/examples/solver_bench
uptime
```

## Release checks

The baseline passed 80 tests and the updated simulation passed 81,
including a new eviction test. Both left the long soak ignored and
failed the same eight tests in `tests/skier.rs`.

- `edge_change_is_quick_and_light`
- `flat_skis_slip_and_edges_stop_them`
- `harder_snow_lets_go_sooner`
- `hockey_stop`
- `mirrored_input_gives_a_mirrored_run`
- `skidded_turns_hold_speed_down_a_steep_slope`
- `ten_linked_carves`
- `the_skis_answer_the_stick`
