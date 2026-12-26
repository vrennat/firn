# Firn skier motion · capture notes

These are Codex's notes from the audit of 2026-12-25, with the steps for `main` added
by Claude. The [findings](../README.md) are one level up. Paths below start at the
root of the repository.

## Run it on `main`

[main.patch](main.patch) fits `main` at `145e0b7`. Use a separate copy, never your
working tree. The numbers of the park's lanes changed after the audit (Table Line is 8,
not 7, and Big Air 11, not 9), so use the plans that end in `-main`.

```sh
bundle="$PWD/docs/audits/skier-motion/repro"
git worktree add --detach ../firn-audit-probe 145e0b7
cd ../firn-audit-probe && git apply "$bundle/main.patch"
cargo build --release --locked -p firn-app --bin firn-app --bin contacts
out=$(mktemp -d) && mkdir "$out/check" "$out/film"
cp "$bundle/probe-main.txt" "$out/check/plan.txt"
target/release/firn-app --capture probe --out "$out/check"
target/release/contacts "$out"/check/*/
python3 -I "$bundle/summary.py" "$out/check"
mkdir "$out/glide" && cp "$bundle/probe-glide.txt" "$out/glide/plan.txt"
target/release/firn-app --capture probe --out "$out/glide"
TEST_HILL=1 SKI=Carver target/release/contacts "$out/glide/skiShort"
cp "$bundle/examples-main.txt" "$out/film/plan.txt"
target/release/firn-app --capture motion --size 480x480 --tier high --out "$out/film"
```

The `TEST_HILL` line writes `snowNear.tsv`, the height of each part of the skis over the
snow. [summary.py](summary.py) prints one line per case. On the audit's own snapshot it
gives the audit's numbers: knees −43.3 cm at frame 207 in `late`, 44.6 cm and 151.3° in
`rock`, 78.2 cm in `xl35`. For that check Claude used `dca46b5`, saved within a minute
of snapshot D. It was recorded on the development branch `wip/main-fidelity`.

## Identify the baseline

These are December 25, 2026 snapshots of a shared, changing working directory based on `111923587a62846e07c37f1e9c14c52d771dc341`. The commit alone cannot reproduce the exact local files. Use the clips and tables here as the visual and measured baseline. The manifests identify the original inputs before adding the diagnostic harness. They, `measurements.tsv` and `glide.tsv` are not in Git. They are with the clips on the test Mac.

| Snapshot | Time in Chicago | Purpose | Inputs |
| --- | --- | --- | --- |
| A | 09:16 | Wide coverage of moves, gear and perspectives | [Clip list](../clips.tsv) |
| B | 10:01 | Follow-up views and switch checks | [Clip list](../clips.tsv) |
| C | 10:20:17 | Main findings, timing variants, selected replays | `capture-C.sha256` |
| D | 10:43:45 | Rechecks, all ten looks, new Carver geometry and glide comparison | `capture-D.sha256` |

The diagnostic patch is for a disposable copy of C or D. It adds capture modes and a separate mesh probe. It exposes existing modules to that probe. It does not change the animation, simulation or game in the shared checkout. On later sources, first check that the patch still applies. A rerun on a revised engine is a comparison against these results.

## Reproduce the audit on its own snapshot

From the root of a matching source tree, with these notes present, make a separate copy. Set `bundle` to the absolute path of these notes if the evidence sits elsewhere. The commands below use the workspace lockfile and a local Cargo target.

```sh
bundle="$PWD/docs/audits/skier-motion/repro"
work=$(mktemp -d)
mkdir -p "$work/src" "$work/check" "$work/film" "$work/glide"
cp -R Cargo.lock Cargo.toml rust-toolchain.toml crates xtask data assets "$work/src/"
cd "$work/src"
git apply --check "$bundle/baseline.patch" && git apply "$bundle/baseline.patch"
export CARGO_TARGET_DIR="$work/target"
cargo build --locked -p firn-app --bin firn-app --bin contacts
app="$CARGO_TARGET_DIR/debug/firn-app"
contacts="$CARGO_TARGET_DIR/debug/contacts"

cp "$bundle/probe.txt" "$work/check/plan.txt"
"$app" --capture probe --out "$work/check"
"$contacts" "$work/check/late" "$work/check/grabspin" "$work/check/rock" "$work/check/xl35"
PROP=13 "$contacts" "$work/check/railExtra"
PROP=rock "$contacts" "$work/check/rock"

cp "$bundle/probe-glide.txt" "$work/glide/plan.txt"
"$app" --capture probe --out "$work/glide"
TEST_HILL=1 SKI=Carver "$contacts" "$work/glide/skiShort"
TEST_HILL=1 SKI=Carver CLOSE=1 "$contacts" "$work/glide/skiShort"
TEST_HILL=1 "$contacts" "$work/glide/skiMid"
TEST_HILL=1 SKI=Powder "$contacts" "$work/glide/skiLong"

cat "$bundle/examples.txt" "$bundle/examples-glide.txt" > "$work/film/plan.txt"
"$app" --capture motion --size 480x480 --tier high --out "$work/film"
```

The probe runs with no GPU. Motion capture needs a graphics device. It writes numbered PNGs. Keep probe and film outputs in different directories because each mode creates fresh tables. Each trial starts at frame 0 even when the film starts later. Weather, controls, gear and spawn come from the case. The capture used the game's animator, terrain, simulation and renderer. Inspection cameras follow specified joints. They can crop the scene, especially during crashes.

## Plans

- [probe.txt](probe.txt) contains 35 scripted checks. [probe-glide.txt](probe-glide.txt) adds the three ski presets. [examples.txt](examples.txt) and [examples-glide.txt](examples-glide.txt) select a short set of films.
- [probe-all.txt](probe-all.txt) and [film.txt](film.txt) list the C trials and views. [probe-D.txt](probe-D.txt) and [film-D.txt](film-D.txt) cover D. Local input recordings are omitted. The corresponding plan rows are commented out with a placeholder. Replay names in the clip list are aliases.
- Each row gives the case ID, scenario, first and last frame inclusive, stride, camera, look, and animation sampling rate. The case ID is the output directory name. The [clip list](../clips.tsv) maps film IDs to scenarios.
- For instance, `air,7,2,0,0,0,4,99` runs the park robot on track 7, feature 2, with Truck Driver held through landing. The last number is the robot's release parameter in seconds. Replacing 99 with 1.783333 or 1.800000 gives the neighboring cases in the report. The simulator can act between displayed frames.
- For other probes set `LOOK` to the look column and `SKI` to Carver, Powder or AllMountain. The default is look 0, AllMountain, Near detail. Set `CLOSE=1` for the Close mesh. Values b0–b7 cover all combinations of the minimum and maximum height, build and shape settings on look 0. Use `TEST_HILL=1` only for test hill terrain.

## Tables and interpretation

- `measurements.tsv` gives every film frame in C and D. The same state can appear in several angles. Hand, pole grip and pole tip steps are distances between successive world-space positions after subtracting the pelvis position on each frame. They include body rotation. Turns are the shortest world-space orientation change, including whole-body rotation. The ankle terrain column samples the base terrain independently of displaced snow.
- [timing.tsv](timing.tsv) gives all twelve Truck Driver release cases over landing frames 199–218. [variants.tsv](variants.tsv) covers looks and update rates for late Truck Driver, straight Mute and getting up after a rock collision. `glide.tsv` tracks each end of each ski at both mesh resolutions. The station selected on each end minimizes the highest top-sheet vertex more than 300 mm from the ski origin. Its minimum and maximum clearances are in mm relative to the bare test hill. A negative maximum puts the full row below the slope.
- In `pose.tsv` each line begins with the frame and then groups of eight values for 50 bones and two computed pole tips. Each group has world X, Y, Z in metres, quaternion X, Y, Z, W and terrain clearance in metres. Ignore quaternion fields for the pole tips. Pelvis is 0, head 5, hands 9 and 13, hips 14 and 17, knees 15 and 18, ankles 16 and 19, ski centers 23 and 30, grips 34 and 35, tips 50 and 51. Each pair lists left first.
- Lateral separation in cm is 100 times the dot product of left minus right with the unit vector from right hip to left hip. The 3D separation is the Euclidean distance. Knee bend is zero at full extension. Binding offset measures the distance from the ankle to the rendered ski center plus the rotated local ankle vector (0, 0.14, −0.03) metres. The measurement is blank on released skis. The offset can be along any axis, including penetration.
- `events.txt` records landings, scores, crashes, releases and recovery. `state.tsv` includes the mode, grab, ski attachment and ankle offsets in metres. `hitsNear.txt` and `hitsClose.txt` give selected pairs of posed mesh sections. Negative values flag triangle crossings. Their magnitudes count crossing triangle pairs with early exit. They carry no depth information. Positive numbers are selected grab distances in cm. `propNear.txt` checks the designated rock or rail instead. `snowNear.tsv` and `snowClose.tsv` give frame, side, station, minimum and maximum clearance in mm.
- The probe recreates the shader's dual-quaternion blend, tests triangle edges in both directions, and checks a known crossing and a separated pair 13 cm apart at startup. Slot and joint grouping is approximate. Head includes goggles and headgear, and the trouser test omits the shared pelvis. Some pairs are intentionally adjacent or overlap. Fully contained and coplanar geometry can escape the triangle check. Inspect the film before treating contact as a defect.
- The game deliberately adjusts the skier and skis in flight. See SPEC sections 8.5 and 10.3. Only unintended separation between rendered parts, collision or abrupt motion is flagged here. Animation samples use the game time increments. A display frame can contain several simulation ticks.

In a clean copy of D, the patch reproduced all 38 selected pose and event sequences. I also checked the four selected mesh probes, both obstacle probes and the Carver clearances at both detail levels. A shorter render of 22 key frames reproduced the visible motion. Rendered pixels differ with frame history and checkout. The raw evidence remains the captured baseline.

The C series includes an extended rail trial and D includes a shorter repeat of a turn. The sample sizes count each recorded trial, including those extensions. They are not estimates of player incidence.
