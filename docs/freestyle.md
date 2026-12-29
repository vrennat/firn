# Firn Freestyle

## First run

Choose **Terrain parks** on the title screen. The three starts are on
Alderhorn, so you can ride from one area into another on the same snow.
Try the Twin tip skis for switch landings. All-mountain works too.

- **Juniper Park** starts with short jumps and wide boxes. Work up to
  the Snow Globe bowl, the hip called The Transfer and the East Wall
  quarterpipe. Leave room to turn back down the wall.
- **Freight Yard** starts with a low box called Loading Dock. Follow
  the steel line for the curved rail and a kink, or stay skier's left
  for five progressively taller jumps. The last hip crosses back.
- **Spillway** starts above a 269 m superpipe. Its steep walls give way
  to the lower, winding walls of The Narrows. Look for the hip and
  arched rail near the junction.

Pick **Skis & light → Night** for floodlights. Pin an approach to repeat
one feature. Clear the pin to restart at the top of your chosen run.

### Classic controls

| Move | DualSense | Keyboard |
| --- | --- | --- |
| Go or tuck | R2 or Cross | W or Enter |
| Brake | L2, steer harder for a stop | S or Shift with A/D |
| Pivot to switch or back | Tap D-pad down | Tap V |
| Pop | Crouch with right stick down, then flick up | Hold Space, then release |
| Spin | Hold left stick sideways at takeoff | Hold A or D at takeoff |
| Backflip | Pull left stick back | Press S at the lip or in the air |
| Correct a few degrees | Flick the left stick, any way | Tap A, D, W or S |
| Slow a spin or flip | Hold the left stick against the turn | Hold the opposite key |
| Grab | Right stick in the air | Arrow keys in the air |
| Change camera | R1 | C |
| Browse shuffled outfits in Skier | L2 / R2 | [ / ] |

- **Air control.** Hold to stay small and fast, let go to open up and
  slow down. Opened out you still turn, so pick the moment. A tap turns
  you a little and starts no trick, with or without a spin under way.
  A or D for a little longer than a tap is a 180. S or W becomes a flip
  when you hold it for a quarter of a second. Just before the lip it
  counts only with a pop, and later in the air it needs a good second
  left to the snow. Hold against the turn to brake, for as long as you
  need. A turn that has nearly stopped can be thrown again. LET GO next
  to the degrees means that a release now brings you round, on the
  longest jumps in a double. On Supernova, try the first jump from the
  top of Big Bang.
- **Switch.** Build a little speed on open snow. Tap once and let the
  skis slide around. The steering follows travel. A 180 can also land
  backwards. Watch for SWITCH next to the speed.
- **Rails.** Get lined up before the dyed lip. Let the skis turn across a
  narrow rail on contact. Tap left or right to turn to the next stance,
  hold to spin all the way round, and let go to run out into a stance.
  Pop to leave early: with the stick held you go off to that side, let
  go you go straight up and back onto the rail.
  Watch the slide distance through the dismount on Loading Dock.
- **Spillway.** Start above the superpipe. Hold a turn up the wall, crouch,
  then flick up near the lip. Keep steering into the first part of the
  air to spin. Start with a release near the apex. For a backflip, pull
  back instead of sideways. Standing up early and holding it pumps for
  height. A wall hit needs at least 0.8 seconds of air to start a trick.
- **Grabs.** Down grabs the side of the ski, left is Mute, right is Tail,
  up is Truck Driver. Let go before touching down. On a wall the thumb
  can roll straight from the upward flick into a grab.
- **Gear.** Random keeps the previous outfit and the new roll. Browse up to
  100 distinct looks, including after closing the game. Undo still steps
  through individual edits. Using the keyboard for a screenshot can change
  the hints until the next controller input.

## Runs worth repeating

| Run | What to check |
| --- | --- |
| Juniper Park | Glide onto Juniper Pad. Repeat on Brush Box with a small pop |
| Freight Yard | Try a late exit from Yard Kink under lamps, then repeat by day |
| Spillway | Link a left and a right wall hit before entering The Narrows |
| Blue Ice | Try a hard turn on boilerplate, then release the edges |
| Top to Town | Compare the overview with the ridge, then follow the lamps to the village |

Repeat a pole push on Bell Run at low speed. Switch between Helmet,
Chest and Chase, and try Reduced Motion. In the wardrobe, spin the skier
and check the hood, pack straps, boot cuffs and bindings. Hold each grab
through takeoff and watch for boots separating, knee crossings and ski tips
cutting through the forearms. On a Freight Yard jump, roll the right stick from down
to left mid-flight. Watch the near leg make room for the hand as it moves
from Safety to Mute. Check the ski tips while easing off a hard brake.

## After a fall

Try a sliding fall in Bluebird powder. Wait for the skier to stop and
use **Get Up**. Watch the baskets as the skier braces, draws the knees
underneath and transfers weight onto the boots. If a ski came off, it
returns automatically during the rise. Loose snow brushes off first.
Packed snow stays in the folds of the jacket and on the lower legs as
you ski away.

Look back at the slide. The body should leave a broad depression with
rounded sides, the pole tips a much finer scratch. Listen for the
clothing shifting as the skier gets up. Compare a pole push and a hard
stop here with the same moves on Boilerplate. The steel edges should be
easier to hear on the hard surface.

## Elevation data

The retired Splitstone and Cinderbank studies use data from the [USGS 3D Elevation Program](https://www.usgs.gov/3d-elevation-program/about-3dep-products-services).
The exported elevation grids are in metres at 8 m spacing. Firn adds its own
starts, lines, snow, trees, buildings and jumps. The trails are fictional
and unsuitable for navigation. No network request is needed to play.

| Place | Area and USGS export | Grid | Easting and northing at game coordinates (x, z) |
| --- | --- | --- | --- |
| Splitstone | [Rendezvous Mountain, Wyoming](https://elevation.nationalmap.gov/arcgis/rest/services/3DEPElevation/ImageServer/exportImage?bbox=509796,4824956,514604,4829764&bboxSR=32612&imageSR=32612&size=601,601&format=tiff&pixelType=F32&interpolation=RSP_BilinearInterpolation&f=image) | 601 × 601, EPSG 32612 | E = 509800 + z, N = 4824960 + x |
| Cinderbank | [Mammoth Mountain, California](https://elevation.nationalmap.gov/arcgis/rest/services/3DEPElevation/ImageServer/exportImage?bbox=319196,4166396,322404,4169604&bboxSR=32611&imageSR=32611&size=401,401&format=tiff&pixelType=F32&interpolation=RSP_BilinearInterpolation&f=image) | 401 × 401, EPSG 32611 | E = 322400 − x, N = 4166400 + z |

The exports use bilinear sampling. Rotate the north-up rasters clockwise
90° for Splitstone and 180° for Cinderbank. Store rows in increasing z,
then x within a row. Encode each elevation y as a little-endian unsigned
16-bit integer rounded from `65535 * (y - low) / (high - low)`. The bounds
are 1913–3184 m for Splitstone and 2629–3371 m for Cinderbank. A new export
may differ if the source survey changes.

Edit the matching `.ron` in [data/mountains](../data/mountains) to adjust
the lines or features independently of the `.heights` file. Then run
`cargo xtask world splitstone` or `cargo xtask world cinderbank` to rebuild
the overview. Sidetrack uses authored park lanes and a rising runout.
Rebuild its overview with `cargo xtask world sidetrack`.

## Local verification

```sh
cargo test --locked --workspace --tests --no-fail-fast
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --target wasm32-unknown-unknown -p firn-sim -p firn-app --lib -- -D warnings
bash packaging/macos/build.sh
```

The local bundle is ad-hoc signed for the Mac that builds it. The build
script leaves Applications untouched. Settings, outfit history and runs are in
`~/Library/Application Support/Firn`.
To check the bundle with an empty profile, run

```sh
app="$PWD/dist/Firn.app/Contents/MacOS/Firn"
qa=$(mktemp -d)
HOME="$qa" "$app" --mountain alderhorn --drop 8 --smoke 8
HOME="$qa" "$app" --scenario shell --out "$qa/shell" --size 1280x720
HOME="$qa" "$app" --scenario shell --overview --out "$qa/menu" --size 1066x884
```
