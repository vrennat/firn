# Build log

Next action: stage 1 and 2 (contact law and flexing ski) on `build/v1`, while
the world, renderer, weather, audio and character tracks run on their own
branches.

Work happens in worktrees under a separate checkout, not in the primary
checkout, because the player's workspace rules ask for that. Tracks merge into
`build/v1`.

## Status

| Stage | State | Who |
| --- | --- | --- |
| 0 Workspace and contracts | Done | Claude |
| 1 Contact laboratory | In progress | Claude |
| 2 Flexing ski and sled | Not started | Claude |
| 3 App shell | In progress | Astra |
| 4 Skier on firm snow | Not started | Claude |
| 5 Powder and mixed snow | Not started | Claude |
| 6 Terrain and snow rendering | In progress | Astra |
| 7 Character | In progress | Neon |
| 8 World | In progress | Astra |
| 9 Snowpack and weather | In progress | Neon |
| 10 Crashes | Not started | |
| 11 Game shell and feel | Audio in progress | Neon |
| 12 Browser and hardening | Not started | |

## Deviations from the spec

| What | Why |
| --- | --- |
| The hardening exponent `n` is fixed at 1 | The layer law then inverts in closed form, so building 1,500 contact profiles stays cheap. `n` had no measured value behind it. |
| Each layer's compression is weighted by its share of the pressure under the ski (`pressure_reach`, 0.25 m) | With the plain series law, splitting one layer in two would halve its stiffness |
| Loose snow has its shear strength multiplied by `wedge` (3) | Deep snow fails along a wedge larger than the ski, so `S_f * e` alone gives too little sideways support. Agent's estimate. |
| `wgpu` is 30.0.2, not the newest 31.0.1 | `egui-wgpu` 0.38.1 is built against wgpu 30 |
| `winit` is 0.30.13 | 0.31 is still a beta |

## Dependencies added beyond section 5.3

None.

## `unsafe` blocks

None.

## Unverified

Nothing yet.
