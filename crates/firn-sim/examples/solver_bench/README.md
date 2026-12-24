# Two-ski solver benchmark

The exact solver missed the 2× goal. On an Apple M2 Max, the median of 60 case medians fell from **124.79 to 99.56 µs** (1.25×). The median of the individual speedup ratios was 1.22×, ranging from 1.10× to 1.48×. Every case had a lower paired median. Median run-to-run variance was 3.02 µs² before and 3.00 µs² after.

The stage 2 sled median fell below 120 µs, but 12 of 30 sled cases remain above that threshold. Across both rigs, none met 60 µs p50 and 21 of 60 met 120 µs p95. Straight tracked ice had the highest p95 at 1,256 µs for the sled and 725 µs for the skier. Powder had the highest surface median. The worst individual tick increased to 28.70 ms on a fresh powder sled carve. Wall time includes preemption. These measurements cannot certify a frame budget.

## Timings

The paired comparison covers 288,000 timed ticks per build on macOS, Rust 1.100.1, workspace release profile. Across paired processes the optimized version retired 18.6% fewer instructions and used 17.5% fewer cycles. Each percentile column below summarizes the median of that case statistic. Worst is the maximum over the group.

### Median case timings in µs

| Group | Cases | p50 before → after | p95 before → after | p99 before → after | Worst before → after | Case p50 <120 µs before → after |
|---|---:|---:|---:|---:|---:|---:|
| All | 60 | 124.79 → 99.56 | 183.69 → 147.50 | 252.79 → 207.90 | 7504.54 → 28695.33 | 28 → 41 |
| Sled | 30 | 141.04 → 112.27 | 183.83 → 148.90 | 227.46 → 202.58 | 6536.92 → 28695.33 | 12 → 18 |
| Skier | 30 | 118.52 → 96.40 | 182.52 → 135.40 | 309.85 → 236.94 | 7504.54 → 11289.00 | 16 → 23 |
| Firm | 12 | 109.67 → 88.81 | 140.15 → 118.52 | 175.54 → 150.73 | 909.00 → 1721.62 | 9 → 12 |
| Soft | 12 | 112.58 → 90.29 | 141.65 → 119.31 | 174.77 → 141.15 | 1224.96 → 3524.33 | 10 → 11 |
| Ice | 12 | 117.83 → 96.56 | 189.75 → 150.44 | 337.46 → 229.71 | 6536.92 → 2965.46 | 6 → 10 |
| Powder | 12 | 220.98 → 180.90 | 309.08 → 265.02 | 510.27 → 397.96 | 3320.25 → 28695.33 | 0 → 0 |
| Crust | 12 | 126.94 → 101.73 | 187.10 → 146.10 | 265.90 → 216.79 | 7504.54 → 11289.00 | 3 → 8 |
| Fresh | 30 | 123.42 → 99.56 | 166.44 → 126.56 | 238.29 → 194.21 | 7504.54 → 28695.33 | 14 → 22 |
| Tracked | 30 | 126.73 → 103.38 | 197.88 → 172.12 | 257.52 → 217.65 | 6536.92 → 11289.00 | 14 → 19 |

The [before](before.csv) and [after](after.csv) tables give every case, including the worst tick and the variance between runs. For this paired comparison I used `FILTER` with a complete case name and ran both binaries consecutively. The original ran first on even-numbered cases starting at zero, the optimized binary first on odd cases. The last four columns are process counters from macOS `/usr/bin/time -l`. They include setup and, for tracked cases, preparation of fresh snow. All timing percentiles in the other columns cover only the measured ticks.

The shared M2 Max also ran each entire matrix in a single process at separate times. Those [original](unpaired-before.csv) and [optimized](unpaired-after.csv) runs are retained to show the impact of contention. The median of case medians rose from 114.23 to 134.25 µs, with median run variance increasing from 0.88 to 42.89 µs². Involuntary context switches rose from 3,227 to 62,608 even as retired instructions fell from 635.27 to 518.00 billion. I used the paired comparison to reduce the gap in time between matching cases. Neither comparison removes scheduling noise. No slow ticks were excluded.

## Reproduce

Run on a quiet machine from the repository root. These examples only use a clock in the benchmark executable.

```sh
cargo run --release -p firn-sim --example solver_bench > timings.csv
cargo run --release -p firn-sim --example solver_bench -- --trace > trace.csv
cargo run --release -p firn-sim --example solver_convergence > convergence.csv
```

The instrumented baseline is `a765747`. Run the same trace command on that revision and use `cmp` on the CSVs. The timing command defaults to 30 runs. Set `FILTER=skier/ice/straight/tracked` for one case or `RUNS=3` for quick profiling. The filter matches a substring. The tracked case always generates its first pass, even when filtered.

### What a case measures

* Two skis on a 90 kg free sled on the flat, or the full skier on a 15° plane with skilled leg assistance. Carver on the sled, All Mountain on the skier, Powder on both for Cold Powder. The five planes use the stock presets including 1.5 m of powder and breakable crust.
* Straight, carve and skid describe inputs. The sled starts at 0°, 45° and 12° of edge at 12, 7 and 12 m/s respectively. The skier starts at 12 m/s with steering at 0, 0.65 or 1. Skid adds 5 m/s lateral speed to both rigs and full left trigger on the skier. The skier is still entering the turn during measurement. Actual edge hold varies across surfaces.
* Fresh starts with empty tiles. Tracked relaunches from the same position with the tiles from a 496 tick pass. Each relaunch starts with new ski memory and empty spray. This models crossing existing tracks, without waiting for airborne snow to settle.
* Each case runs 320 ticks at 1 kHz before cloning the checkpoint. Each clone runs 16 warm ticks and 160 timed ticks. Timings include a complete two-ski step with spray and, for the skier, controls and body dynamics. They exclude cloning, trace recording and counting. There is no rendering, terrain streaming or browser runtime.
* Per case, each timing percentile uses nearest rank over 4,800 ticks. The CSV also gives the worst tick, min and max of 30 run medians and their population variance in µs². The runs repeat identical inputs, so this measures timing noise. A median across cases weights cases equally and is distinct from a percentile of pooled ticks.
* Iterations are mean Newton passes per ski per tick, including cuts and retries. The sled shares one solve. The skier has two independent foot solves, so double the per-ski value for total passes. Samples count actual longitudinal station evaluations summed across both skis, including convergence checks and rejected attempts. They do not count the three transverse strips separately.

## Where the work went

Before optimization, macOS `sample` attributed 1,739 of 2,479 sampled solver stacks under the measurement call to contact evaluation. There were 2,873 samples in the loaded executable. I focused on repeated contact and beam work and preserved floating-point operation order within every accumulated force.

Each row below is a separate run of the release binary at that revision with `FILTER=firm`, 12 cases × 30 runs × 160 timed ticks = 57,600 ticks. Times and population variances are medians of the 12 case statistics. Instruction and cycle counts cover the entire process in billions, including setup. The change column is relative to the preceding row. Timings are much noisier than instruction counts. Small differences do not establish a speedup.

| Commit | Change | p50 µs | Variance µs² | Instructions, B | Change, B | Cycles, B |
|---|---|---:|---:|---:|---:|---:|
| `a765747` | Instrumented baseline | 145.65 | 71.11 | 103.52 | — | 29.31 |
| `f9659e0` | Reuse Newton workspace and totals | 139.17 | 55.13 | 101.98 | -1.54 | 28.42 |
| `3ff2d04` | Reuse beam interpolation and bounds | 105.77 | 3.55 | 97.09 | -4.90 | 26.73 |
| `a6dafa5` | Skip zero terms in contact assembly | 101.96 | 1.68 | 90.80 | -6.28 | 25.67 |
| `5a092f3` | Project only adjacent nodes | 97.85 | 1.55 | 86.60 | -4.20 | 25.37 |
| `ecc9bed` | Assemble stiffness only for Newton steps | 97.21 | 1.88 | 86.26 | -0.34 | 24.53 |
| `49e250c` | Sum load and friction during evaluation | 97.27 | 3.90 | 86.23 | -0.03 | 26.49 |
| `4fb4dcf` | Share pressure with the edge | 100.35 | 9.21 | 87.05 | +0.82 | 25.59 |
| `bdd74f9` | Share frames on equal normals | 100.44 | 5.89 | 86.04 | -1.01 | 24.45 |
| `85f659b` | Reuse adjacent fresh endpoints | 100.02 | 15.20 | 85.83 | -0.21 | 24.99 |
| `a013fc7` | Restore coarse cells and remove deposit buffer | 94.31 | 1.00 | 85.13 | -0.70 | 23.48 |
| `13bff9b` | Accumulate band rows locally | 89.96 | 1.40 | 85.47 | +0.34 | 22.83 |
| `abe1c2c` | Bound spring return on old tracks | 89.50 | 1.68 | 84.67 | -0.80 | 22.62 |
| `52e8fdc` | Refresh station geometry in place | 89.25 | 1.33 | 83.57 | -1.11 | 22.46 |
| `47cee19` | Isolate and test contact bound | 90.06 | 4.50 | 83.58 | +0.01 | 23.20 |

The largest measured instruction reductions came from sparse contact assembly (6.28 billion), reusing interpolation and bounds (4.90 billion), and projecting only adjacent nodes (4.20 billion). The unusually high variance on the first two builds makes the early timing drop a poor estimate of the gain from interpolation alone.

The sparse assembly uses the beam's fixed layout. A node's first two unknowns bend and the third twists. Eliminating structural zeros and restricting the projection to adjacent nodes removes repeated products without changing the order of the remaining sums. The endpoint optimization shares a pressure sample only at exactly equal depths. General loading still handles crust, debris and reloading. A regression compares the fresh path against the general integral on all ten presets.

The intermediate edge specialization was superseded by the general endpoint reuse. The register and branch experiments that split off short factor rows, delayed slice slopes or added extra strip shortcuts did not consistently improve timings and were discarded. The table measures cumulative builds, so it cannot isolate small effects from changes in compiler layout or shared machine load.

### Allocation check

macOS allocation history with `MallocStackLoggingNoCompact=1`, `RUNS=1` and `FILTER=firm` captured the first 11 completed cases, six sled and five skier, on each build. Filtering allocation stacks to `step_body` under the benchmark's measurement call excludes constructing and cloning the rider. It includes the 16 warm ticks per clone, for 1,936 two-ski ticks. This is a targeted sample, not a heap profile of every surface.

| Source | Baseline | Optimized |
|---|---:|---:|
| Totals, saved state and Newton workspace | 8,448 | 0 |
| Undo vector growth after cloning | 22 | 22 |
| Spray vector growth | 22 | 22 |
| New tiles and dirty storage | 20 | 20 |
| Total heap allocations per two-ski tick | 4.397 | 0.033 |

The same instrument saw each original workspace allocation site 2,816 times. That is three allocations per ordinary sled tick or six per skier tick. The optimized solver keeps a workspace per ski. Growing persistent storage can still allocate. Spray deposits now revisit their weights in order without a temporary vector. Peak process footprint in the two single-process runs was 9.22 MB before and 9.16 MB after.

## Numerical checks and observations

The baseline and each retained optimization produced byte-identical round-trippable CSV traces on the M2 Max. The full trace contains 60 × 496 ticks × 2 skis = 59,520 data rows. Maximum absolute and relative differences were both zero, including poses, forces, torques and snow mass in the tiles, air and ski queues. Pass counts and station counts agreed too. There are no approximations or tuning changes. The added `Ski::samples()` counter is observational.

Full CSV SHA-256 is `f5d6d986cb47a308fc535afda8649e52b020a842514f58c4e0f74b5e584d47b7`. The [per-case checksums](trace.csv) include the CSV header and its 992 rows with LF endings. The full baseline can be regenerated from the instrumented commit. This checks the recorded quantities, not the contents of every snow cell.

The following behaviors occur on the baseline too. I left their physics unchanged.

* Straight tracked ice costs 24.04 shared passes per sled tick and 18.27 passes per skier foot on average. One ski reaches 119 passes including retries and the maximum reported residual in that skier case is 22.29 N. The report reflects the final substep. This is a timing risk even when half the ticks are inexpensive.
* At 45° the ice sled slips sideways by about 0.66 m/s on the first pass, compared with 0.02 m/s on firm snow. The large spread of arc radii in the longer towed runs is consistent with losing the edge. It makes those means poor estimates of a steady radius.
* The straight powder sled averages 1,338 N of absolute vertical force per ski on the second pass versus 796 N on the first, over 160 ms. Static weight would be about 441 N per ski. This short window includes settling and cannot distinguish a transient from a force error.
* The crust breaks for the edged sled but stays intact in the short skier runs. The turn labels are requested inputs, so these runs do not cover every rider and surface in sustained clean carving.

Formatting and workspace Clippy with warnings denied passed. The full `firn-sim` suite reported 70 passes and one failure. `thousand_crashes` at `tests/crash.rs:210` timed out with detached skis in trials 509 and 879. A separate build of unmodified `ecf648d` reproduced both failures with identical slope, friction and velocity output. Test thresholds are unchanged.

## Resolution check

I kept 1 kHz, 20 mm slices and eight elements per end. The [105 sled runs](convergence.csv) vary one setting at a time. Each setting covers soft and firm groomers, ice, cold powder and crust at 30°, 45° and 50°. The 90 kg Carver sled uses the stage 2 tow speed for four seconds. Each run gives 20 consecutive 100 ms radius estimates in the last two seconds, their population standard deviation, and the maximum magnitude of the combined two-ski force over both the full run and the last two seconds. Peaks use reported tick averages. One deterministic run per configuration measures sensitivity to resolution, without timing claims.

Entries show counts under the SPEC limits relative to the default. The additional late peak check separates startup from the turn. The radius calculation follows the existing sled test. A large arc standard deviation means there was no stable turn to compare.

| Single change | Radius <2% | Peak <5% | Late peak <5% | Median absolute radius change | Median absolute peak change |
|---|---:|---:|---:|---:|---:|
| 2,000 Hz | 12/15 | 12/15 | 9/15 | 0.258% | 3.495% |
| 500 Hz | 8/15 | 7/15 | 8/15 | 1.120% | 5.498% |
| 10 mm slices | 12/15 | 15/15 | 13/15 | 0.250% | 0.135% |
| 25 mm slices | 14/15 | 15/15 | 12/15 | 0.213% | 0.249% |
| 30 mm slices | 11/15 | 15/15 | 12/15 | 0.338% | 0.320% |
| 16 elements per end | 15/15 | 15/15 | 14/15 | 0.040% | 0.344% |

Both coarser spacings meet all three checks on all six groomed turns. The 25 mm result misses the radius criterion on ice at 45°, where the default itself averages 53.82 m with 112.78 m arc standard deviation. The 30 mm spacing also misses in cold powder at 30° by 3.33%. Neither establishes convergence across surfaces. At 500 Hz five of six groomed turns miss the full peak criterion even though all six radii pass. At 1,000 versus 2,000 Hz all six groomed turns pass radius and full peak, but the ice and powder results still warrant caution. These runs do not establish convergence for the skier or landings.
