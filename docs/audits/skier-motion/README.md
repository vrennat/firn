# Skier motion audit

On 2026-12-25 Codex filmed and measured how the skier moves, on the work in
progress of that morning (based on `1119235`). It found legs that cross, boots that
leave their skis and skis that sink into the snow. Later that day Claude ran the same
cases on `main` at `145e0b7`, which has the finished night build in it.

**The worst faults are gone. Legs through the helmet in tight flips, poles through
the body and crossed ski tips in a wedge are still there.**

The 288 clips and the frame player are 1 GB and are not in Git. [clips.tsv](clips.tsv) lists them.
[repro](repro/README.md) has the cases, the tools and how to run them.

## Fixed

| Fault | In the audit | On `main` |
| --- | --- | --- |
| Knees swap sides when a grab is held into the landing | −43.3 cm at worst, 9 frames | Never, in 35 cases |
| The same in other jumps and falls | 6 more of 26 cases | Never, in 35 cases |
| A boot leaves a ski it is still fastened to | 78.2 cm in a failed double backflip, 44.6 cm after getting up | 0.1 cm at most |
| An attached ski flips round in one frame on getting up | 151° | No jump. The most in that run is 38°, when the skier hits the rock |
| The tips and tails of the Carvers are under the snow on a straight glide | All 156 frames | None. Every row shows, by 9 mm or more |
| The raised ski goes through the sleeve in a Mute 360 | 50 frames | None |
| Both boots in the same place on a line through the moguls | 13 frames | None |

Knee spacing is measured along the line of the hips. Negative means swapped.

| | Audit | `main`, same frame |
| --- | --- | --- |
| Carver glide, frame 60 | ![](pictures/audit-carver.webp) | ![](pictures/main-carver.webp) |
| Late Truck Driver, 207 | ![](pictures/audit-late-landing.webp) | ![](pictures/main-late-landing.webp) |
| Mute 360, 120 | ![](pictures/audit-mute-360.webp) | ![](pictures/main-mute-360.webp) |
| Failed double backflip, 280 | ![](pictures/audit-empty-bindings.webp) | ![](pictures/main-empty-bindings.webp) |
| Getting up, 187 | ![](pictures/audit-getting-up.webp) | ![](pictures/main-getting-up.webp) |
| Moguls, 208 | ![](pictures/audit-moguls.webp) | ![](pictures/main-moguls.webp) |

## Still there on `main`

Counts are frames at 60 a second in which the two parts cross, in the audit and now.

| Fault | Case | Audit | `main` |
| --- | --- | ---: | ---: |
| A leg goes through the head or helmet in a tight flip | `frontflip`, left leg | 45 | 45 |
| | `xl05`, left leg | 73 | 65 |
| | `xl35`, left leg | 89 | 38 |
| Ski tips cross in a wedge | `brake` | 99 | 112 |
| A pole goes through a leg in a hard stop | `stop` | 17 | 17 |
| A pole goes through a leg while turning to switch | `switch`, right leg | 10 | 10 |
| Poles go through the jacket in a tuck | `tuck`, left pole | 76 | 77 |
| A pole tip jumps in one frame during a fall | `xl35` | 44 cm | 125 cm |
| | `xl05` | 168 cm | 123 cm |
| An attached ski turns sharply as a failed backflip becomes a fall | `bail` | 42° | 63° |

## Not checked again

- The other nine looks and the eight extreme bodies. The audit saw the knee, sleeve
  and get-up faults on all of them.
- The body against the rock and the rainbow rail. In the audit both went through the
  body, and the boot and helmet stayed in the rail for over six seconds.
- Skis and sleeves that cut across the view in the helmet and chest cameras.
- The hand that jumps 27 cm in one frame when it reaches for a Tail grab, and the pole
  that slides on the snow in the first push.
- The skier's own recorded runs, which ski another line on the new physics.

These are chosen cases, many of them extreme. They do not say how often a player
would see a fault. The check looks for surfaces that cross, so cloth that
touches in a normal way counts too. Look at the picture before calling it a fault.

## Where to look

In `crates/firn-app/src/character/`: `flight.rs` for legs in the air, `plant.rs`,
`clear.rs`, `fall.rs` and `arms/shaft.rs` for poles, `legs.rs` and `ski.rs` for the
legs and skis in a wedge.
These are leads, not proven causes.
