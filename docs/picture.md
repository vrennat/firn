# The picture: cameras, lens, light and speed

What makes ski footage look real and fast, what other games and engines do about
it, and what Firn does. Written 2026-12-24 for the player's request: "visual acuity
and visual performance ... realistic camera things".

The numbers to tune are in `data/camera.ron` (views) and `data/render.ron`
(picture). Both reload while the game runs. `C` or `RB` changes the view. The
picture from before this work ("classic" below) could be shown with `V` until it
was taken out later that day.

## What was wrong

Looked at in nine moments of one of the player's own Bluebird runs, and measured:

| Seen | Cause |
| --- | --- |
| No sky and no horizon, only slope and valley | The chase camera tipped down by the whole steepness of the slope |
| 60% of the picture an even, pinkish white (227, 220, 220) | The light at dawn is warm red and blue sky, nothing took the colour out, and direct sun was at full strength from about 53° between slope and sun on, so bumps on a sunny slope had no light and dark side |
| The valley a grey-blue veil | Haze of the same strength near and far |
| Mountains bright blue through a snow storm | The haze did not know about the weather |
| Now and then a white ball on the skis | One pixel that was not a number, spread by the glow |
| Softer at times for no visible reason | Any late frame made the picture smaller, also when another program was the cause |

## What real footage shows

From free clips on Wikimedia Commons (Rogla and Cerkno on helmet cameras, Titlis
in low sun, two drones):

- The horizon is always there, in the upper third, even on steep slopes.
- A wide lens bends the ground into a dome. Skis or tips sit at the lower edge.
- Bright snow makes the shutter very short (1/2000 s or less). Footage is crisp,
  not smeared.
- Sunlit snow is just below white, shade is clearly blue, trees are almost
  black, and every ridge is a shade paler than the one before.
- In full shade the automatic exposure of cheap cameras goes bright cyan and
  loses every bump. That one is not worth copying.
- Under cloud the snow turns middle grey without any relief. That is the hard
  case for a player and needs help that no camera gives.

## Techniques, best first

Gain is for reading the snow and for the feeling of being there, 1 to 5. Time is
an estimate for 3024 × 1964 on an M2 Max. Measured was only the sum: see Speed.

| | Technique | Gain | Work | Time | Firn now |
| --- | --- | --- | --- | --- | --- |
| 1 | Views held like real cameras, horizon in the picture | 5 | Medium | 0 | **Done.** Seven views as data: mount, lens, movement, exposure. `level` is how much of the slope's steepness the view leaves out |
| 2 | White balance | 5 | Small | 0 | **Done.** The gains come from the colour of the sun and the sky, so snow facing the sun is white and shade stays blue. Alpenglow keeps its pink |
| 3 | Local contrast: raise small differences, leave large ones | 5 | Medium | 0.2 ms | **Done.** The glow's chain of smaller pictures also carries brightness. No halo, because a step as large as a tree against snow is left alone |
| 4 | Sun and sky light that keep a slope: sunny side brighter, sky side from above and behind | 5 | Small | 0 | **Done** (`sunOn`, `skyOn` in `light.wgsl`). This is what shows bumps in shade and in a storm |
| 5 | Wide lens with bent edges | 4 | Medium | 0 | **Done** in the vertex stage, see below |
| 6 | Layered haze that follows the weather | 4 | Small | 0 | **Done** |
| 7 | Steady frames | 4 | Medium | 0 | **Done.** Even clock, whole or half the screen's rate but no mix, picture size by the graphics chip's own time |
| 8 | Light meter | 3 | Small | 0.02 ms | **Done.** Goes by the snow, not by the dark valley behind it. At most 0.9 stops, within about a second, afresh after a cut. Weak on purpose: shade must stay darker than sun |
| 9 | Short shutter | 3 | None | 0 | **Done.** 0.3 of a frame instead of 0.5, and nothing on the skier |
| 10 | Limited sharpening | 3 | Small | 0.2 ms | **Done.** Never past the brightest or darkest neighbour, less at hard edges |
| 11 | Highlights that roll off | 3 | None | 0 | Had it (the film curve in a colour table) |
| 12 | Camera that gives way: arm sway, drone that comes round late | 3 | Small | 0 | **Done.** Springs without overshoot |
| 13 | Snow on the glass | 2 | Small | 0 when clean | **Done.** After deep snow at speed or a fall, few flakes in the middle, blown off within seconds |
| 14 | Better enlarging of a smaller picture | 2 | Small | 0.3 ms when smaller | **Done.** Five-tap Catmull-Rom, limited to the four nearest pixels |
| 15 | Sun mirrored in hard snow | 3 | Small | 0 | **Done** (`glare`). It was an even white strip with hard sides. Now glazed patches flash and it fades out over many degrees |
| 16 | Sun flare, streaks, glow | 2 | None | 0 | Had it. The ring it drew over the snow is now faint |
| 17 | Vignette | 1 | None | 0 | Had it, kept weak |
| 18 | Grain | 1 | None | 0 | Built, off. Half a step of noise stays, it hides bands in a clear sky |
| 19 | Shadow maps with more texels, or a third cascade | 2 | Medium | 1 ms+ | Not now. Shadows at the skis are clean at 1536² |
| 20 | Better ambient occlusion | 2 | Large | 1 ms+ | Not now. Half-size occlusion and contact shadows are there. Contact shadows now fall only where the sun does; they used to draw straight edges on shaded slopes |
| 21 | Temporal anti-aliasing and upscaling | 2 | Large | 1 ms+ | No. It smears spray, poles and thin tips, and 4× MSAA is cheap on this chip |

## What not to do

- **Strong shake, roll that follows the head, or a horizon that rocks.** Even
  real footage is steadied. Head and chest views here look where the skier
  travels and only share a third of his turning.
- **Colour fringes, heavy grain, blocks of compressed video.** They cost
  sharpness in the very place where the player reads the snow. Unrecord's
  footage look works for a slow walk indoors, not at 80 km/h.
- **Copy a camera's automatic exposure in full.** In full shade it washes the
  bumps out.
- **Long motion blur.** At 25 m/s it wipes the texture of the snow that tells
  speed and shape.
- **Bend the finished picture.** Unreal does this for its Panini projection and
  says itself that the middle turns soft and that sharpening then fights it.

## The lens

A picture on a flat screen stretches everything near its edge. At 90° from top
to bottom a pole basket in a corner is twice as long as it is wide, and the
ground rushes outwards. A wide camera lens bends lines instead and keeps shapes.

Firn moves every corner of every triangle to its place on the bent picture while
drawing (`onScreen` in `light.wgsl`, `lens.wgsl`, `camera/lens.rs`). `bend` runs
from 0 (straight lines) to 1 (stereographic, keeps small shapes). The top and
bottom edges stay where the field of view puts them.

- The picture is drawn once at full sharpness, nothing is resampled.
- Edges of large triangles stay straight. Snow, trees and skier are finely
  divided, so this does not show.
- Rays per pixel (sky, occlusion, blur) go through the inverse, `lookAlong`.
- **Every new shader must use `onScreen(p)`** in place of `frame.vp * p`. The test
  `every_shader_draws_through_the_lens` finds those that do not.
- The view for the shadow maps has no lens.
- Very wide windows bend less, or their corners would look behind the camera.

## The seven views

| View | Held | Lens, top to bottom | For |
| --- | --- | --- | --- |
| Action cam (default) | On a pole behind and above, sways a little | 84° to 90°, bent | Skiing |
| Chase | Further back, plain lens | 57° to 73° | Skiing, calmer |
| Close | At the shoulder | 60° to 74° | Trees, tricks |
| Helmet | Head | 95°, bent | Speed |
| Chest | Chest, sees hands and skis | 98°, bent | Speed, deep snow |
| Ski height | Low beside the tails | 80°, bent | Looks |
| Drone | High behind, comes round late | 64° | Line, replays |

The player's field of view is added to all of them. Camera shake, motion blur,
lens curve and snow on the lens each have a slider down to zero, and Reduced
Motion takes out shake, sway, roll, blur and snow at once (Xbox accessibility
guideline 117 asks for exactly these). Worn cameras step back when the skier
falls, so that the picture never tumbles.

In a replay `C` or up on the D-pad goes from the director's shots through all
seven and back.

## Steady frames

The player's screen refreshes 120 times a second. His own run logs say how long each
frame stood there (`changes` counts steps of more than 3 ms from one frame to the
next, which is seen as stutter):

| Run | Frames | Mean | p50 | p95 | p99 | Changes |
| --- | --- | --- | --- | --- | --- | --- |
| sample-00206 | 12,670 | 119.5 fps | 8 ms | 9 ms | 9 ms | 1% |
| sample-fcdb9 | 3,667 | 119.8 fps | 8 ms | 9 ms | 10 ms | 1% |
| sample-a764a (storm) | 7,826 | 59.8 fps | 17 ms | 17 ms | 18 ms | 1% |
| sample-2045f | 9,237 | 79.4 fps | 10 ms | 17 ms | 25 ms | 9% |
| sample-10487 | 1,200 | 65.8 fps | 16 ms | 21 ms | 44 ms | 13% |

A steady 120 or a steady 60 both feel right. The last two, with other programs
busy, jump between them. So (`pace.rs`):

- When more than about one frame in eight misses its refresh, the game draws
  every second one. It tries the full rate again once the work has fitted for
  4 s, and waits longer after each failed try.
- The time a frame counts for the skier is the mean of the last eight, with
  the difference paid back slowly. A real hitch is passed on whole.
- The picture only gets smaller when the graphics chip itself needs too long:
  more than 14.5 ms for 60 frames a second, or 8.1 ms for 120. To hold 120 it
  shrinks to 0.8 at most. If that is not enough, the game shows an even 60 at
  full size. It grows back within seconds.

## Speed

Measured on this Mac at 3024 × 1964 with `--capture run` and `TIMES`, on
seconds 12 to 30 of one Bluebird run. Up to ten other programs were building at
the same time, so the 95th percentiles say more about them than about the game.
Graphics time in ms:

| | Frames | p25 | p50 | p95 | Medians of the rounds |
| --- | --- | --- | --- | --- | --- |
| Classic chase | 2,448 | 8.3 | 8.6 | 10.0 | 8.5, 8.5, 8.8 |
| New chase | 2,448 | 8.2 | 8.6 | 10.8 | 8.5, 8.5, 8.6 |
| Before this work, chase | 4,080 | 7.2 | 8.3 | 24.2 | 9.2, 8.5, 8.7, 7.8, 7.8 |
| Now, Action cam | 4,080 | 8.4 | 9.3 | 24.6 | 11.6, 10.4, 9.0, 9.0, 8.9 |

All of it was measured before the new skier, spray, scenery and tracks came in.
The game with everything together has not been timed.

The new picture costs the same as the old one in the same view. The Action cam
costs about 1 ms more than the old chase view. Probably that is the far
mountains, which now fill a third of the picture: their shader calls `noise`
about 15 times per pixel. That is the next thing to make cheaper.

Where the time goes, found by leaving parts out (p25, 1,887 to 2,516 frames each):

| Part | ms |
| --- | --- |
| Whole last pass (blur, sharpening, local contrast, glow, film) | 1.7 |
| Shading near snow | 1.7 |
| of it sparkles, now left out in the shade | 0.7 |
| of it sun shadows | 0.5 |

On the processor a 16 ms step of the skier takes 4 to 8 ms and the snow grid 1.3
to 1.9 ms (medians, with the machine that busy). Nothing here made those faster.

## Sources

Read for this page: Unreal Engine on
[Panini projection](https://dev.epicgames.com/documentation/unreal-engine/panini-projection-in-unreal-engine)
and [automatic exposure](https://dev.epicgames.com/documentation/en-us/unreal-engine/auto-exposure-in-unreal-engine);
Jimenez, [Next Generation Post Processing in Call of Duty: Advanced Warfare](https://www.iryoku.com/next-generation-post-processing-in-call-of-duty-advanced-warfare/)
(fireflies in the glow); Wronski, [exposure fusion](https://bartwronski.com/2022/02/28/exposure-fusion-local-tonemapping-for-real-time-rendering/);
Paris et al., [local Laplacian filters](https://people.csail.mit.edu/hasinoff/pubs/ParisEtAl11-lapfilters.pdf);
AMD, [FSR 1 and RCAS](https://gpuopen.com/manuals/fidelityfx_sdk/techniques/super-resolution-spatial/);
[Xbox accessibility guideline 117](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/117);
Canon, [photographing snow](https://www.usa.canon.com/learning/training-articles/training-articles-list/photographing-snow);
CineD on [shutter speed and ND filters for action cameras](https://www.cined.com/cinematic-motion-gopro-nd-filters-polarpro-cinema-series-filter-review/).

From memory, not looked up again: bending in the vertex stage as VR headsets on
phones did it, and Croteam's talk on uneven frame times. No public talk on how
Steep or Riders Republic draw snow was found.
