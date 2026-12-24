# Firn · skier stability on drop 6

**Keep the separation between leg loading and edge steering. Hold off on shipping the current tuning.** The unchanged game test went from **0/11 to 7/11 passing**, including a clean 15 s no-stick run. The cost is reduced steering on some lines. Two patterns crash earlier, and four still fail overall. I would tackle leg and waist saturation next.

The early wag is a feedback problem. The legs shift pressure to push the body upright. The edge controller feeds that push back into the skis, sometimes steering the feet away from the falling skier. The late whip on the original neutral run follows loss of posture under load. Once the skis point far apart, their average gives both the controller and the test an unreliable heading.

## Real game, before → after

I ran the unmodified test on `817889b` and `8939125` with default settings. Each side has one deterministic 15 s script per pattern on the same mountain, sampled at 60 Hz. The scenarios share terrain and initial state. These counts cannot estimate a population crash rate.

```sh
nice cargo test --release -p firn-app --lib turning_does_not_spin -- --ignored --nocapture
```

The first five numeric columns are the game's printed values, including its rounding. **Falls** counts exits from Skiing. **First crash** comes from a separate matching 1 ms simulation replay, timed to the first ragdoll. A dash means it reached 15 s without a crash.

| Input | Skid ° | Spins | Across s | Chest ° | Falls | First crash s | After |
|---|---:|---:|---:|---:|---:|---:|---|
| no stick | 167 → 7 | 0.5 → 0.0 | 0.1 → 0.0 | 163 → 28 | 1 → 0 | 6.730 → — | Pass |
| hold 0.2 | 15 → 8 | 0.0 → 0.0 | 0.0 → 0.0 | 65 → 20 | 1 → 0 | 6.720 → — | Pass |
| hold -0.2 | 10 → 9 | 0.0 → 0.0 | 0.0 → 0.0 | 106 → 21 | 1 → 0 | 11.713 → — | Pass |
| hold 0.5 | 14 → 45 | 0.0 → 0.1 | 0.0 → 0.0 | 63 → 80 | 1 → 1 | 8.505 → 11.894 | **Fail** |
| hold -0.5 | 13 → 8 | 0.0 → 0.0 | 0.0 → 0.0 | 38 → 28 | 1 → 0 | 10.105 → — | Pass |
| hold 1 | 21 → 9 | 0.1 → 0.0 | 0.0 → 0.0 | 78 → 32 | 1 → 1 | 5.821 → 8.439 | **Fail** |
| hold -1 | 179 → 9 | 0.8 → 0.0 | 0.2 → 0.0 | 118 → 33 | 1 → 0 | 7.154 → — | Pass |
| wave 0.4 | 21 → 24 | 0.1 → 0.1 | 0.0 → 0.0 | 54 → 61 | 1 → 1 | 12.300 → 7.591 | **Fail** |
| wave 1 | 7 → 9 | 0.0 → 0.0 | 0.0 → 0.0 | 43 → 41 | 1 → 0 | — → — | Pass |
| tap 1 | 18 → 10 | 0.1 → 0.0 | 0.0 → 0.0 | 62 → 38 | 1 → 0 | 8.510 → — | Pass |
| tap -1 | 11 → 31 | 0.0 → 0.1 | 0.0 → 0.0 | 147 → 179 | 1 → 2 | 10.938 → 9.682 | **Fail** |

The aggregate test still fails. The tick replays show **10/11 → 4/11 actual crashes**. Baseline wave 1 spent 64 ms in Airborne and finished upright. The patched negative tap spent 321 ms in Airborne and then crashed, hence two reported falls. The revised 0.4 wave had 2 ms in Airborne, easily missed at 60 Hz. The four remaining failures deserve separate attention.

- **Hold 0.5** lasts 3.389 s longer but ends worse in both skid and chest. At 11.5 s lean is −22° against +23° wanted. Boot separation later reaches 170° in 3D.
- **Hold 1** lasts 2.618 s longer. At 8.4 s lean reaches +44° against +16° wanted, then the left binding releases. The game's angles alone would pass.
- **Wave 0.4** crashes 4.709 s earlier. By 7.0 s lean is −23° against −3.6° wanted and keeps growing to the 1.35 rad fall threshold.
- **Tap −1** crashes 1.256 s earlier. The chest turns from 33° off the skis at 9.15 s to 163° by 9.45 s across a flight and landing. By 9.50 s the torso's up axis has a dot product of only 0.11 with the snow normal. Holding the burial estimate constant through flight in a separate experiment failed to rescue it (9.655 s).

## What changed on snow

**Quieter going straight.** On the original line over [1,4) s, the sum of absolute changes in horizontal chest angle fell from 155.5° to 16.6°. The standard deviation of lean fell from 2.54° to 0.90°, requested edge from 4.60° to 0.68°, and chest from 10.95° to 2.12° (600 samples per run, every 5 ms). At 1.400 s the revised edge request was +0.31° and the snow pushed 20 N right. By 15 s the skier reached 20.8 m/s and travel pointed 7.4° right of the starting heading. The later terrain still moves the rider around.

I repeated neutral at east offsets −5, −1, 0, +1 and +5 m with heading, weather and speed unchanged. All five baseline starts crashed by 8.228 s. All five revised starts stayed upright through 15 s, though three briefly entered Airborne. Across these five starts, mean ± population SD of the peak absolute chest angle over [1,4) s went from 30.12 ± 1.19° to 9.53 ± 0.54°. In the snow plane it went from 13.50 ± 0.76° to 1.80 ± 0.29°. The five lines include the original. None tests a different weather preset.

**Uneven steering.** Horizontal direction of travel at 4 s relative to spawn, positive right, in the tick replays. The stick steps at 1 s.

| Stick | −1 | −0.5 | −0.2 | 0 | +0.2 | +0.5 | +1 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Before ° | −17.1 | −16.9 | −14.4 | +1.2 | +10.8 | +24.0 | +45.2 |
| After ° | −25.9 | −12.6 | −8.8 | +3.2 | +6.4 | +6.8 | +22.3 |

The signs are correct, but medium right barely separates from light right. For +0.5 the left ski initially tips the other way (−4.1° at 1.2 s, +8.6° by 1.4 s). The player may feel a delay. Changing the path also changes which bumps the skier hits, so some survival gains may come from a better route.

## Diagnosis, strongest evidence first

For the tick measurements I used a temporary probe with the cached world. It used the app's spawn (drop index 5, x 2850, z 100, 2.5 m/s), preset 0 including wind, AllMountain, SkilledLegs, ExtendFlex and the same 60 Hz stick schedule in 1 ms Sim steps. I stepped through `floor((frame + 1) × 1000/60)` ticks cumulatively, draining marks and checking `Sim::fall()` after each step. I logged the controller's intermediate demands and both ski reports through the first ragdoll. I use positive right throughout. The app trace prints the opposite sign for horizontal skid and chest. The trace labels a frame with its start time but reads the state *after* stepping. For example, its 1.4 s row is approximately tick 1416. The following times are simulation times. Horizontal chest is the signed angle from summed boot forwards to upper forward. Snow-plane twist uses `atan2(upper_forward · sense.right, upper_forward · sense.heading)`.

### 1. Fast weight transfer fights the slower edge correction

In `Controller::drive`, a leftward balance error sends the support point left to push the torso right. The same transient push then gets two thirds of the weight in the edge calculation (58 kg torso and pelvis, 29 kg boots and legs). The opposing acceleration demanded of the feet gets one third, and the opening-edge rule can clip even that.

`total = (58/87) × (y − load_at)/z + (29/87) × side_push/gn`

Here `y` is the sideways offset of the body, `z` its height, `load_at` the requested support point and `gn` gravity normal to the slope. This works poorly when a buried ski resists lateral motion through its side as well as its tilted base. The angle-to-force fit in `Bite` omits the bristle and plough terms of `ski/solver.rs`. The controller uses the *unclamped* body push in that mixture, too.

**Measured.** At 1.400 s with no stick, lean was −0.87° against +3.92° wanted and relative speed was −0.213 m/s. The support request hit −0.171 m. The body term was +0.151. The feet requested −1.00 m/s², about −0.12 after dividing by normal gravity. The weighted sum was still positive at about +0.061. Target edge +4.47°, measured left ski +4.66°, combined snow force **126 N right**, ski yaw +0.27 rad/s against −0.19 wanted. By 1.700 s the skier leaned −5.59° and the left ski was at −9.37°. Negative lean troughs recur around 1.7, 2.9 and 4.0 s, about 1.2 s apart. The boots are following a bad request reasonably closely.

In 600 samples at 5 ms spacing over [1,4) s, the requested support was within 1 mm of either limit 372 times. In 221 of those, the filtered edge command and requested side acceleration of the feet had opposite signs. Opposition alone can be intentional. The stronger evidence is the controlled comparison below. At 1.400 s the two ski reports give 72 N of shear/grip toward the right out of 127 N of lateral reaction in their local frames. At 1.600 s those numbers are +70 N and +27 N even though both edges have rolled negative. A sign reversal of the commanded roll does not instantly reverse the snow force. These totals include other contact effects. I suspect the sidewalls add to the overshoot. These data do not isolate their exact contribution.

### 2. Ski steering amplifies the visible wag

The stance controller braces posture against the feet, then adds steering on both boots. The reaction goes into the body.

**Measured.** At 1.400 s the steering term was −9.85 N·m per boot, nearly cancelling the upper servo's 19.5 N·m correction about the normal. The filtered deep-snow factor was only 0.008 even with the loaded edge 44 mm down. The model treats this much of the run as a piste, then increases steering gain up to 2.36× in deeper snow. Removing yaw gains roughly halved early chest motion but barely changed the lean oscillation or time to failure. This experiment also removed individual yaw damping, so it does not isolate the two yaw gains. The horizontal projection exaggerates actual yaw when the torso is bent downhill. Over the same early interval with a 31° horizontal peak, the peak measured in the plane of the snow was 14°.

### 3. Loss of posture under load precedes the final whip

The controller allocates waist torque from requested leg forces and estimated carried weight before `Skier::leg` applies limits and travel stops and before the actual waist spring acts. I suspect the resulting difference in torque spins the light pelvis. A second problem follows when the skis diverge. `Controller::feel` projects the sum of the boot forward vectors onto the slope and normalizes it. Small rotations can then swing the whole balance frame around.

**Measured on the original no-stick run.** Force error is the norm of requested minus delivered left leg force. Angular speed is the magnitude of pelvis spin. The last column isolates its signed component around the terrain normal, positive right.

| Time s | Total normal load N | Force error N | Angular speed rad/s | Yaw rate rad/s |
|---:|---:|---:|---:|---:|
| 5.880 | 1,811 | 0 | 0.52 | +0.19 |
| 5.920 | 2,861 | 324 | 7.08 | −2.45 |
| 5.980 | 1,228 | 939 | 20.89 | −6.31 |
| 6.000 | 500 | 2,130 | 21.42 | −6.40 |

At 5.920 s a joint was at its limit and the waist requested 281 N·m against a 260 N·m cap. In one experiment I computed the waist reaction from delivered hip moments and joint pull. That kept the yaw rate at +0.47 rad/s at 6.000 s. The early wag remained and the skier still crashed later. The paths diverge, so the experiment cannot establish a unique crash trigger.

**The apparent reversal.** From 6.650 to 6.690 s the boots went from 83° to 141° apart in 3D. Their combined horizontal heading went from +33° to +175° while travel changed by only 0.24°. The chest itself moved from about −25° to −58° relative to spawn in those 40 ms. That is a fast twist, but the collapsing ski reference accounts for much of the apparent reversal.

The projected sum was just 0.18 long out of a possible 2 in the horizontal plane at 6.680 s and in the snow plane at 6.690 s. The signed foot spacing in the rotating frame went from +0.33 to −0.26 m. At 6.700 s the waist requested 1,983 N·m. At 6.730 s the left binding released. The other baseline script with extreme skid, hold −1, also showed divergent boots (158° apart by 7.100 s) and a sign flip in foot spacing before a binding release at 7.154 s. Neither measurement establishes repeated full-body spins.

## Isolation runs

One deterministic no-stick replay each. Peak absolute values sampled every 5 ms over [1,4) s. Each row starts from baseline except the explicitly combined row. These probes are diagnostic changes only.

| Change | Lean ° | Edge command ° | Chest ° | First crash s |
|---|---:|---:|---:|---:|
| Baseline | 6.85 | 10.34 | 31.03 | 6.730 |
| Wind off | 6.74 | 9.92 | 30.61 | 7.010 |
| Disable quick press, slow press and tail trim | 6.99 | 10.33 | 31.04 | 6.747 |
| Lower balance gains to 3 and 0.05 | 10.98 | 13.77 | 26.55 | 6.758 |
| Both yaw gains zero | 6.69 | 9.38 | 15.13 | 6.673 |
| Waist from delivered torques | 6.88 | 10.25 | 30.66 | 8.582 |
| Use y/z instead of (y − load_at)/z for edge only | 2.46 | 1.39 | 10.27 | 12.240 |
| Remove opening bound and sidecut arc floor | 2.20 | 5.52 | 25.50 | ≥15 |
| Both edge changes | 3.36 | 1.86 | 11.11 | ≥15 |

With centered stick the arc floor is already zero, so the opening bound matters even in neutral. Both edge changes together still gave a 50° chest peak later. Applying them unconditionally with the original turn demand led to crashes on five of the six steady nonzero holds. Both full holds exceeded 42° lean in the first four seconds and crashed by 6.554 s. That is why I reduced the soft-snow turn demand in the patch. The seven controller-free sled tests passed on simpler surfaces. They cannot rule out problems with mountain contact.

## Fixes in the order I would try them

1. **Separate load transfer from edge steering when the skis sink.** Start here because it calms the first oscillation on the same ground with the same input. Keep the quick shift of force between legs. Fade its contribution out of the slower edge request, allow the feet to come back under the skier, and ease the common steering torque. Budget the turn for the grip available in soft snow. The main risk is dull steering. Test signed response as well as survival.
2. **Plan the waist and both legs together against achievable forces.** Predict the force after leg limits and stops, reserve room for the waist, and reduce lower-priority steering before posture control saturates. Allow flexion ahead of abrupt increases in load. The waist experiment above delayed the neutral crash but did little to the wag. Taking too much torque away from the boots could make the skier miss a needed edge change.
3. **Preserve a usable heading when the skis disagree.** Track each boot's pitch and yaw separately. When the projected sum is short, carry the last sound frame forward using measured spin and the changing terrain normal. Regain the measured frame continuously. Use the existing differential torques to oppose divergence earlier. This should keep the support axes from swapping during a split. Holding a stale heading too long could spoil an intentional pivot. This cannot undo the preceding loss of balance.
4. **Replace the depth proxy with a measured force response.** Compare short windows of achieved lateral force, edge angle, load and sideslip for each ski. Account for the response delay and suspend updates on light skis. This should recover more steering range where the snow can carry it. A noisy estimator could recreate the oscillation. Include hard stops, traverses, turns both ways, crests, landings and different starts in validation before fitting gains.

### Experiment on this branch

I chose a 60 ms filter on the larger of the two underfoot edge depths, blending from 8 to 24 mm around the skis' 18 mm thickness. The existing float estimate only starts at 40 mm and reaches full strength at 160 mm. As a check on the distinction, the cached snow profile at the start needs about 1.71 kPa for 18 mm of first compression. The settled powder plane needs 1.15 kPa, soft groomed 833 kPa and firm groomed 3,123 kPa. Dynamic pressures on moving skis can differ. One edge can also dig deep on a firm turn, so this signal is imperfect.

At full burial the body term for choosing edge is y/z. Actual leg loading still uses the quick balance correction. The opening-edge and minimum sidecut angle constraints fade out. For a turn, the stick asks for a fraction of a conservative lateral budget on top of the force needed to hold the line. I used 0.45 rad in place of 1.20 rad to calculate this budget. It leaves the original authority to hold a traverse and correct balance. The controller can still request more roll to recover. Common ski steering falls to 0.5 times the base gains, retaining the individual yaw damping. The blend backs out as deliberate pivot increases. Raw bypasses it.

The patch changes muscle requests only. It keeps the snow solver, joint limits, crash rules and the hard-stop-only pole rule intact. I added three defaulted tuning fields (`sidewall_depth`, `bank_edge`, `bank_steer`) and a private defaulted controller state (`buried`). Existing named tuning files can omit the fields. Exhaustive Rust struct literals and positional serialization may need updating. No snapshot or input fields changed. No new dependency or unsafe block.

## What the game test misses

- Count entry into Crashed separately and track flight, landing and recovery. The current test counts the transition from Skiing to any other mode as a fall and resets spin history. The simulator itself waits over 120 ms without contact before showing Airborne.
- The test fails above 60° skid, above 70° chest or on a reported fall. Across measures seconds with more than 60° of skid. `spins` and `across` are printed only. The spin count is the largest absolute running sum of signed wrapped skid changes, so reversals cancel. Skid and across also skip horizontal speeds below 2 m/s. Add total angular travel and peak rates, along with a quietness check on a nearly straight start.
- Both angles use horizontal projections. Track their lengths, both boot vectors separately, rotation about the snow normal, and torso tilt. Retain the visible angle even when the reference is unreliable. A player sees the flailing. A frame every 16.7 ms also misses short peaks.
- The test can reward barely steering. Pair survival with signed path response, response time, turn size, speed control and edge changes. Include both directions, several start lines and snow conditions. Fifteen seconds on one drop cannot settle the feel of a full run.

## Regression checks

I added two tests in `crates/firn-sim/tests/skier.rs`, both on a 31° settled powder plane at 2.5 m/s, sampling all 4,000 ticks per start. On the original controller a −0.005 rad initial heading error with zero stick gave 22.56° peak edge request and 25.59° snow-plane chest twist. It failed on the first side. With the patch both ±0.005 rad starts gave 0.46° and 0.25°, below the new 5° limits. From straight down, one second neutral then three at full stick turned travel 21.55° in each direction. The tests check the absence of pole force and outside assist throughout. The separate tick probe checked those same vectors on all 11 revised scripts through crash or timeout. The existing momentum and assist test also passed, detecting up to 72 N·m in Training Wheels and 0 in Skilled Legs.

### Verification and existing failures

Formatting and workspace Clippy with warnings denied passed. The full release simulation suite finished with 83 passing, 8 failing and 1 ignored. Both new checks passed. The ignored test is the ten-minute-per-seed soak.

```sh
nice cargo fmt --all
nice cargo fmt --all -- --check
nice cargo clippy --workspace --all-targets -j 2 -- -D warnings
nice cargo test --release -j 2 -p firn-sim --no-fail-fast -- --test-threads=2
```

I restored the original controller and tuning temporarily and reran the original skier tests for comparison. The same eight assertions failed in both builds. I left their limits intact.

| Check | Observed in both builds, rounded |
|---|---|
| Edge change | Lightest load on first change 0.91 of body weight, above 0.8 |
| Sideslip | 0.37 m/s after release |
| Grip order | Soft groomed 0.88 of weight vs hardpack 0.89 |
| Hockey stop | 71.3 m |
| Mirror | 7.37 mm separation |
| Steep skidded turns | Fell at 14.465 s |
| Linked carves | 6 turns |
| Stick response | First motion at 56 ms, 90% at 1,051 ms |
