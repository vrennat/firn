# Firn: spec draft 2 (2026-12-23)

This is the original design brief with subsequent design notes. The
[README](README.md) describes the current game. The build protocol and
permissions below refer to the original development session.

A freeride skiing game in Rust, built around snow and ski physics. It has an
early-2000s console look, produced by a modern renderer. It is a personal tech
playground: quality over deadlines, and the snow simulation is its own reward.

Draft 2 replaces draft 1 (kept as `SPEC-draft-1.md`). It folds in two reviews
(GPT Astra and Gemini Carbon, 2026-12-23) and is written so that one long
autonomous agent run can build the whole game from it.

## How to read this

- Section 1 is vrennat's. Everything else is the agent's proposal.
- **Must** marks the contract. The stage tests in section 16 are part of it.
- **Starting design** may change during the build if the tests still pass. Each
  change gets a line in the build log.
- Numbers are starting values chosen by the agent unless a source is named.
  Section 20 says how far each source was checked.

## 1. Decisions (vrennat)

| Area | Decision | Date |
| --- | --- | --- |
| Core loop | Big-mountain freeride. No score: pick a line and ski it. | 2026-12-23 |
| Snow priorities | Deep powder, and carving on groomers and ice | 2026-12-23 |
| Feel | A skier who feels good matters more than pure physics. Hidden help is fine (replaces "honest physics with balance help") | 2026-12-23 |
| Controls | Gamepad first: one stick plus triggers | 2026-12-23 |
| Look | GameCube/PS2: smooth terrain, bloom, sparkling snow | 2026-12-23 |
| Terrain | Generated then sculpted; generator informed by real mountain data | 2026-12-23 |
| Conditions | Weather builds a layered snowpack that differs by slope and aspect | 2026-12-23 |
| Crashes | A body with muscles that craters the snow, can lose skis, gets up when asked, quick restart | 2026-12-23 |
| Platforms | Mac first; Steam, web and mobile are of interest | 2026-12-23 |
| Prototype goal | Turning feels great | 2026-12-23 |
| Build | One autonomous run should be able to build the whole game from this spec | 2026-12-23 |
| Skier | Real bones and IK | 2026-12-23 |
| Technique | Use every modern game technique that makes it look and feel better | 2026-12-23 |
| Borrowed from the Downhill review | Keep fine ski tracks, volumetric powder, steadied camera with low sun, visibly flexing legs. Add cinematic replays, a bigger backdrop (river-eroded far ranges) and controller rumble on Mac | 2026-12-23 |
| Controls and help | One setup, nothing to choose, then tune that | 2026-12-23 |
| Run log | Every run records where the skier's body and skis were | 2026-12-23 |
| Edge of the map | A hard edge that blasts the skier through the air, back across the map | 2026-12-23 |
| Snow spray | Playtest: "the snow spray still doesn't look very good. And snow trails it looks like smoky stuff". Spray reads as snow at a glance, never as smoke. Later that day, of the hard white pieces that had replaced the volumetric powder above: "the powder spray effect is a bit goofy". Powder is a soft, lit body with fine grains; a soft body that falls and has a sunny and a shaded side is the agent's choice (section 12.6). Of that body, first "better but not quite there", then "like too dense and too stuck to a single edge?": it is a thin veil that comes from both skis and stays behind, and only the first hand off the ski is packed | 2026-12-24 |
| Hard stops | Less hidden help, so ice stops a skier later than firm snow | 2026-12-23 |
| Multiplayer | Drop in, drop out free roam plus parties. On by default, on Cloudflare, and everyone's tracks can be felt. See [docs/multiplayer.md](docs/multiplayer.md) | 2026-12-24 |

Two of these pull against each other, so here is how the agent read them:

- **Look and technique.** The art direction stays early-2000s: chunky shapes,
  saturated colour, heavy bloom, sparkle. The technology is current. If that
  reading is wrong, only section 12.1 changes.
- **Original work.** The era is a reference for mood and technique. The game
  uses no names, characters, art, music, levels or logos from existing games.

## 2. What one autonomous run can and cannot deliver

**The strongest objection to a one-run build: an agent cannot feel a turn.** It
can prove that the physics is stable, conserves mass, converges, and that a
scripted skier can carve, skid, stop and float. It cannot tell whether a turn
is satisfying. "Turning feels great" stays vrennat's call.

The spec handles that in three ways:

1. Every stage has machine-checkable tests, so the run never waits on a person.
2. Every feel-relevant number lives in a data file with a live tuning panel and
   an A/B switch.
3. Section 17 lists the hands-on checks for vrennat after the run. They do not
   block the run.

Other limits:

- **Art is procedural. Sound uses field recordings.** Generate meshes and
  textures in code. Use only CC0 or public-domain recordings for foley.
  Document each source and edit in `assets/audio/SOURCES.md` (Playtest, 2026-12-23).
- **Not in this run:** Steam packaging, phone builds, touch controls, music.
- **The run is long.** It will span many context windows. The stages are
  ordered so that each one ends with a working, committed build.

## 3. Definition of done

The run is finished when all of these hold:

1. `cargo run -p firn-app --release` starts the game on the Mac with a gamepad
   or keyboard.
2. One mountain, about 3.2 km square with about 1,200 m of vertical, has a
   groomed piste, bowls, couloirs, cliff bands, spines, glades and pillows.
3. Four weather presets and a custom one build visibly and mechanically
   different snow on different aspects.
4. Two flexing skis leave grooves and trenches that later contact feels.
   Carving, skidding, powder float, ice and breakable crust all come from one
   contact model.
5. The skier is a skinned, boned character driven by IK from the physics, and
   becomes an active ragdoll in a crash. Bindings can release.
6. The renderer, camera, audio and haptics in sections 12 and 13 are in place.
7. Drop points, a session pin, a mountain map with your tracks, and a replay work.
8. The same game runs in a WebGPU browser from a `wasm32` build.
9. `cargo xtask ci` is green, and the evidence folder holds the captures and
   measurements each stage asks for.
10. `docs/build-log.md` lists every deviation, every unverified item and the
    hands-on checks left for vrennat.

## 4. Build protocol

### 4.1 Run permissions (need vrennat's go before the run starts)

| Action | Scope |
| --- | --- |
| Create a local Git repository | the Firn checkout, branch `build/v1` after a first commit of the spec |
| Commit locally at the end of each stage | Conventional commits. No push. |
| Install build tools inside the repository | `cargo install --root .tools --locked` for `cargo-deny` and `wasm-bindgen-cli`. Nothing global. |
| Download public data | Crates from crates.io; elevation tiles named in section 11.3 |
| Open a window briefly | One windowed smoke test per stage that needs it |

The run does not create remote repositories, push, deploy, publish, spend
money, install anything globally, or touch files outside the Firn checkout
and its caches. Start the session inside the Firn checkout.

Checked on this Mac on 2026-12-23: `rustc` 1.100.1, targets
`aarch64-apple-darwin` and `wasm32-unknown-unknown`, `node` and `bun` present.
`cargo-deny` and `wasm-bindgen` are missing.

### 4.2 Rules for the run

1. **Do not stop to ask.** Make the call, write one line in the build log with
   the reason, and continue. vrennat's decisions in section 1 are the only fixed
   points.
2. **Tests are the contract.** A stage is done when its exit tests pass and
   `cargo xtask ci` is green.
3. **Never weaken a test silently.** Changing a threshold is a deviation. Log
   the old value, the new value and the measurement that justified it.
4. **No cheating the tests.** No special cases keyed on scenario names. No
   scripted turning and no velocity rotation. The hidden hand (section 8.4)
   helps the player and the robot alike. The robot skier
   (section 8.7) uses the same input struct as the player.
5. **Three attempts.** If a test still fails after three different approaches,
   mark the stage partial in the log, say what was tried, and move on.
6. **Tune data, not code.** Snow, ski and controller parameters live in
   separate files. When a skier test fails, check the sled (no controller)
   first to see whether physics or controller is at fault. Do not bend snow
   physics to hide a controller problem.
7. **Flag every new dependency and every `unsafe` block** in the build log.
   Section 5.3 lists the dependencies already allowed.
8. **Report measurements with sample size and spread.**
9. **Independent review.** After stages 2 and 5, ask a different model to
   review the contact code if the harness offers one. Share code and tests,
   not conclusions.

### 4.3 Build log and evidence

`docs/build-log.md` is the single running record. It starts with a status
table (stage, state, commit) and one "next action" line, so a resumed session
knows where it is. Below that: deviations, unverified items, added
dependencies, `unsafe` blocks.

`evidence/<stage>/` holds captures (PNG) and metrics (CSV plus a short
summary). It is ignored by Git. `evidence/index.md` lists what is there.

### 4.4 Commands

| Command | Does |
| --- | --- |
| `cargo xtask ci` | Format check, `clippy -D warnings`, tests, `cargo deny check`, `wasm32` build |
| `cargo xtask scenarios [name]` | Runs headless scenarios and writes metrics |
| `cargo xtask capture <scenario>` | Renders chosen frames off screen to PNG |
| `cargo xtask bench` | Runs the performance protocol in section 15 |
| `cargo xtask terrain-fit` | Downloads elevation tiles and fits generator targets |
| `cargo xtask world [ID]` | Builds and caches a place, and draws maps of it |
| `cargo xtask web` | Builds the browser bundle into `dist/` |

A `.github/workflows/ci.yml` calls `cargo xtask ci`, so CI runs if vrennat ever
pushes the repository.

### 4.5 If something has to be cut

Cut in this order: sculpt editor, attract mode, first-person camera, lens
flare, ambient occlusion, hand drag, Mac rumble, surface hoar, custom
conditions, cinematic replay cameras.

Never cut: groove memory, the equilibrium ski solve, the two-legged skier, mass
conservation, the boned and IK-driven character, or any test.

## 5. Architecture

Custom engine. No Bevy and no third-party physics library: the rigid-body
core is small and needs custom snow contact anyway (section 8.1).

### 5.1 Crates

| Crate | Job | Depends on |
| --- | --- | --- |
| `firn-sim` | Snow, weather, skis, skier, ragdoll, robot skiers, replay. `#![no_std]` with `alloc`, `#![forbid(unsafe_code)]`. No rendering, OS, clock or threads. | `glam`, `libm`, `serde` |
| `firn-world` | Mountain generator, sculpt stamps, derived maps, tree and rock placement, elevation-data fitting | `firn-sim`, `serde`, `ron`; `tiff` for the fitting tool only |
| `firn-app` | Window, renderer, character animation, camera, audio, input, haptics, menus, tuning tools | all of the above plus section 5.3 |
| `xtask` | The commands in section 4.4 | workspace crates, `png` |

Three crates and a task runner, because world generation is an offline
pipeline with its own data dependency, and the simulation must stay headless.
Rendering, animation and audio stay as modules inside `firn-app` until one
needs to be shared.

Traits appear only where two implementations exist: `Haptics` (per platform),
`Storage` (files or browser storage), `Clock` (real or fixed for capture) and
`Link` (a connection to another player: TCP, or one inside a test).
The elastic and plastic snow laws are an enum switch, kept for the comparison
test in stage 2.

### 5.2 Simulation tick

Each fixed tick does this, in order:

1. Read the tick-stamped input.
2. Compute actuator targets and bounded forces (controller and steadying hand).
3. Solve ski deformation and snow contact together.
4. Integrate skier and ski motion.
5. Commit snow changes once. Solver iterations never compact the same snow
   twice.
6. Publish diagnostics and a render snapshot.

The app runs ticks from an accumulator, interpolates between the last two
snapshots for drawing, and caps catch-up after a pause.

### 5.3 Allowed dependencies

Use the newest stable release at build time, pin it in `Cargo.lock`, and
record the versions in the build log. Turn on only the features needed.

| Dependency | Use |
| --- | --- |
| `glam` (with `libm`) | Vectors and quaternions |
| `libm` | Portable maths functions in the simulation |
| `serde`, `ron` | Data files and tunables |
| `wgpu` | Renderer (Metal on Mac, WebGPU in browsers) |
| `winit` | Window and events |
| `gilrs` | Gamepad input |
| `egui`, `egui-wgpu`, `egui-winit` | Menus, HUD, tuning panels |
| `cpal` | Audio output; `wasm-bindgen` feature on the web |
| `bytemuck` | Safe casts for GPU buffers |
| `log` | Logging facade, with a small built-in logger |
| `pollster` | Blocking on device creation on native |
| `wasm-bindgen`, `web-sys`, `wasm-bindgen-futures` | Browser build only |
| `png` | Capture tool only |
| `tiff` | Elevation fitting tool only |

Written in the project, with no crate: noise, the PCG random generator, the
rigid-body solver, IK, audio mixing, mesh generation.

### 5.4 Determinism and numerics rules

- Simulation state uses `f64`. World positions span kilometres and edge
  penetration is under a millimetre, which `f32` cannot hold.
- `firn-sim` is `no_std`, so `sin`, `exp` and the like must come from `libm`.
  That removes the platform maths library as a source of drift.
- No hash-map iteration, wall clock, threads or unseeded randomness in the
  simulation.
- **Must:** the same build on the same platform replays a recorded input
  bit-for-bit.
- **Goal:** native and `wasm32` replays match bit-for-bit. Measure it in
  stage 12 and report the result. If they differ, compare with tolerances.
- Units are SI. Y is up. Snow temperature is in °C.

### 5.5 Data files

All tunables load from `data/*.ron` and reload when the file changes (checked
once a second). Separate files hold snow mechanics, ski presets, skier and
controller, camera, audio, rendering, weather presets and the mountain
description.

## 6. Snow

One snow model with three stores: an immutable mountain snowpack, mutable
contact tiles, and a short groove record under each ski.

### 6.1 Layer state

| Field | Unit | Note |
| --- | --- | --- |
| Mass | kg per m² of map area | The conserved quantity |
| Density | kg/m³ | Thickness is mass ÷ density, measured vertically |
| Temperature | °C | At most 0 |
| Liquid water | Mass fraction | 0 to about 0.15 |
| Grain type | Enum | New, Decomposing, Rounded, WindPacked, Faceted, DepthHoar, SurfaceHoar, MeltForm, Crust, Ice, Groomed |
| Grain size | mm | |
| Bond | 0 to 1 | How sintered the grains are |
| Age | hours | |

A column holds at most 24 layers. Similar neighbours merge. Crust and surface
hoar layers are kept even when thin.

### 6.2 Weather

Weather runs before a run starts and never during it. A preset is a base
snowpack for each elevation band plus an hourly history of air temperature,
precipitation, wind, cloud and humidity. The model steps every 15 minutes.

Processes, each a starting design:

| Process | Effect |
| --- | --- |
| Snowfall | Adds a layer. Density depends on air temperature and wind. |
| Settlement | Overburden and warmth densify layers over time |
| Heat flow | Conduction between layers; conductivity rises with density |
| Surface energy | Sunlight by slope, aspect and terrain shading; long-wave loss under clear sky; air exchange by wind |
| Melt and refreeze | Tracked by heat content. Meltwater percolates down and refreezes into crust or ice. |
| Rounding | Bond rises with time and warmth |
| Faceting | A steep temperature gradient (over about 10 °C per metre) grows weak, sugary grains |
| Surface hoar | Clear, calm, cold nights grow a thin feathery layer on sheltered open slopes |
| Wind | Strips exposed slopes and loads lee slopes with dense, bonded wind-packed snow |
| Rain | Wets the surface; a later freeze makes ice |

Forcing varies by elevation (colder and snowier higher up), by slope and
aspect (sun), and by wind exposure.

### 6.3 Mountain snowpack

Draft 1 stored layered columns on a 2 m grid, which both reviewers put near
1 GB for a mountain this size. Instead:

- Weather runs on about 1,500 **archetypes**: bins of elevation (8), aspect
  (8), slope (4), wind exposure (3) and canopy (2).
- Each archetype yields a layered column and a precomputed **contact
  profile**: a sinkage table, properties by depth, and surface descriptors for
  shading, sound and friction.
- A 4 m map over the mountain stores, per node, an archetype id, a depth scale
  (hollows fill, convex ground is scoured) and an override (groomed, bare
  rock). That is about 4 bytes × 640,000 nodes.
- A query blends the four surrounding nodes, so snow never changes in a step.
- The picture draws rock from about 62°, so what looks like rock is hard (2026-12-27).
- Snow thins from 55° and is gone by 66°, which exposes rock (45 to 55° until vrennat
  found the mountains "too much rocky and bare", 2026-12-24).

The mountain snowpack does not change during a run.

### 6.4 Mechanical properties

Hardness and grip are independent of density. A layer's state maps to:

| Parameter | Meaning |
| --- | --- |
| `k` | Foundation modulus: pressure per metre of local penetration |
| `rho_lock` | Density at which the layer stops compacting |
| `n` | Hardening exponent |
| `r_u` | Unloading stiffness as a multiple of loading stiffness |
| `S_f` | Shear strength: caps the sideways load the snow can carry |
| `c_cut` | Cutting resistance after the snow has failed, as a fraction of `S_f` |
| `c_rate` | Rate hardening: extra pressure per m/s of closing speed |
| `p_break` | Crust only: pressure at which it breaks |

Starting presets (1 N/mm³ = 10⁹ Pa/m):

| Surface | Density kg/m³ | `k` N/mm³ | `S_f` N/mm² | Holds an edge to about |
| --- | --- | --- | --- | --- |
| Cold new powder | 70 | 0.000008 | 0.001 | n/a: the base banks |
| Settled powder | 150 | 0.00006 | 0.004 | n/a: the base banks |
| Wind-packed | 300 | 0.01 | 0.05 | 41° |
| Soft groomed | 400 | 0.04 | 0.15 | 63° |
| Firm groomed | 480 | 0.15 | 0.25 | 56° |
| Hardpack | 540 | 0.6 | 0.30 | 28° |
| Boilerplate ice | 600 | 20 | 1.0 | 10° |
| Frozen crust | 450 | 5 | 0.40 | 6° |
| Thawed corn | 450 | 0.03 | 0.10 | 50° |
| Slush | 500 | 0.005 | 0.02 | 16° |

The last column is the agent's estimate from the contact law in section 6.5:
`tan(angle) = 2 * L * S_f^2 / (k * N)`, for an 87 kg skier (`N` = 853 N) on
one ski with `L` = 1.5 m of edge. It is how the presets were chosen: groomed
snow and corn carve, hardpack lets go when pushed, and boilerplate barely
holds. It also shows why hardness and shear strength must be separate
numbers.

Hardness values from wind-packed to hardpack, and shear strengths up to
frozen crust, sit inside the ranges Astra quoted from Mössner's field
measurements on groomed slopes (hardness 0.04 to 90 N/mm³; shear strength
0.04 to 0.30 N/mm², 0.40 on race slopes). The ice shear strength and the
powder rows are the agent's estimates. Powder is set so that a standing skier
on the all-mountain ski sinks about 16 cm in 40 cm of new snow.

Worked check for firm snow: 853 N on 1.5 m of edge at 45° on firm groomed
snow gives a penetration of about 2.8 mm.

### 6.5 Contact law

**Must:** lift, drag, sinking and pitch all come from one pressure model. There
is no separate float, plow-drag or sink-resistance term.

**Normal pressure.** Each point on the ski has a penetration `d` below the
undisturbed surface and a closing speed `vn` into the snow.

- A column's layers compress in series at one pressure. For layer `i` with
  thickness `h`, compression `x` and lock strain `e = 1 - rho / rho_lock`:
  `p = k * x / (1 - x / (e * h))^n`. Summing `x` over layers gives the static
  curve `P(d)`, tabulated once per contact profile.
- A crust layer does not compress until `p` exceeds `p_break`. Then the cell is
  flagged broken and behaves as loose debris.
- Each location remembers its deepest penetration `d_max`.
  - New loading (`d >= d_max`): `p = P(d)`.
  - Unloading or reloading (`d < d_max`):
    `p = max(0, P(d_max) - k_u * (d_max - d))`, where `k_u = r_u * P'(d_max)`
    and `r_u` starts at 15. The snow springs back about one fifteenth of the
    way and keeps the rest.
- Moving into the snow adds `c_rate * vn + rho * vn^2`. The first term stands
  in for rate hardening and trapped air, and is what makes a ski float higher
  at speed. It is a tuning parameter.
- Pressure acts along the local surface normal of the ski. A tilted base
  therefore pushes sideways as well as up, which is where turning force comes
  from. Drag from tilted surfaces falls out of the same rule.
- If the top of the ski is under the snow, the snow above presses down on it.
  That is what makes tips dive.

**Shear limit.** The snow can carry only so much sideways load. An engaged
edge sits at depth `e` below the undisturbed surface. That depth includes the
groove already cut, which is the point of section 6.6. Per metre of ski, the
part of the snow force that lies along the snow surface and across the ski is
capped at `S_f * e`.

| Regime | Behaviour |
| --- | --- |
| Holding | Below the cap. The pressure law supplies the force as the tilted base presses on the groove wall. No extra grip term is added. |
| Yielding | The cap is reached. The groove wall fails, and that location's memory is cleared as its snow is removed. |
| Cutting | The ski slides sideways, shaving snow at `c_cut * S_f * e` plus the momentum of the shaved snow. Shaved mass becomes spray. |

In deep soft snow `e` is large and the base banks against the snow, so the
cap is rarely the limit.

**Friction.** A table gives the glide coefficient from surface temperature,
liquid water, grain type and speed: about 0.03 on cold packed snow, 0.05 on
cold new snow, up to 0.12 in slush, and higher again in extreme cold. Astra
quoted a measured range of 0.023 to 0.139. Near zero speed, friction holds
like a stiff spring up to its limit, so a resting ski does not creep. There is
no meltwater-film simulation.

**Elastic switch.** A purely elastic law (no `d_max`) stays in the code for the
stage 2 comparison only.

### 6.6 Remembering deformation

| Store | Resolution | Lifetime | Holds |
| --- | --- | --- | --- |
| Groove record | 5 mm sideways, 0.1 mm deep, a sample every 2 cm of travel | A few ski lengths | The cut each edge leaves on firm snow, so the tail rides in the shovel's groove |
| Contact tiles | 5 cm cells, 64 × 64 per tile | The session | Height change, mass change, compaction, flags (crust broken, scraped, debris) |
| Shelf | The same 5 cm cells, packed to a twentieth of the size | The session, 40,000 tiles | Tiles nobody has touched for a while |
| Ski lines | Bands of up to half a metre, 40 bytes each | The session, 2 million | Where each ski, pole and part of a fallen body went, how wide, how deep, how polished and in how hard snow. For drawing only |

Starting design for the groove record: a ring buffer of samples per edge,
queried by the stations behind. A fine scrolling grid under each ski is an
acceptable alternative if it meets the same resolution.

Rules, all **must**:

- **Mass.** Compaction lowers the surface and keeps the mass in place.
  Displacement moves mass to neighbouring cells as a berm, or into spray
  parcels. Include all moving sluff, partly collected cuts, airborne parcels,
  tiles and the out-of-range tally when checking mass.
- **Berms are material.** Deposited snow is a soft debris layer, so crossing a
  berm is felt.
- **Second pass.** Snow that was compressed to `d_max` is firm below that
  depth. Skiing your own track sinks less and runs faster.
- **No gaps.** Deformation is swept from each station's previous position to
  its current one, so a fast ski leaves a continuous track.
- **Eviction.** Tiles are created on demand. The least recently used one goes
  on the shelf when 1,500 are open, and comes back exactly as it was, so the
  tenth run meets the first run's track and not a coarse copy of it.

Displaced share starts at 15% when running straight and rises to 60% when the
ski ploughs sideways.

A hard cut or an impact can also free a shallow layer of cold, loose snow
on steep ground. For the game the agent chose a 35–51° starting band, three
moving lobes and one active release at a time. Each follows the local fall
line, turns around obstacles, shares a sideways push with its neighbours
and loses speed as it picks up snow. Surface variation stays in place on
the hill. The moving snow sheds some of its load along the way. Resistance
over distance breaks up the rest into a broad fan. Pickup stops after
4.5 seconds at the latest. The skier feels a small pull on loaded feet.
Replay uses the recorded cuts and deposits, including the moving part
between them. A release cannot start another release.

### 6.7 Spray parcels

The simulation carries up to 512 parcels of thrown snow. Each has mass and
flies with gravity and drag. On landing it adds mass to a tile. The many
particles drawn on screen (section 12.6) are spawned from these and carry no
mass.

When a fast ski drives into fresh powder, up to 22% of the spray from its
leading half rides over the upturned end. The size of that share depends
on density, speed along the ski and kilograms lifted per metre. The
remaining spray receives the opposite change in momentum. In switch the
leading end is the tail. Firm snow and slow turns keep the ordinary fan.

## 7. Ski

### 7.1 Geometry and stiffness

A ski is defined by continuous functions along its length: width (sidecut and
taper), base profile (camber, rocker, tip and tail rise), bending stiffness and
torsional stiffness. The drawn ski mesh is generated from the same functions.

| Preset | Length | Waist | Sidecut radius | Profile |
| --- | --- | --- | --- | --- |
| Carver | 170 cm | 68 mm | 14 m | Full camber, stiff in torsion |
| All-mountain | 180 cm | 96 mm | 18 m | Tip rocker, camber underfoot |
| Powder | 186 cm | 115 mm | 24 m | Rocker at both ends, tapered |
| Compact | 165 cm | 96 mm | 15.1 m | Short All-mountain, tip rocker |
| Float | 195 cm | 115 mm | 21.1 m | Tip rocker, 25% stiffer in bending than All-mountain |

Bending stiffness starts near 300 N·m² under the boot and falls toward the
ends. These are rough values, to be set from the pressure-distribution test.
The player picks a preset before dropping in.

### 7.2 Equilibrium solve

Draft 1 simulated each ski segment as a moving mass. Both reviewers showed
that is unstable on hard snow at any affordable rate. Instead:

- The boot, binding and middle of the ski form one rigid body.
- The forebody and afterbody are beams clamped at the binding: 8 structural
  elements each, bending and twisting.
- Each tick solves for the deflection and twist at which beam forces balance
  snow forces. A few damped Newton iterations on a banded system, warm-started
  from the last tick, are enough.
- The summed force and torque go to the ski body. The contact stiffness from
  the solve is used to integrate that body semi-implicitly.

**Contact stations.** 96 per ski, about 2 cm apart. Each integrates pressure
across the base width against the local snow line and evaluates both edges
explicitly. Structural elements and contact stations are separate counts.

Ski vibration is not simulated. Chatter should emerge from stick-slip at the
edge with leg compliance. Vibration modes can be added later if it does not.

## 8. Skier

### 8.1 Rigid-body core

One small position-based solver (XPBD with small substeps) lives in
`firn-sim`. It provides bodies, joints with limits, and compliant motors with
targets. Two rigs use it: the skiing model and the ragdoll.

### 8.2 Skiing model

Starting design: four bodies and two actuated legs.

| Body | Mass | Stands for |
| --- | --- | --- |
| Upper | 40 kg | Torso, head, arms |
| Pelvis | 18 kg | Hips and part of the thighs |
| Left foot | 14.5 kg | Lower leg, boot, binding, ski |
| Right foot | 14.5 kg | The same |

These are the masses of the 87 kg skier, the only one in the game. Runs logged
while weight was a choice, and comparisons, may also use 72 and 102 kg
equipped. The upper body and pelvis share the change in proportion to their
default masses, with their moments of inertia scaled in the same proportion.
The foot assemblies and leg reach stay fixed.

Each leg is a six-axis actuator between hip and boot:

| Axis | Does | Starting limit |
| --- | --- | --- |
| Length | Extend and absorb | 0.50 to 0.90 m, 2,200 N |
| Hip sideways swing | Inclination and stance width | |
| Hip fore-aft swing | Fore-aft stance | |
| Leg rotation | Steering and pivoting | 60 N·m |
| Knee angulation | Edge angle beyond body lean | ±15° |
| Boot forward flex | Passes fore-aft pressure to the ski | Stiff spring |

A leg can swing from 29° inward to 43° out to its side and from 49° back to 100°
forward. Past that, bone and tendon push it back however weak the muscles are
(`hips.rs`). Skiing stays well inside. In the air it keeps a ski that was knocked
aside from going over the head.

The joint between pelvis and upper body gives hip angulation, counter-rotation
and forward bend. Every actuator has a stiffness, damping, force limit and
rate limit. Twisting the legs one way turns the upper body the other way,
because the torque is internal.

**Must:** the skier can raise edge angle without moving the whole body the same
distance inside the turn, load each ski independently, and release the old
outside ski before committing to the new one.

Hip and forearm contact shapes stay active while skiing, so a hand can drag in
a deep carve.

### 8.3 Controls

Playtest decision, 2026-12-28. Keep three gamepad layouts for comparison.
Classic is the default and is shown below. Trigger Turns uses the right pull
minus the left to steer, A to go and RB to brake. The left stick pivots
the skis, and the right pulls down to tuck and preload, then up to pop.
In flight the right stick rotates the skier and the left reaches to grab.
A new trigger squeeze after both fingers release can spin the skier too.
Two Feet uses the average of both sticks to steer, with separate ski lead
and ankle roll, an inward wedge and Classic's speed triggers. Both advanced
layouts use RB to brake and D-pad Up to change camera.
The keyboard, mountain map and replay keep their bindings.

Playtest, 2026-12-28. Three layouts keep trigger steering separate from
per-ski steering. Twin Edges preferences migrate to Two Feet to preserve
both sticks and the speed controls.
A distinct spin request at the lip travels with the recorded
input. It still needs airtime and can end in an under- or overrotation.

| Input | What it does |
| --- | --- |
| Stick left-right | Turn commitment: edge angle, lean and steering. Held at a pop or pushed in the air: a spin (8.5). On a rail: a tap turns the skis to the next stance, held it spins them |
| Stick up-down | Fore-aft stance. Held at a pop or pushed in the air: a frontflip or a backflip |
| Right trigger | Go. On firm, gentle snow skate with the legs and optional poles to 13.4 m/s and again below 12.1 m/s. In deep snow, on steep ground or crouched only the poles push, to 8.5 m/s and again below 7. No stroke begins in a turn above 7 m/s, and uphill a push has 700 W at most. Tuck from 8.5 m/s, fully at 11. A clean turn can retain 30% of the tuck at full steering. Slip, compression or loss of contact opens the stance. Braking takes priority |
| D-pad down | Slide around to switch or back to forward. The left stick picks the direction of the pivot |
| Left trigger | Slow down, harder the longer and further it is pulled. Alone, pointed down the hill: a wedge. With a turn: a hard stop. Across the hill: sideslip |
| Right stick down | Crouch. Flicked up past 0.4 within 0.25 s after it: a pop off the snow, higher after a longer crouch (0.35 s for all of it). Letting go only stands up again. On a rail the same pops off it, to the side the left stick is held to. In the air: a safety grab (8.5) |
| Right stick sideways | Throw the weight there. By itself it makes a gentle turn. Into a turn it digs in deeper and turns about a quarter to a third tighter than the left stick alone, the other way it opens the turn. The hips and the chest go with it. Not while slowing down or on curved walls, and it does nothing on rails. In the air: a mute or a tail grab |
| Right stick up | Stand tall. In the air: a truck driver grab |
| A (cross on a DualSense) | Go, as with the whole right trigger. After a fall: get up |
| X (hold) | Restart at pin. A tap is enough after a fall |
| Y | Set pin |
| LB and right stick | Camera |

Playtest, 2026-12-24: "I odn't think L2 and R2 feel great on the ground. I think L2 and
forward to bomb is weird. I also think maybe moving some stuff to the right stick
could be helpful too?" and "the pushing offf with x still doesn't feel right". In their
runs the old right trigger (stretch the legs) was down 0 to 3% of the time, the left one
mostly together with the stick forward, and A was held at 10 to 25 m/s, where it did
nothing. The rest of the layout is the agent's choice.

Later that day: "can right stick maybe do a bit more than just pop? maybe should shift
weight? I think you should have to pull up to pop it tbh". So a pop is down and then
up. In the air the right stick counts only after it was back near the middle, or the
flick would stretch the skier out.

Carving and skidding are not separate modes. Steering torque is
always applied. A loaded, edged ski resists it and carves. An unloaded or flat
ski pivots. So a hockey stop is one move: hold the left trigger and turn. The
body comes up over the skis first, then they swing.

Keyboard: A/D turn or spin, W go, W and S pressed in the air flip, S or Shift slow
down, Space crouch and, let go, pop (a key cannot flick, so the game does it), E stand
tall, V switch, arrows look around or grab in the air, Enter go. At the start of a run the screen briefly shows how to turn, go and stop.

**Switch.** A tap above 1.5 m/s on open snow releases the edges and turns
both skis flat under the skier. The pivot adds no takeoff impulse and earns
no trick. Steering stays relative to travel. Going backwards on the tails
still allows a stop, a turn and another jump. Pipes, rail slides and landing
recovery keep control until they finish.

**On rails and boxes** the same keys do what a skier would there (Playtest, 2026-12-24:
"jumps and grinds and half pipes"). Skiing up to one is enough: in the last moments the
skier is eased sideways over it, and balance takes care of itself. The left stick turns
the skis as in the air (Playtest, 2026-12-26: "you should be able to rotate fully during a
grind"): a tap goes one stance on, a held stick turns on at an even rate without an end
stop, and let go it runs out into the next stance. While the stick is held a turn goes
on over the end and comes down about in line. A crouch flicked up is the only way off
before that (Playtest, 2026-12-26, of stepping off with the right stick: "feels kinda
janky"): to the side the left stick is held to, straight up and back onto the rail
without it, and straight on where the jump would end past the rail. The left trigger
slows. A stick held since before the rail, on the snow or in the air, lays the skis
across and turns them on only after 0.3 s on it. Thin rails turn the skis across by
themselves. Help acts only across the way ahead, so a rail never adds speed. Legs that
touch the side of a rail are pushed off; only a hard hit (6 m/s) is a fall. Nothing is
scored. `docs/rails.md` has the numbers.

### 8.4 Balance controller and steadying hand

The controller turns inputs into actuator targets:

1. Stick deflection sets a wanted edge angle, up to 70°.
2. From speed and the turn the skis should produce, it estimates the lean that
   balances the turn, and corrects it from the measured forces.
3. Lean supplies as much edge angle as balance allows. Angulation supplies the
   rest, within its limit. At low speed that caps the edge angle, as it does
   on real snow.
4. Leg lengths keep both skis on the snow across the slope and absorb terrain
   seen a short distance ahead. The legs take a hard landing over all the bend
   they have left, as hard as that needs, up to 5.5 body weights. Past that the
   hidden hand holds the body up as well, as section 8.5 says.
   Where the ground bends up at speed, as at the foot of a steep face, the hand
   steps in from 1.5 g on top of standing and holds hips and chest up to twice
   as firmly (500 instead of 250 N·m), or the waist folds. It pushes square to
   the snow, by at most 12 g and never along the path, so a cliff that ends on
   the flat is still a crash at 40 m/s. On curved walls it leaves this alone.
5. Load shifts to the outside ski on firm snow and evens out in deep snow. There the balance is
   gentler from the start of a turn (`deep_gentle`), or the outside leg swings; riding backward
   and after a hard landing it stays quick. While the skis turn round into switch the body stays
   over them (`steady.about`).

There is no assist setting. A hidden hand always helps. Playtest, 2026-12-23, on
the draft's ban on hidden help: "that's dumb skier who feels good matters much
more".

- On open snow, steering input can move at 8 per second and the edge can
  transfer at 1.9 rad/s. In airs, on a pipe and under hard braking these
  return to 5 and 1.7 so a quicker turn doesn't throw off the landing or stop.
  After a flight the quick rates come back over 0.6 s on the snow.
- It keeps the body on the lean the controller plans. The force it puts on the
  body it takes back from the feet.
- It turns hips and chest to where they should face, and stops the skis
  turning far from their plan.
- Slower than a walk it stops the skis sliding backward and steps them round
  toward the stick.
- It catches a body that leans more than about 3° past its plan, with at most
  1 g, so a held stick does not tip the skier over.
- It bends the path. A full stick asks for 1 g sideways on any snow, turning no
  faster than 1.2 rad/s. The hand adds what the snow does not give, up to 0.2 g.
  More than that takes the load off the skis, and the skier falls inward.
- From one turn into the opposite one it starts the body across with up to 0.2 g
  and bends the path with up to 0.4 g more, until the new edges carry. Above
  walking pace and with the stick well over only.
- It helps a hard stop toward 0.7 g, adding up to 0.8 g but at most half of what
  the snow gives, so ice stays slippery. In soft snow, which grabs skis set all
  the way across, they swing part of the way and throw snow. The hand helps
  there only as far as the skis have really swung.
- It gives a wedge no help. The snow under the skis does all of the slowing.
- When a hard stop ends, the skis come back along the path at half speed as
  long as the body still leans over them. They no longer whip out from under it.
- It turns skis that splay by more than 0.2 rad back toward each other. At
  walking pace an edged ski turns about its tip or tail harder than a leg can
  twist, and no glide pulls it straight. The two turns cancel out, so this
  moves nobody.

The left trigger means one way to stop at a time. The stick decides when the
trigger goes down: over by less than 0.3 starts a wedge, by more a side stop. A
wedge only becomes a side stop past 0.6, and a side stop only a wedge below 0.12,
so an unsteady thumb changes nothing.

The last three were added by the agent on 2026-12-23 under vrennat's rule above,
after measuring that a full stick in powder took 6 s to turn the path 45°.

**Must:** the hand never pushes the skier along: it pulls sideways or slows,
and never adds speed. No editing of velocity. What the hand does is logged with
every run.

`cargo run --release -p firn-sim --example feel` prints stopping, turning and
linking in seconds and metres. `--example mountain` in `firn-world` counts
falls, and how hard (`hop`) and how evenly (`beat`) the skis bounce. Judge a
change by both: a skier who hardly turns never falls.

### 8.5 Air and drag

Drag is `0.5 * rho_air * CdA * v^2` with `CdA` starting at 0.65 m² upright and
0.25 m² in a tuck, and air density set by altitude. Worked check: an 87 kg
skier on a 35° slope, with friction 0.03 and air at 1.0 kg/m³, reaches about
38 m/s upright and 61 m/s tucked.

In the air the skier turns, but nothing bends the path. The controller works
out where the skis will come down and the slope there, averaged over the few
metres a landing takes. In a long flight the body stands up straight, and in the
last 0.7 s it turns to that slope, no faster than 1.8 rad/s. The skis stay along
the path. The stick swings them up to 13° to a side for style, and that comes
back before the landing.

**Big landings.** A skier who comes in upright with the skis along the path gets a
little help from the hidden hand. Over the last metre or two it takes speed out of
the fall into the slope, by at most 4 m/s and never below 5.5 m/s, and after the
touch it holds the body with at most twice its weight, so that the legs are seen to
fold. It acts square to the slope, so it takes nothing from the speed along it and
adds nothing. The steeper the slope, the more it may take: nothing on the flat, all
of it from about 23°. Skis across the path or a skier upside down get no help. A
landing that still meets the snow at more than 9 m/s is a crash on any snow
(`falls.landing`), and in soft snow somewhat gentler ones throw the skier too.

Until 24 December the hand took up to 14 m/s and held the body with twelve times its
weight. Playtest: "seems like there's too much assist on landing (couldn't bail just
from a straight drop but felt like I should have)". They had dropped 100 m and stood.

A left trigger that was down in the air does nothing at the touch
for 0.3 s and then becomes a brake again over half a second, or at once when it is
let go and pressed again.

**Must:** landing on a slope of 15 to 30° after a drop of 2 to 5 m holds with the
stick anywhere, if it comes back in the air (kept over there it is a spin), and so does a fast flight from a cliff of 7 to 10 m onto 28 to 36°.
A straight drop of 7 m onto the flat, 20 m onto 22°, 26 m onto 32° or 34 m onto 42°
is a crash.

**Spins and flips** (`skier/tricks.rs`). Pop and hold the left stick: to a side for a
spin, back for a backflip, ahead for a frontflip. The pop may come up to 0.7 s before the
lip. Without a pop, a sideways press in the first 0.10 s of flight counts as steering
over the lip. Like a stick held over from the approach, it starts a spin only if held
to the same side for 0.17 s in the air and a whole round still fits. A fresh sideways
press later in flight can start a spin immediately. Such a held spin has no push
off the snow, so the hidden throw is stronger. Back or ahead just before the lip flips only
within half a second of a pop. A flip without a pop needs 1.1 s to the snow, or 1.25 s for a
frontflip; pressed later, nothing starts. Nothing starts with less than 0.25 s to the snow or
on a rail, and no flip in a flight under 0.5 s. Over curved walls the rules are stricter, see
there.

Every push in the air begins as a trim, at most 23° round and 17° over. After 0.15 s it is a
spin, of at least a half turn if there is time, and after 0.25 s a flip. Off the end of a
rail there are no trims: the stance for the rail brings the skis into line there.

The real bodies turn. In the last 0.15 s before the lip the legs and shoulders throw the
chest round or over against the skis on the snow, and what that gives goes on. In the
first 0.35 s of the flight a hidden torque adds to it, as fast as a skier would throw who
knows how long this jump is. A flip gets all of it, also when the stick is let go sooner. On
open jumps, holding the stick keeps the skier tucked, and a spin winds up by about a quarter.
Letting go opens the skier: a spin keeps about half its speed after a quarter second, a flip
about two thirds. Press against the rotation to brake it. A braked turn can be thrown again,
and one that was carried off a rail takes a new push to either side.
**When to let go is up to the player.** A missed flip can land on the tails,
back or head.

The skier estimates touchdown with the boots below the hips even when
inverted. Opening out after the throw extends the alignment window from
0.4 to 0.81 s. Help fades out between 46° and 69° of predicted error for spins
and 48° and 71° for flips. The halfpipe uses its own wall timing. For half a second
after the touch it helps the balance, and past 34° out of balance it and the rest of the
hidden hand let go. A 180 landed on the tails rides away in switch. Another
odd half-turn out of switch can land forward.

No rule says what a landing was. The skier stands or falls by the same contacts and
forces as after any jump, and the ragdoll starts from the bodies as they are, with
their speed and turning. "Clean" and "Sketchy" only describe it: sketchy is skis more than
26° across the path, a body as far out of balance, or turning left over. The name of the
trick shows for 1.8 s high in the picture; a turn of less than 120° has none.

**Grabs** (`skier/grabs.rs`, `character/flight.rs`). In the air the right stick, once it
was back near the middle, takes a hand to a ski for as long as it is held: down safety,
left mute, right tail, up truck driver; on the keyboard the arrow keys. The simulated
body folds up for it: legs drawn in to about 0.6 m, chest and hips bent. That changes the
turn. The skier in the simulation has no arms, so the arm is drawn: it reaches the ski as
it is, and stays on it to within 5 cm while the drawn leg brings the ski the last bit.
The longer it is held, the more the skis are tweaked. **When to let go is up to the
player here too.** With a hand still on the ski at the snow the legs push with half of
their strength until the body is open, half a second later, and nothing helps the
balance: with a spin that is nearly always a fall, straight ahead a "Sketchy". Held for
0.2 s it goes into the name: "360 mute", or "tail" alone. None starts with less than
0.4 s to the snow.

Until three spins or three flips have been landed, "Let go to land" shows high in the picture when it is
time to let go of the stick (`due`: opened out now, the flip comes round), or with a hand
on a ski 0.6 s before the snow. It only tells, and it goes with the button hints. A robot that lets go of a
backflip 0.2 s after it stands on nearly every jump of 1.4 s of air or more.

**Must:** robots with uneven thumbs (0.07 s) land a flip most of the time when they let go
within 0.15 s of the right moment, on jumps with 1.4 s of air or more. Half a second off,
or held to the snow, a backflip there is a fall, and a flip under 1.1 s of air always. At
about 1.3 s a flip only just fits, and holding on to the end is often right. A spin is
kinder: with 1.4 s of air it nearly always stands
(`examples/tricks.rs`, `tests/tricks.rs`).

**Curved walls** (`skier/ride.rs`). On a pipe, a bowl or a quarterpipe, and in the
air above one, the skier stands square to the wall, stretches the legs against the
pull of the bend and folds them over the lip, and turns in the air so that the skis
come down pointing back into the pipe. The stick still decides which way and how
much, but a turn that would miss the lip or the next wall is held back. On the way
across the floor, from 20° off straight down, the skier goes on to the wall ahead
whatever the stick says, and it turns them again up there: a key pressed too early
costs nothing. Straight down the middle stays possible. Nobody tucks between two walls,
and going (R2) there costs no height. Where the walls of a pipe sink at its end, the
skier is turned down and out of it. Coming down on the deck or on the flat floor
instead of the wall is a crash from 6 m/s into the snow. The hidden
hand turns the body and may move it toward or away from the wall by up to 0.25 g in
the air. It never pushes along the pipe: speed comes from the slope and the legs.
Off these shapes none of this acts, bit for bit (`crates/firn-sim/tests/pipe.rs`).

**Spins and flips over the lip** (`ride.rs` tells `tricks.rs` where the skis have to point
at the landing). Crouch and flick up near the rim, then keep the left stick
over for at least 0.1 s into flight. Sideways asks for a spin and back asks
for a backflip. A flick can start up to 0.6 s before takeoff if released.
Holding the right stick up for over 0.3 s before the lip is a pump for
height. The wall must give at least 0.8 s of flight for a trick. A short
break in contact on the way up leaves the input available for the lip.
Roll straight into a grab after the flick. A plain air turns half
round anyway and has no name. Half a round more is a 360 that lands backwards, a whole
round more a 540. Against the turn of a plain air the long way round is a 180, then come
360 and 540. The pace is chosen for a whole round more, against the turn for the 180,
and for one flip.

It is the same trick as on a jump: thrown in the first 0.35 s, then on its own momentum,
with the stick let go to open up. What turns the skier in a plain air lets go of them for
a spin. In a backflip the half turn is still done by it. The pull back to the wall stays.
In the last 0.4 s a spin is tidied up if it would end within 14° (fading out at 23°), less
than on a jump. After the touch the help with the balance lets go with the skis 29° to 40°
across the path, and forward or backward it stays.

**Must:** a held stick without a flick never starts anything, and plain airs are as safe as
without tricks. In airs of 7.5 m in the superpipe robots with uneven thumbs land a 540, a
180 against the turn and a backflip on 8 of 10 tries when they let go 0.75 s after the lip.
Half a second earlier more than half of the spins fall, and a backflip, which keeps its
whole throw, stands every second time but seldom clean. Later more than half fall from
half a second on with the 540 and from three quarters with the backflip. The slower 180
forgives more.
In airs of 3 m the spins still work, a backflip less than every second time
(`crates/firn-world/tests/lips.rs`, example `lips`).

### 8.6 Crashes

- A skier sliding seated at speed with the boots forced into a full split
  falls before the balance assist can spring them upright. This needs snow
  contact and excludes an active grind.

- **Binding release.** A ski releases when twist or forward-lean torque at the
  boot stays at twice a threshold for 30 ms, or a little above it for longer.
  While skiing the thresholds are 300 N·m and 700 N·m, far above a real binding,
  so that a hard stop at 60 mph on rough ice keeps the skis on. In a fall they
  are 70 N·m and 280 N·m.
- **Fall.** Torso or head load on the snow, a body angle past recovery, or a
  hard hit on a tree or rock starts a crash.
- **Body.** Fifteen bodies and two skis take over with the speed and spin they
  had. The joints stop where human ones do, and limbs, trunk and skis keep out of
  each other. Penetration corrections stay out of the velocities.
- **Muscles.** The skier is never just limp. The legs first hold on to the turn
  while the arms go out for the snow (0.35 s). A body that rolls tucks in and
  covers the head. One that slides turns its feet downhill and lies on a hip, or
  on its belly. A hard blow takes the strength away for a moment. Muscles add no
  more than a set power, and turn the body only while it touches snow.
- **Snow.** It brakes the body from below its middle, so somebody who is caught
  while upright goes over, and somebody who lies flat slides. Groomed snow, powder
  and ice each take speed in their own way: a fall at 20 to 30 m/s slides about 22 m
  in powder, 38 m on groomed snow and 64 m on ice, over slopes up to 40°. Nothing holds on a wall steeper than about 50°. The
  body digs a trench and throws spray from its slip.
- **Skis.** A binding that opens throws the ski off to its side. It tumbles freely
  and brakes so that it stays near.
- **Getting up.** The skier stays down until the player presses A (cross on a DualSense,
  Enter on a keyboard). Sticks and triggers do not count, because whoever falls still
  holds them. Playtest, 2026-12-24: "make it so you don't get up until you hit x to get
  up". Pressed early, the skier gets up as soon as they lie still or slide slowly. It
  takes 0.65 to 0.95 s. Who only stumbles and still stands over the skis skis on.
  Getting up never adds speed.
- **No waiting either.** A press during the slide digs the skier in. A tap on X (square
  on a DualSense) restarts at once.
- **It always ends**: after eight seconds of sliding a press works in any case.
- The same fall goes the same way every time, bit for bit, getting up included.
- **Edge of the map.** Crossing it throws the body high and far back in with a
  burst of snow and a boom. A warning shows for the last 90 m. The run goes on
  from where the body lands, or from the pin.
- **Restart.** Hold X (Square on PlayStation) while skiing or tap it in a fall.
  Return to the start of the selected run or drop. Taking a lift selects its
  exit as the new start. A saved pin takes priority until cleared. Tracks and
  craters stay. Expeditions keep their own rules for retrying a leg.

### 8.7 Robot skiers

`firn-sim` includes scripted pilots that produce the same input struct as a
gamepad: hold an edge, link turns, follow a line, hockey stop, straight-line,
and seeded random input. They drive the tests, the benchmarks, world
validation and the title-screen attract mode.

## 9. Step rate and stability

- Start at 1,000 ticks a second. At 30 m/s that is 3 cm of travel a tick. The
  budget at 60 frames a second is about 240 µs a tick.
- Run the convergence tests at 500, 1,000 and 2,000. Keep the lowest rate that
  passes.
- Four standing regression tests (from Astra): passive contact never creates
  energy; a resting ski settles without chatter or creep; mirrored inputs give
  mirrored paths; halving the step changes steady results by under 2% and
  peak forces by under 5%.

## 10. Character

### 10.1 Skeleton

About 50 bones: pelvis, three spine bones, neck, head, collar, upper arm,
forearm and hand on each side, thigh, shank and boot on each side, six bones
along each ski so the ski visibly flexes, two poles, and spring bones for the
jacket hem, hood, hair and scarf.

### 10.2 Parts and looks

Built in code from a look, which is data (`character/look`): a body (height,
build, hips to shoulders), a skin tone, and for each of twelve parts a style, a
pattern and up to three colours. The parts are hair, headwear, eyewear, face,
jacket, trousers, gloves, boots, backpack, scarf, skis and poles. Each part has
a module of its own under `character/people`, with the list of its styles. A new
style is one more entry at the end of that list. Wardrobe proportions are for drawing only. Equipped mass is
chosen separately in Gameplay. Boots and skis keep their real size.

- Up to four bone weights per vertex, blended as dual quaternions so that
  shoulders, hips and knees keep their volume.
- Four levels of detail: close-ups in the wardrobe (34,000 to 45,000
  triangles), the player (21,000 to 31,000), nearby skiers (10,000 to 15,000)
  and far ones (under 7,500). Each part builds its own simple version.
- Colours, patterns and ski designs are worked out in `skier.wgsl` from a small
  table, so a new colour needs no new mesh.
- Ten ready-made looks are in `data/looks.ron`.
- The wardrobe keeps up to 100 distinct outfits, including the look worn
  before a shuffle. Use [ and ] or the two triggers to browse them. Undo
  still steps through individual edits.
- A look packs into a text code of 57 characters: a version, the look and a
  check sum. Anything else is refused.
- An outfit is made on a worker and has 10 s, twice. If it cannot be made, the clothes the
  skier has on stay, or those of a new player show, and the wardrobe says so. It is tried again
  when it is chosen anew, or after 1, 2, 4 minutes and so on.
- `Renderer::others` is a list of other skiers, set per frame, each with a pose,
  a look, skis and a fade from 0 to 1.

### 10.3 Animation, every frame

1. Take pelvis, upper body, boot poses, ski shapes and controller state from
   the interpolated snapshot.
2. **Legs:** two-bone IK from hip to ankle. The boot bone sits exactly on the
   physics boot. Knees point into the turn. A soft limit near full extension
   stops knee pop. If a leg cannot reach, the pelvis drops the least distance
   that lets both reach.
3. **Spine:** spread the pelvis-to-upper-body rotation across the spine bones.
4. **Head:** look where the skier will be in about a second, within neck
   limits.
5. **Arms and poles:** two-bone IK to hand targets. A pole plant fires just
   before an edge change, but not while going for speed; the tip stays pinned to
   the snow while planted.
   Hands go forward in a tuck, wide in powder, and flail in proportion to how
   hard the controller is working.
6. **Flight** (`character/flight.rs`; Playtest, 2026-12-24: being in the air looked
   goofy): low before a lip, then stretched over it with the arms coming through;
   knees and chest draw together; a flight of more than about 2 s opens out in the
   middle and closes again; the eyes go to the landing, and in the last 0.6 s the
   legs reach for it and the arms open. It takes a while to come up again after it.
   How much of this shows follows the length of the flight. A hop of 0.4 s only
   bends the knees. Hands, hips and boots are never quite still and never alike,
   and every flight has its own small differences. The same controls as on the snow
   do something here: the stick swings the skis to its side and the shoulders the
   other way, the right stick holds a boot, or up the stretched pose. In a spin the
   arms come in, the shoulders lead and the eyes go ahead of them until they find the
   landing; in a flip the knees come up. Before the snow it all opens again. The
   wind lifts the hem of the jacket.
   The simulation decides where the skier flies and lands. Only here the drawn legs
   and skis leave their place in it, by half a metre at most, and they are back
   before the snow. Hands and poles go round the body, and no shin leans farther in
   its boot than in a hard landing.
7. **Rails:** knees bent, arms out to both sides and eyes on the far end. The arms
   correct more the closer the skier is to falling off.
8. **Layers:** tuck with speed, micro-shake from contact forces.
9. **Spring bones** trail and settle.
10. **Falls:** bones follow the bodies of the fall, blended in over 0.15 s and out
    over 0.4 s. Poles swing from their straps, stay above the snow and out of the
    chest. Back on the skis the skier shakes the snow off.

Snow clings to clothes after a crash and fades. Goggles reflect the sky.

## 11. World

### 11.1 Shape

Firn 0.1.0 has one playable mountain, **Alderhorn**. Its 13 starts include
three terrain parks, two race courses and the full Top to Town descent.
A player can reach every start with the first set of skis. The earlier
locations below are historical design notes and offline simulation fixtures.
[Mountain files](docs/mountains.md) describe their terrain and runs.

The first is **Mount Firn**, a mountain face about 3.2 km square with about 1,200 m of vertical:

- A summit ridge with six drop points.
- Open bowls at 30 to 40°, couloirs at 40 to 50°, cliff bands with drops of 3
  to 10 m and ways through, a field of spines, pillows in the trees, glades.
- One groomed piste from top to bottom with rollers, banked turns and a steep
  pitch.
- A cat track, aprons below the steeps, and a valley runout.

Three more are built, and `docs/places.md` plans twelve:

- **The Kiln**, a lone volcano in a frozen sea, skied off every side and through its
  crater. Shaped from real elevation data of Mount Edgecumbe, Alaska.
- **Stormglass**, two icy ravines under a bare dome, with forest below. Shaped from
  real elevation data of Mount Washington, New Hampshire.
- **Paperwood**, a made-up birch forest hill with stream beds and ways that split.

Each drop has a marked line. Its run keeps between a gentlest and a steepest fall
where the file says so (`pitch`), has no tree or rock in the middle, and its jumps
stand beside the line, never on it. A test holds every place to this.

The **Terrain Park** (Playtest, 2026-12-24: "testing out different jumps") is a small
hill of its own with nine lanes side by side: first tables, a flow line of rollers,
berms, doubles and hips, side hits, a garden of 18 rails and boxes, a pipe, a step line, a table
line, cliffs and wind lips in natural snow, and one big air. Every jump is shaped for
the speed of a skier who glides from the top of its lane. Flights from 20 % too slow
to 5 % too fast land equally softly, faster ones firmer. Lips are marked with flags
and dye, so they can be read in flat light. Holding restart goes back to the run-in
of the part just tried. Robots ride every part as a test. `docs/parks.md` explains
the file.

**Halfmoon** (Playtest, 2026-12-24: "jumps and grinds and half pipes") is a place of
curved walls: a superpipe after the FIS venue requirements (6.7 m walls, a 17° floor),
with a second start that drops in over the lip, a mini pipe, a winding riverbed, a
bowl, a spine and a wedge. The superpipe is 330 m long at 17.5°, twice what the rules
ask for: nine or ten airs. Playtest, 2026-12-24: "it just doesn't quite feel "fun" enough
yet". A short steep roll-in leads to the first wall at about 55 km/h. At the end the
walls sink, and the hill rises again so that everybody stops by themselves. The mini
pipe comes down into the same open finish. The place
has `laps: true`: a restart goes back to the top of the pipe one is in, or came down, and
the way out shows that key to everybody. The walls are exact shapes laid over the grid.
The player steers left up one wall and right up the next. Hidden help turns the body
in the air and moves it toward or away from the wall by at most 0.25 g, never along
the pipe. Away from curved walls the skier is unchanged, and a test holds it to that.

**Clatter Hill** (Playtest, 2026-12-24: "let's also make a slalom course too") has two
race courses side by side, a slalom and a giant slalom, each a start of its own. The
clock runs from the wand to the finish. A missed gate adds 2 s and is shown at once;
poles bend when they are hit and cost nothing. Time, best time and the split against
the best run show only here, and best runs are kept with the settings. Restart goes
back to the start gate. Gates are data (`courses` in the place's file) and never touch
the ground or the simulation. The air is still there in every weather. The slalom falls
105 m on 7 to 11.5° with gates 18.5 to 31 m apart, about twice as far as real ones: this
skier gets 2.7 m across in a turn of 1.2 s. Somebody with full stick, a quarter of a
second late and go held 60% of the time skis it at about 50 km/h and misses one of its
28 gates. `docs/courses.md` has the measurements.

**Nightjar** is the agent's first connected mountain following vrennat's
request to revisit the maps. Lamplighter and Bell Tower start together.
A rock tooth and a bell mark the fork. The left side is groomed with lamps
for night skiing. The right side takes the steeper line. Quiet Fields and
Back Alley have their own lifts. Five paths join the four lines and two
more cross above the village. The mountain stays loaded across the ride up,
so a skier can cross a previous track on another lap.

A separate **Test Hill** is built from simple shapes: 15° and 25° planes, a
rollover to 38°, a compression, a banked gully, moguls, a powder field over a
firm base, an ice strip, a crust field, a seam between groomed and powder,
and a 3 m drop. It is used by tests from stage 1 and stays in the game.

### 11.2 Generator

`firn-world` builds a place from its description file:

1. **Skeleton:** ridge and valley lines with heights give the large shape, or a
   stored grid of heights does, from real elevation data or from other code.
2. **Fractal detail** with domain warping, scaled by elevation and slope.
3. **Erosion:** water and talus erosion on a coarse grid. Drainage stays
   continuous, so there are no closed pits.
4. **Rock bands:** resistant layers form cliff steps.
5. **Sculpt stamps:** an ordered list of bowl, couloir, cliff band, spines,
   roller, wind lip, pillows, piste, cat track, flatten, raise, lower and
   smooth. Stamps are data, applied without destroying what is under them.
6. **Derived maps:** slope, aspect, curvature, wind exposure in eight
   directions, horizon, tree density, rock exposure.
7. **Placement:** trees and boulders by density map; drop points.
8. **Validation:** statistics against the fitted targets, and robot skiers
   that must complete a line from every drop point.
9. **Cache** to disk, one file per place. It is used only while the place's files
   and the builder are the same. The browser build downloads the prebuilt world of
   the one place that is skied.

The ground is a 2 m height grid plus deterministic fine detail. The physics
and the renderer call the same function.

- The fine detail never repeats. Skis crossing even ripples hop in time with
  them, which looks and sounds like a machine. Bumps are 6 to 10 m apart, with
  15% of the height 3 to 5 m apart, and at most 16 mm high.
- Each steep start opens on its own graded, banked floor of 25 to 35° for the
  first 100 m or so, clear of trees and rocks, then takes on its own shape.
- Pipes, bowls, quarterpipes and hips are exact curves laid over the grid
  (`firn-sim/src/transition.rs`), because a 2 m grid cannot hold a wall of 82°.
  Skis touch the curve itself. They have their own mesh, dye lines and ski lines.

"Sculpted" is delivered as the stamp list and a small in-app editor: pick a
stamp, place it on the terrain, adjust, save. vrennat does the real sculpting
afterwards.

### 11.3 Real mountain data

`cargo xtask terrain-fit` downloads a few 1 m bare-earth tiles of alpine
terrain and measures slope distribution, roughness by scale, cliff fraction,
gully spacing and curvature. It writes the targets, with tile ids, source and
licence, to `data/terrain_targets.ron`. A search then fits the generator
parameters to those targets.

- Sources: USGS 3DEP 1 m (US public domain) and swisstopo swissALTI3D (open
  with attribution). Confirm coverage and licence at download time.
- Not Copernicus GLO-30: it is 30 m and includes treetops.
- Tiles are cached outside Git.
- One cropped real tile can be loaded as a test level, to sanity-check scale
  before trusting the generator.
- If the download fails, use built-in targets marked `unfitted`, log it, and
  continue.

### 11.4 Trees and rocks

Three conifer shapes and several boulders, generated in code, faceted and
snow-capped. Trunks are collision cylinders. Rock shows where snow is thin,
and skiing on it grinds, slows and usually crashes.

### 11.5 Scenery

At any moment of a run there is something to look at near, in the middle distance
and far away. Every drop has a character of its own and a landmark that shows from
its start and is passed on the way. `docs/scenery.md` explains the data.

| Drop | Character |
| --- | --- |
| 1 Bellwether | A great bell at the start, a rusty lift with red chairs that crosses the run, hay barns |
| 2 Needle Gate | Two rock needles to ski between, then more of them, blades and an ice wall |
| 3 Kestrel Comb | Rows of leaning blades, a radio mast, birds, a hut |
| 4 Blue Amphitheatre | Blocks and curtains of blue ice, then a refuge with lights and smoke |
| 5 Chalk Flute | Pale pillars, avalanche barriers, a creek with a footbridge |
| 6 Lantern Road | Lanterns down the whole piste, a summit hut, a gondola that runs |

A village, a church and a frozen lake lie in the valley. Groves, dead trees, bent
firs, brushwood and boulders follow height, steepness and shelter. They stand in
groups with ways through them. Solid things keep 12.5 m from the marked lines, 30 m
around a start, and out of the way of jumps. What looks solid can be hit where it is
drawn, or it is out of reach. Brushwood and bent firs under 2 m give way.

## 12. Rendering

### 12.1 Art direction

- **Shape:** smooth rolling snow; faceted, chunky props and character.
- **Colour:** cobalt and cyan shadows on snow, warm near-white highlights, a
  deep gradient sky, bright primary outfits.
- **Light** uses long shadows, restrained bloom and sun glints by day.
  Night uses moonlight, a skier's headlamp and local pools of light below
  park floodlights.
- **Texture:** painted, low-frequency and procedural. Nothing photographic.
- The **interface** keeps the angled Firn wordmark, warm route markers and
  open views of the mountain. Quiet charcoal backgrounds support pale type
  and a cool focus mark.

### 12.2 Frame

1. Shadow maps.
2. Depth pre-pass.
3. Ambient occlusion at half resolution.
4. Main pass: HDR, forward shading, 4× MSAA.
5. Particles, with soft depth fade.
6. Post, at the size of the picture: motion blur, fog and light shafts, bloom,
   light meter, lens flare, local contrast, white balance, tone map, colour
   grade and sharpening. A picture smaller than the window skips the
   sharpening here.
7. For a smaller picture: enlarge it to the window and sharpen it.
8. Interface.

### 12.3 Terrain and tracks

- **Geometry clipmaps:** nested grids centred on the camera, displaced in the
  vertex shader, morphing between levels. The finest level has 5 cm spacing.
  No mesh is rebuilt on the CPU when snow deforms.
- Each level reads a scrolling height and material texture, updated in strips
  as the camera moves and where tiles changed.
- **Trails look the same from near to far.** They do not depend on the grids.
  Every pixel reads them from maps that follow the viewer, and each coarser map
  holds the average of the finer one, so a trail gets thinner and fainter with
  distance and never wider or dotted. From 50 to 450 m the tint grows to 1.8
  times that average (`stainTint`), or the line would vanish on a far face:

  | Map | Texel | Reaches | Holds |
  | --- | --- | --- | --- |
  | Profile | 12.5 mm | 19 m | The print of each ski and pole |
  | Lines, five maps | 2.5 to 40 cm | 38 to 610 m | Each ski's track as a clean line |
  | Cells | 5 cm | 77 m | Height change and loose snow |
  | Blocks | 20 cm | 307 m | Height change, and how much darker the snow is |
  | Archive | 80 cm and seven smaller copies | 4.1 km across | How much darker the snow is |

- Cells are averaged along a trench and never across it (`soften` in
  `trails.rs`), so a wall that crosses the grid at an angle is straight.
- Ground that comes into a map is printed again from the ski lines and the
  shelf. A replay has maps and lines of its own.
- Height textures are read with explicit texel loads, since 32-bit float
  textures are not filterable in core WebGPU.

### 12.4 Snow shading

| Effect | Technique |
| --- | --- |
| Soft, deep look | Wrapped diffuse with a blue subsurface tint in shadow |
| Sparkle | View-dependent hashed glints, stable with distance. Density and size follow grain type: most on surface hoar and cold new snow, none when wet. |
| Surface type | Roughness, tint and detail normal per snow type: matte powder, striped corduroy, glossy blue ice, rippled wind-pack, dull wet snow |
| Tracks | Normals from the deformed height; cavity darkening; glossier where compacted; short screen-space contact shadows on rims. A pixel that covers a long strip of snow at a flat angle takes up to 8 samples along it, so thin lines do not break into dots |
| Falls | Every part of the body and both skis mark the snow where they touch it (`crash/marks.rs`, `smear` in `grooves.wgsl`): a trough with clods around it in soft snow, a shallow combed smear with crumbs on firm, flat white scratches on ice. Marks stay for the session, and a replay digs the same trough |
| Weather | The contact profile's surface descriptors drive all of the above |

### 12.5 Light, sky and air

- One sun, fixed for a run. Terrain shadows are baked once from the horizon
  map. Two shadow cascades near the camera cover the skier, trees and tracks.
- A physically based sky lookup, graded toward saturation, with a cloud layer
  and distant ranges. Ambient light comes from the sky.
- Height fog with sun scatter. Light shafts are marched through the baked
  terrain shadow.
- Shadows of fair-weather clouds drift over the mountain.
- Storm days: flat light, falling snow, wind-blown spindrift on ridges.
- Slopes keep a sunny and a shady side at any height of the sun (`sunOn`), and
  sky light comes from above and from the side away from the sun (`skyOn`), so
  that bumps can be read in shade and in flat light.
- Haze is thin and blue in the heights, thicker in the valleys, grey in a storm.

### 12.6 Particles

Thrown snow is a thin veil of many small puffs with grains in and around it,
neither a cloud nor a heap of flakes. A compute shader works out where every
piece is from the age of its parcel, so nothing is stored from frame to frame
and replays look like the run.

- **Where it comes from.** The simulation says how much snow each half of each
  ski throws to each side. It comes up from under the whole width of the ski. In
  deep snow a third of it rolls over the ski instead, falls behind and parts
  round the shins (`roll` in the table). Then it keeps to its own path in the
  world, so the skier leaves it behind.
- **Over the tips.** The leading curl travels with the ski briefly and
  breaks into grains over the tips. The renderer estimates its speed from
  the recorded sweep. Near the eye, only this part can come close enough
  to see individual grains beside a glove.
- **Sluff.** Broad moving lobes follow the released surface layer. They
  cast shadows and leave broken deposits behind. Gusts can take fine snow
  off the top as the heavier part runs downhill.
- **Fingers.** Snow that leaves one spot flies in one direction, some of it fast
  and some slow, and so draws itself out into a finger of four puffs with fine
  threads along it. The fastest leans out and falls back, so a sheet curls. Snow
  lies in lumps, and one lump can be followed from picture to picture.
- **Thin.** It is packed and white for some 20 cm off the ski. Beyond that one
  sees the slope and the trees through it. Where it is thin it is grains with air
  between, never grey haze.
- **How high.** The more a ski cuts, the more snow flies, and the higher: a hard
  slash throws a sheet more than twice as high as a gentle turn. Straight
  running throws very little, to both sides (`run`).
- **How it ends.** Full gravity and air drag, and wind. All of a throw is down
  about a second later, but for a little of the finest snow, which hangs a second
  longer and drifts. One sees through that, and it is never over the skier.
- **Light.** The same as on the slope it came from: the same sky and tint in the
  shade, only a little brighter where it is thin, and the sun where that shines.
  Against the sun it lights up and grains flash. A small grid of 15 cm cells
  round the skier holds how much snow hangs where, for its sunny and its shaded
  side. Brighter than the slope in the shade is wrong, for it looks pasted on.
  Darker or evenly grey is wrong too: that is smoke.
- **By kind of snow** (`data/spray.ron`, reloads while the game runs). Powder:
  a soft veil that rolls round the shins. Groomed: a low, fine fan. Ice: a
  thin, fast, short scrape that flashes. Crust: a fan with a few chips. Corn:
  heavy wet clumps that fly far. The simulation decides how much snow flies,
  where and how fast. Dense snow cut from below powder looks packed.
- **The skier stays readable.** Puffs between the camera and the skier's back and
  head are thin, and creases of what stands behind the spray do not show in it.
  In a fall the gap follows the body, however it lies, and is wide enough for
  arms and legs.
- **Cost.** At most 0.5 ms of graphics time on average and 1 ms in the thickest
  second, on an M4 Pro at 1512×982. What costs is painting the same pixels again
  and again, so puffs that others bury are left out, near the camera only some
  are drawn, and of very faint ones a few stand for all.
- **Landings and falls.** Both skis push snow out to the sides as they come
  down, more the harder the landing and the softer the snow. The many blows of
  a fall are joined to at most 14 bursts a frame that keep the snow and push.
- **Weather.** Falling snow in two layers of depth. From 4 m/s of wind on,
  ribbons of fine streaks run low over the slope.

### 12.7 Character, trees and post

- GPU skinning. Trees and rocks are instanced with three detail levels, then
  impostors, with dithered cross-fades. Trees near the camera fade out.
  Scenery far away is drawn once, without the depth pre-pass.
- The far shadow map is drawn every fifth frame, and at once after a cut or
  5 m of travel.
- Bloom from a downsample chain; lens flare from the bright pass; camera
  motion blur from depth, never on the skier; tone map and grade from a lookup.
  A pixel that is broken or far too bright cannot spread.
- The same chain carries brightness, for a slow and weak light meter and for
  local contrast. White balance makes sunlit snow white and leaves shade blue.
- Wide lenses bend the picture in the vertex stage. Every shader places points
  with `onScreen` and finds view rays with `lookAlong`.
- `docs/picture.md` ranks these techniques, with what was left out and why.

### 12.8 Tiers

| Tier | Default on | Differences |
| --- | --- | --- |
| High | Mac native | Everything above |
| Medium | Browser | 10 cm finest clipmap with 5 cm normals, 40% of the particles, cheaper occlusion and shafts |
| Low | Optional | Medium terrain and particles, nearby shadows only, no soft shading or light shafts |

The Graphics section can limit distant shadows, soft shading and light shafts,
snow particles, bloom and flare, and sharpening independently of the base tier.
Automatic scaling can still reduce lighting and particles to meet the frame
budget. Neither a tier change nor a temporary reduction overwrites a preference.

The browser build uses WebGPU only, with core features.

## 13. Camera, sound and touch

### 13.1 Camera

A view is a mount, a lens and a camera body, all numbers in `data/camera.ron`:
where it is held, how fast it gives way, how much it sways, how wide and how
bent its picture is, and its shutter.

- **Action cam (default):** a small wide camera on a pole behind and above.
- **Chase** sits further back with a plain lens.
- **Helmet** and **Chest** look along the path. Small rotations and vertical
  movement follow pressure, chatter and landing compression. The chest mount
  has more give than the helmet. Both step back on a fall.
- **Ski height:** low beside the tails. **Drone:** high behind, comes round late.
- Scout gives free flight at a drop point.

On snow, the camera button cycles through Action cam, Helmet, Ski height and
Drone. vrennat chose these four to keep the most distinct views close at hand.
Starting a run in Chase or Chest adds that view after Action cam or Helmet
respectively. Replay cycles through all six mounts and the director.

In a fall every view steps back within half a second to one place: 5 m behind and
to one side, the whole body in the picture, clear of snow, trees and rocks. It
turns slowly, never with the skier, and keeps drops off the lens. When the skier
stands it goes back behind them.

All follow the direction of travel, not ski yaw, so stops and slashes stay in
frame. They leave out part of the slope's steepness, so that the horizon stays in
the picture and a rollover never hides what is below. Damped springs, slight roll
into turns, wider view with speed, compression on landings, shake on impacts.
In a flight of more than 0.8 s the camera eases back and lower, looks along the
path and then down to the landing, and closes in with it (`air` in the data;
`aloft` is the share a view takes). An edge ahead never pulls the picture down.
Shake, blur, bent edges and snow on the glass each have a slider to zero, and
Reduced Motion turns off all of them but the bent edges.

### 13.2 Sound

Native and browser builds embed the same 48 kHz mono PCM recordings and mix
them to stereo through `cpal`. The audio thread reads simulation snapshots.
Continuous layers crossfade random sections at fixed speed. Movement changes
level, texture and brightness without pitching a note up as the skier accelerates.
Each one-shot has three takes and skips the last one played.

| Voice | Driven by |
| --- | --- |
| Edge on firm snow | Edge force, slip speed, hardness: clean hiss when carving, harsh scrape and chatter when skidding on ice |
| Glide | Speed and snow type |
| Powder | Sinkage and speed: soft low rush |
| Sluff | Mass, speed, distance and bearing of snow moving nearby, including in replay. The rolling sound can continue past stopped or airborne skis |
| Wind | Airspeed and direction relative to the camera. The bright rush softens as the skis leave the slope and returns on approach |
| Passing trees and rocks | Near misses follow the side of the camera that passed the object. The skier's height above the object matters |
| Rails | Steel, plastic and wood each slide with their own sound, by speed and weight, and knock when getting on or off. Base and edge sounds stop while riding a rail |
| Impacts | Soft or firm landings, pole plants, edge sets, bindings, crust, tree and rock hits, falls and slides |
| Menu | Short catches, taps and brushes |
| Ambient | Weather, altitude and nearby trees |

A limiter sits on the output. The browser starts audio on the first input.
There is no music.

### 13.3 Haptics

Low-frequency rumble follows compression and powder load. High-frequency
rumble follows edge slip and chatter. Landings thump.

Mac rumble uses GameController and CoreHaptics. Windows uses direct HID
output for a single identifiable DualSense or DualSense Edge and `gilrs`
for other controllers. Linux uses `gilrs` and the web uses the Gamepad API.

**Adaptive triggers** (Playtest, 2026-12-24: "can we add adaptive trigger (dualsense)
support?"), on macOS and Windows with a DualSense. In Classic and Two Feet,
the left trigger
gets stiffer with speed and shakes when the skis scrape over hard snow. The
right one is light until the poles push. In Trigger Turns each reports the
outside ski for its turn, accounting for skiing backwards. The first part
of the pull follows the transfer between boots. Harder pressure deeper
in the pull reports compression. Skidding adds a finer vibration to the
low rumble of an edge under load. Both release in
the air, in a fall, in menus and when rumble is set to zero. The numbers
are in `data/haptics.ron`.

## 14. Game shell

- **Expedition** is a solo option on the title screen. Six descents share
  three recoveries. The first five give a seeded choice of lines. Huts after
  the second and fourth let the skier borrow skis. Finish the longer sixth
  descent upright to win. Results show elapsed ski time, completed vertical,
  peak speed and falls, with a fresh seed one selection away. The trip stays
  in memory and uses the same skiing and landing rules as free riding.

- **Drop in** starts the last choice with one press on the title screen.
  **Choose a run** opens Alderhorn's lines, terrain notes, elevation profile,
  conditions, skis and light. **Terrain parks** filters that list to Freight
  Yard, Spillway and Juniper Park.
  From pause, previewing a different setup leaves the live run intact until
  the player drops in. Back returns to the item that opened the picker.
  Pause also offers resume, restart, clear pin, replay, mountain map, skier,
  settings and leave run. The map has the option to clear tracks.
- **Skier** opens the wardrobe from the title or pause menu. The camera
  frames the edited part. All body, face, hair and colour controls are
  available immediately. A kit change keeps a customized skier. A share
  code includes the body, face, clothes and gear.
- A new profile earns equipment from clean tricks, run finishes, clean
  races and completed expedition legs. Rewards live in the local settings.
  Recorded playback never advances the track.
- **Dialogs:** clearing tracks, ending a run, quitting and resetting settings
  ask first, with Cancel focused.
- **Automatic pause:** a live run pauses when the window loses focus
  or the controller in use disconnects.
- **Pin:** Y sets it where you stand. Holding X returns to it. An option clears
  all tracks for fresh snow.
- **Mountain map** replaces the uphill camera at vrennat's request. Pressing
  the touchpad, D-pad left or M freezes the skier and shows the current face,
  trails, lifts and restart pin. Find the skier, pan, zoom, inspect a route
  or mark a location to follow. A waypoint is independent of the restart pin.
  The skied line can show speed, load or slip. Restarts break the line.
- **Gondolas** give solo skiers another lap on the same snow. D-pad right
  or L near the bottom station boards from skis or the map. Only runs by
  that lift's upper station qualify. Previewing a route breaks ties.
  Back cancels, Confirm skips and reduced motion goes straight to the top.
  Boarding starts a fresh replay and stats, preserving the pin and tracks.
- **Replay** shows the last run from recorded poses with several camera angles.
- **Conditions:**

| Preset | Story |
| --- | --- |
| Bluebird powder | Three cold storm days, then a clear calm night and a sunny morning |
| Spring corn | An old settled pack with daily melt and freeze; sunny aspects soften, shaded ones stay hard |
| Storm day | Snowing, flat light, strong wind: scoured ridges and deep lee drifts |
| Boilerplate | Rain, then a hard freeze: ice on the piste, breakable crust off it |
| Custom | Seed and sliders |

- **Settings** has six sections. Each can be reset separately. Preview in Camera,
  Display and Graphics keeps one adjustable row over the scene. It uses the
  moving skier from the title or the same frozen moment from pause.
  - **Interface** groups menu and HUD size, units, the on-snow HUD and button hints.
  - **Controls** groups look sensitivity, vertical and horizontal inversion,
    stick dead zone and vibration. The guide opens on Skiing and returns to the same row.
  - **Camera** offers all six starting views, field of view offset, lens
    curvature and reduced motion. Reduced motion suspends shake, blur and snow
    on the lens while retaining their individual strengths.
  - **Display** shows the scene and UI dimensions, render scale and a performance
    overlay. Native builds offer an FPS counter or detailed metrics and can
    limit the build label to menus and feedback. They also offer fullscreen,
    VSync and frame limits based on
    the display refresh rate. A fixed scale sets both dimensions of the scene to
    50%, 67%, 75%, 85% or 100%. Auto adjusts between 50% and 100%. The UI
    stays at the full output resolution.
  - **Graphics** sets the base tier and individual limits in section 12.8.
  - **Audio** sets master volume, skis and snow, wind, ambience and menu sounds.
- **Help** opens from the title or pause menu with answers about skiing,
  recovery and gear. It explains the retry rules during an expedition. Three
  more pages pair keyboard and controller glyphs for skiing, tricks and rails,
  and cameras and menus. On snow, a deliberate switch adds a stance mark beside
  speed. With button hints enabled, a backwards landing briefly shows how to
  face forward. Starts, stops, jumps, rails and pipe walls each have their
  own cues. The full controls stay in the guide.
- **Run log** (native builds): one file per run with every drawn frame's body
  and ski positions, forces and exact input. It names the place. The newest 40
  are kept.
  `firn --review FILE` skis one again.
- **Another player** (native builds, only with `--host` or `--join ADDRESS`): on
  the same local network, mountain and snow, the other person is drawn as a real
  skier about 0.12 s late. Nobody collides, and they fade when close. Their
  tracks change the snow under your skis. Run logs record the cuts so a replay
  can reproduce the same run. A small line in the corner tells whether you are together,
  and an arrow with the distance points to them when they are out of the picture
  or over 40 m away. See `docs/multiplayer.md`.
- **Tuning tools** (native builds): force and pressure graphs for each ski,
  live parameter editing, two parameter slots with a one-button swap from the
  same starting state, and input recording.
- Settings and pins are saved per user; in the browser, in local storage.

## 15. Performance

Reference machine: MacBook Pro, Apple M2 Max, 32 GB, built-in 3024 × 1964
display.

| Measure | Budget |
| --- | --- |
| Simulation per frame at 60 fps, native | 4 ms at p95 |
| Frame time, native, High | 16.6 ms at p95 at the default render scale |
| Frame time, Chrome on the same Mac, Medium, 1080p | 16.6 ms at p95 |
| Simulation per frame in the browser | 6 ms at p95 |
| Native memory | 1.5 GB |
| Browser heap | 1 GB |
| Start to title | 5 s |
| World from cache | 5 s |

Protocol: release build, four recorded descents (fast carve, deep powder,
repeated tracks, crossing tile boundaries), at least 30 runs each after
warm-up. Report p50, p95, p99, the worst tick, allocations in the tick, peak
memory and the spread between runs.

## 16. Stages

Sim, app and world work can run in parallel once stage 0 fixes the shared
types:

- Sim track: 1 → 2 → 4 → 5 → 10
- App track: 3 → 6 → 7 → 11
- World track: 8 → 9
- Last: 12

Thresholds below are starting values. See rule 3 in section 4.2.

### Stage 0: workspace and contracts

Repository, crates, `xtask`, `cargo-deny` configuration, CI file, shared types
(units, terrain query, snow column, ski preset, input frame, snapshot,
tunables).

Exit: `cargo xtask ci` is green, including a `wasm32` build of `firn-sim`.

### Stage 1: contact laboratory (headless)

Layer mechanics, contact profiles, the pressure law with memory, edge shear,
friction, groove record, contact tiles, spray parcels, Test Hill.

Exit:

| Test | Passes when |
| --- | --- |
| Glide | A block on a slope accelerates as `g (sin b - mu cos b)` within 1% |
| Sinkage | A loaded plate sinks to the depth the curve predicts within 1%, for every preset, and never past the lock limit |
| Load cycle | Residual depth matches `r_u` within 2%; reloading follows the unloading line, then rejoins the first curve |
| Energy | 10,000 random load cycles never return more work than they took |
| Rest | A resting ski moves under 1 mm/s after settling, and an edged ski across a 20° firm slope slips under 1 cm in 10 s |
| Mass | After compaction, displacement and spray, total mass is unchanged to 1 part in 10⁶ |
| Iterations | Snow state is identical whether the solver takes 1 or 8 iterations |
| Shear | An edged plate holds below `S_f * e * L` within 2%, yields above, and cuts at the configured force |
| Crust | Below `p_break` it sinks under 5 mm; above, it breaks and stays broken |
| Mirror | A mirrored set-up gives a mirrored result |

### Stage 2: flexing ski and the sled

The equilibrium beam solve, contact stations, and a rigid sled holding two
skis at a fixed edge angle.

Exit:

| Test | Passes when |
| --- | --- |
| Beam | Tip deflection and twist of a uniform cantilever match the textbook formulas within 1% |
| Pressure | On flat firm snow a cambered ski loads tip and tail first, and the middle takes more as load rises |
| Sled turn | On soft and firm groomed snow with groove memory on, the path is a stable arc whose radius falls steadily from 20° to 60° of edge. Report radius against sidecut radius × cos(edge angle); from 45° up it should be within 25%. |
| Groove | With memory on, afterbody penetration stays above 80% of the penetration under peak load |
| Elastic comparison | Run the same sled with the elastic law and report the difference in path and afterbody grip |
| Washout | Raising speed past the edge capacity gives a smooth slide, not a snap |
| Convergence | 1,000 against 2,000 ticks a second, 16 against 32 elements, and 96 against 192 stations each change steady radius by under 2% |
| Ice soak | 10,000 ticks on the hardest preset with no growing oscillation |
| Cost | Two skis solve in under 120 µs a tick at the median |

If the open 2006 Mössner paper gives the sled's dimensions, use them. If not,
use a representative sled and say so.

### Stage 3: app shell

Window, fixed-step loop with interpolation, gamepad and keyboard, debug
drawing, tuning panel with graphs, off-screen capture.

Exit: a capture shows the sled on Test Hill; a 10-second windowed smoke test
exits cleanly; the sled can be driven by hand.

### Stage 4: skier on firm snow

Rigid-body core, the skiing model, controller, steadying hand, one control
setup, drag, chase camera, first audio voices, haptics trait.

Exit:

| Test | Passes when |
| --- | --- |
| Straight run | Terminal speed on 20° firm snow is within 5% of the hand calculation |
| Traverse | Across a 25° slope at 8 m/s, drops under 1 m in 50 m |
| Sideslip and arrest | Flattening the skis starts a slip above 1 m/s within a second; re-edging stops it within 2 m |
| Linked carves | Ten turns in a row on 15 to 20° with slip angle under 3° mid-turn |
| Skidded turns | Holds 12 m/s or less down a 30° slope |
| Hockey stop | From 20 m/s on 20° firm snow, stops within 35 m without a highside |
| Edge change | Completes in 0.3 to 0.8 s with visible unloading in the force trace |
| Grip order | Across firm presets, the edge angle at which a carve lets go ranks as the estimate in section 6.4 predicts |
| Steadying hand | Never adds speed; stays within its bounds; what it does is logged |
| Soak | Twenty seeds of 10 minutes of random input: no invalid numbers, speed stays under 80 m/s |
| Mirror | Mirrored inputs stay within 1 mm over 5 s |
| Response | A stick step changes edge angle within 50 ms and reaches 90% in 250 to 400 ms |
| The other way | From full stick to full stick on firm snow at 9 and 16 m/s the path stops turning the old way within 0.24 s, has 70% of the new turn within 0.7 s and 90% within 1 s (powder a third longer), and never drops below half of it again |

### Stage 5: powder and mixed snow

Deep-snow contact, rocker and taper, tip dive, crud, breakable crust, spray.

Exit:

| Test | Passes when |
| --- | --- |
| Standing | In 50 cm of cold powder the skier settles to 15 to 35 cm within 2 s, without bouncing |
| Float | Steady sinkage at 15 m/s is at least 25% less than at 5 m/s |
| Pitch | Tips ride 1 to 6° above tails at speed |
| Tip dive | Forward stance below 6 m/s in deep snow submerges the shovels; correcting within 0.5 s recovers |
| Width | The powder ski sinks at least 20% less than the carver |
| Firm base | Sinkage never exceeds new-snow depth by more than 2 cm; in 15 cm of new snow the base carries over 30% of the load |
| Powder turns | Eight linked turns on 30° in 40 cm; edge shear supplies under 20% of the sideways force |
| Own track | A second pass sinks at least 40% less and is faster at the same point |
| Seam | Powder to groomed at 15 m/s without a crash and with a continuous force trace |
| Crust | Breaks at the configured pressure; gliding straight survives |
| Sweeps | Speed, width, rocker, mass, stance and depth sweeps saved; more mass sinks more, more width and more speed sink less |
| Budget | The simulation budget in section 15 holds on the deep-powder descent |

### Stage 6: terrain and snow rendering

Clipmaps, height and material textures, snow shading, visible tracks, track
memory, particles, shadows, sky, fog, bloom, tone map, MSAA.

Exit: captures show sparkle, blue shadows, a carved groove pair, a powder
trench with rims, a backlit spray plume, and a line visible from 500 m. The
frame budget holds. Deforming snow triggers no mesh rebuild.

### Stage 7: character

Skeleton, generated mesh, skinning, IK, pole plants, head look, layers, spring
bones, flexing skis, snow cling.

Exit:

| Test | Passes when |
| --- | --- |
| Foot lock | Boot bones sit within 1 mm of the physics boots over a recorded run |
| Limits | No joint leaves its limits |
| Continuity | No knee or elbow snap: joint angular acceleration stays under its bound |
| IK units | Reach, pole direction and full-extension cases pass |
| Captures | Turntable, both carve directions at 60°, tuck, powder, air, pole plant |

### Stage 8: world

Generator, erosion, stamps, derived maps, placement, fitting tool, cache,
sculpt editor.

Exit: generator statistics sit within tolerance of the fitted targets (or the
log says `unfitted`); no closed pits; robot skiers finish a line from every
drop point; captures from each drop point and from the valley.

### Stage 9: snowpack and weather

Layer evolution, archetypes, presets, mapping to mechanics and appearance,
conditions menu.

Exit:

| Test | Passes when |
| --- | --- |
| Mass | Layer mass equals snowfall minus melt and wind transfer to 1 part in 10⁹ |
| Heat | Heat accounting closes within 1% |
| Settlement | New snow densifies steadily over two days |
| Aspect | After a warm sunny day and a clear night, the sunny aspect has a crust and the shaded one is still cold and dry |
| Wind | Lee slopes are deeper than windward ones and topped with wind-packed snow |
| Hoar | A clear calm night grows surface hoar on sheltered open slopes only |
| Rain | Rain then frost leaves an ice or crust layer |
| Felt | A robot skier's speed and sinkage differ measurably between two aspects of one slope |
| Seen | Captures of two aspects differ |

### Stage 10: crashes

Ragdoll, binding release, body-snow contact, tree and rock collision, restart.

Exit: 1,000 random crashes with finite states, bounded energy and conserved
snow mass. Check stop time, height, speed gains, limb motion, turns and ski
travel with `cargo run --release -p firn-sim --example crash`, which measures 264
falls. Every one of them ends with the skier on the skis again, no joint more than
8° past what a person can do, loose skis stop, and restart works at any time.

### Stage 11: game shell and feel

Menus, drop points, pin, mountain map, replay, camera polish, full audio mix,
haptics, settings, tiers, the remaining post effects, falling snow.

Exit: a scripted input run goes title → conditions → drop → ski → crash →
restart → pin → return → quit without error, with a capture at each step.

### Stage 12: browser build and hardening

Browser bundle, WebGPU smoke test, native-against-browser determinism
measurement, full performance protocol, soak tests, README, final build log.

Exit: every item in section 3. Before serving the bundle locally, check that
the port is free. If no browser tool is available, log the browser test as
unverified.

## 17. Hands-on checks for vrennat (after the run)

These do not block the run. The run prepares a tuning sheet that names the
parameters behind each one.

| Check | Try |
| --- | --- |
| Carving | A long carve, tighten it, release early, drift, recover grip, link the other way |
| Ice | The same on Boilerplate. Is the difference right? |
| Powder | Bluebird powder on the powder ski: float, slash, tip dive and recovery |
| Steadying hand | Strong enough to feel good, light enough not to feel steered? |
| Triggers | Do extend and flex earn their place? |
| Camera | Speed sense, steep rollovers, landings |
| Sound and rumble | Can you hear and feel grip going away before it goes? |
| Look | Does it read as the era, and is the snow the star? |
| "Another run" | After ten minutes, do you want one? |

The A/B slots in the tuning tools are there for blind comparisons from the
same starting state.

## 18. Out of scope

Slab avalanches and cascading releases, scoring, tricks, music, Steam
packaging, phone builds, touch controls, a modelled character, commissioned
audio, weather that changes during a run, photo mode.

Multiplayer was on this list. It now has its own plan and stages in
[docs/multiplayer.md](docs/multiplayer.md) and is not part of section 16.

## 19. Open questions

None blocks the run.

1. A real day on snow to tune against: which skis, which conditions?
2. Minimum phone and browser targets, when those matter.
3. Whether to commission a modelled character and recorded sound later.

## 20. Sources and how far they were checked

| Source | Used for | Status |
| --- | --- | --- |
| Mössner et al., Scand. J. Med. Sci. Sports 24(3), 2014: hypoplastic against elastic ski-snow contact | Groove memory | Abstract checked by the agent on 2026-12-23. A sledge on skis, turns of 67 m and 42 m. Largest path error 0.44 m and 0.14 m with the plastic law, 0.6 m and 7.5 m with the elastic one. Two runs. |
| Mössner et al., J. Glaciology, 2013: mechanical properties of snow | Hardness and shear ranges | Search summary confirms force proportional to displaced volume. The ranges are as Astra quoted them. |
| Mössner et al., 2006: ski-snow contact for a carved turn | Sled set-up, equations | Cited by Astra with an open PDF. Not read by the agent. |
| Heinrich et al.: beam model with quasi-static contact | Equilibrium ski solve | Cited by both reviewers. Not checked. |
| Wolfsperger et al., 2021: gliding friction | Friction range | Cited by Astra. Not checked. |
| Wu et al.: snow compaction and ski lift | Rate hardening, float | Cited by Astra. Not checked. |
| Komissarov; Lieu and Mote | Cutting after failure | Cited by Astra. Not checked. |
| Colbeck | Friction against wetness | Cited by Carbon. Not checked. |
| A slalom study of six national-team skiers | Sidecut formula only holds above about 45° | Cited by Astra. Not checked. |
| SNOWPACK and Crocus | Layered snowpack structure | Cited by both. Not checked. |
| `gilrs` feature tables | No rumble on macOS | Older tables checked; the newest row was not visible. |
| `cpal` documentation | Web audio through the `wasm-bindgen` feature | Checked. The lower-latency worklet backend needs nightly Rust, so it is not used. |

Check the original papers before relying on any proposed constant.
