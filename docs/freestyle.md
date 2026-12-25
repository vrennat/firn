# Firn Freestyle

## First run

Choose **Switchyard**, then **Sidecar**. Under **Ski & Light**, pick
**All-mountain** and **Night**. Drop in and let the skier run straight.
The five boxes are in line. Change to **Third Rail** to try the same
approach on narrow steel. Use **Rewind** for the three wide takeoffs.

| Move | DualSense | Keyboard |
| --- | --- | --- |
| Go or tuck | R2 or Cross | W or Enter |
| Brake | L2, steer harder for a stop | S or Shift with A/D |
| Pivot to switch or back | Tap D-pad down | Tap V |
| Pop | Crouch with right stick down, then flick up | Hold Space, then release |
| Spin | Hold left stick sideways at takeoff | Hold A or D at takeoff |
| Backflip | Pull left stick back | Press S in the air |
| Grab | Right stick in the air | Arrow keys in the air |
| Change camera | R1 | C |
| Browse shuffled outfits in Skier | L2 / R2 | [ / ] |

- **Switch.** Build a little speed on open snow. Tap once and let the
  skis slide around. The steering follows travel. A 180 can also land
  backwards. Watch for SWITCH next to the speed.
- **Rails.** Get lined up before the dyed lip. Let the skis turn across a
  narrow rail on contact. Tap left or right to swap, hold to step off,
  or pop to leave early. On boxes a tap turns the skis across. Watch the
  slide distance through the dismount.
- **Halfmoon.** Start on Superpipe. Hold a turn up the wall, crouch,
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
| Cinderbank · Flashover | Hard turn in boilerplate, then lose an edge at speed. A low carve can recover. A seated full split must bail |
| Cinderbank · Flywheel | Hold the fall line through the three lips. Try an early grab, then release before the landing |
| Splitstone · Split Rail | Scout the fork. Ride the bank, then take the bypass and rejoin |
| Splitstone · The Vice | Check the steep fall line, cliff texture and speed cues in Helmet and Chest |
| Switchyard · Freight | Try a transfer and a late exit under lamps, then repeat by day |
| Mount Firn · Kestrel Comb | Compare the overview with the actual ridge. Cycle through all six times and check the line profile |

Repeat a pole push on the Test Hill at low speed. Switch between Helmet,
Chest and Chase, and try Reduced Motion. In the wardrobe, spin the skier
and check the hood, pack straps, boot cuffs and bindings. Hold each grab
through takeoff and watch for boots separating, knee crossings and ski tips
cutting through the forearms.

## Elevation data

Firn uses terrain from the [USGS 3D Elevation Program](https://www.usgs.gov/3d-elevation-program/about-3dep-products-services).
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
the overview. Switchyard uses authored park lanes and a rising runout.
Rebuild its overview with `cargo xtask world switchyard`.

## Local verification

```sh
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --target wasm32-unknown-unknown -p firn-sim -p firn-app --lib -- -D warnings
bash packaging/macos/build.sh
```

The local bundle is ad-hoc signed for the Mac that builds it. The build
script leaves Applications untouched. The app shares Firn's profile.
For isolated checks, run from a fresh home directory, for example

```sh
app="$PWD/dist/Freestyle/Firn Freestyle.app/Contents/MacOS/Firn"
qa=$(mktemp -d)
HOME="$qa" "$app" --mountain switchyard --drop 2 --smoke 8
HOME="$qa" "$app" --scenario shell --out "$qa/shell" --size 1280x720
HOME="$qa" "$app" --scenario shell --overview --out "$qa/menu" --size 1066x884
```
