# Firn · skier stability on drop 6

## Baseline

I reproduced the failure at `817889b` with the unmodified test below. One deterministic 15 s script per pattern on the same mountain, default settings, snapshots at 60 Hz. These are paired scenarios, not independent samples of mountains or players.

```sh
nice cargo test --release -p firn-app --lib turning_does_not_spin -- --ignored --nocapture
```

All 11 patterns failed. The test's "falls" counts transitions out of Skiing, including Airborne. Its peak skid is relative to horizontal travel above 2 m/s horizontal speed. Its chest angle compares the horizontal projections of the sum of the two boot forward vectors and the upper body's forward vector. When the skis point apart or the torso bends far forward, those projections can be very short.

| Input | Peak skid ° | Max turns | Across s | Chest ° | Falls reported |
|---|---:|---:|---:|---:|---:|
| no stick | 167 | 0.5 | 0.1 | 163 | 1 |
| hold 0.2 | 15 | 0.0 | 0.0 | 65 | 1 |
| hold -0.2 | 10 | 0.0 | 0.0 | 106 | 1 |
| hold 0.5 | 14 | 0.0 | 0.0 | 63 | 1 |
| hold -0.5 | 13 | 0.0 | 0.0 | 38 | 1 |
| hold 1 | 21 | 0.1 | 0.0 | 78 | 1 |
| hold -1 | 179 | 0.8 | 0.2 | 118 | 1 |
| wave 0.4 | 21 | 0.1 | 0.0 | 54 | 1 |
| wave 1 | 7 | 0.0 | 0.0 | 43 | 1 |
| tap 1 | 18 | 0.1 | 0.0 | 62 | 1 |
| tap -1 | 11 | 0.0 | 0.0 | 147 | 1 |

## Diagnosis, strongest evidence first

I also ran a temporary tick probe against the cached world. It used the app's spawn (drop index 5, x 2850, z 100, 2.5 m/s), preset 0 including wind, AllMountain, SkilledLegs, ExtendFlex and the same 60 Hz stick schedule in 1 ms Sim steps. I logged the controller's intermediate demands and the two ski reports, stopping at the first ragdoll. I use positive right throughout. The app trace prints the opposite sign for horizontal skid and chest. The trace labels a frame with its start time but reads the state *after* stepping. For example, its 1.4 s row is approximately tick 1416. The following times are simulation times.

**1. The fast weight transfer fights the slower edge correction.** In `Controller::drive`, a leftward balance error sends the support point left to push the torso right. That is sensible. But the very same transient push gets two thirds of the vote in the snow force used to choose the edge (58 kg torso and pelvis, 29 kg boots and legs). The opposing acceleration demanded of the feet gets one third, and the opening-edge rule clips even that. This works poorly when a buried ski resists lateral motion through its side as well as its tilted base. The angle-to-force fit in `Bite` omits the bristle and plough terms of `ski/solver.rs`. The controller uses the *unclamped* body push in that mixture, too.

At 1.400 s with no stick, lean was −0.87° against +3.92° wanted and relative speed was −0.213 m/s. The support request hit −0.171 m. The body term was about +0.151 times normal load, the feet term −1.00 m/s² (about −0.12 times gravity normal to the slope). The mixture was still positive. Target edge +4.47°, measured left ski +4.66°, combined snow force **126 N right**, ski yaw +0.27 rad/s against −0.19 wanted. By 1.700 s the skier leaned −5.59° and the left ski was at −9.37°. Negative lean troughs recur around 1.7, 2.9 and 4.0 s. The boots are following a bad request reasonably closely.

In 600 samples at 5 ms spacing over [1,4) s, the requested support was within 1 mm of either limit 372 times. In 221 of those, the filtered edge command and requested side acceleration of the feet had opposite signs. Opposition alone can be intentional. The stronger evidence is the controlled comparison below. The exact part of the snow reaction attributable to the sidewall remains a hypothesis.

**2. Ski steering amplifies the visible wag.** The stance controller braces posture against the feet, then adds steering on both boots. The reaction goes into the body. At 1.400 s the steering term was −9.85 N·m per boot, nearly cancelling the upper servo's 19.5 N·m correction about the normal. The filtered deep-snow factor was only 0.008 even with the loaded edge 44 mm down. The model treats this much of the run as a piste, then increases steering gain up to 2.36× in deeper snow. Removing yaw gains roughly halved early chest motion but barely changed the lean oscillation or time to failure. This experiment also removed individual yaw damping, so it does not isolate the two yaw gains. The horizontal projection exaggerates actual yaw when the torso is bent downhill. The early 31° peak was only 14° measured in the plane of the snow.

**3. The final whip is a different event from the early wag.** At 5.920 s total normal load was 2,861 N. A joint was at its limit and the waist requested 281 N·m against a 260 N·m cap. The controller allocates waist torque from requested leg forces and estimated carried weight before the leg limits, leg stops and actual waist spring are applied. The light pelvis is exposed to the mismatch. Its spin about the normal went from +0.19 rad/s at 5.880 s to −6.4 at 6.000 s. In a separate experiment computing the waist reaction from delivered hip moments and joint pull kept that rate at +0.47 at 6.000 s, but left the initial wag intact and still crashed later. The paths diverge, so this is evidence of sensitivity, not proof of a unique crash trigger.

At 6.650 s the boot forward vectors were 83° apart in 3D. By 6.690 s they were 141° apart. Between those instants their combined horizontal heading changed from +33° to +175° while travel changed by only 0.24°. The controller projects the sum onto the slope and normalizes it. The signed foot spacing in that rotating frame went from +0.33 to −0.26 m. At 6.700 s the waist requested 1,983 N·m. At 6.730 s a left binding release triggered the crash. This is real mechanical loss of control amplified by a failing heading reference. It does not demonstrate a whole skier completing repeated spins.

### Isolation runs

One deterministic no-stick replay each. Peak absolute values from the first four seconds, sampled every 5 ms over [1,4). Each row starts from baseline except the explicitly combined row. These probes are diagnostic changes only.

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

The arc floor is already zero with centered stick. The combined trial still hit 50° chest later. The seven controller-free sled tests passed. Those checks cover simpler surfaces and cannot exonerate every mountain contact.
