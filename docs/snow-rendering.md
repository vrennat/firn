# Photographing the same turn twice

The edge of a track should tell you which ski carried the load. Follow it
from the cut under the boot, through the loose snow rolling off the tail,
to the quiet bank that remains when the spray clears.

## Reproduce a shot

From the repository root, choose two empty output directories. This pair
follows the same pilot through the same trees at dawn. Only the five snow
effects change. Lighting, tree shapes, the skier, the camera and the
physical snow under the skis stay the same.

```sh
cargo build --release --locked -p firn-app --bin firn-app
for layers in none all
do
  X=963 Z=2308 RIG=light START=1.18 HEIGHT=0.94 DISTANCE=6.45 LIFT=0.70 FOV=54 \
    target/release/firn-app --capture snow-turns --size 1280x720 \
    --tier high --snow "$layers" --out "glade-$layers"
done
```

Compare `turns-0000.png` in each directory. Add `--frames 180` for three
seconds of motion at 60 samples per second. Use `TIME=Midday` to see the
same surface under a higher sun. Set `STATS=1` to time the moving views.
Each measurement covers the draw and the wait for GPU completion. It
excludes simulation and writing PNGs.

| Capture | What to look for |
| --- | --- |
| `snow-turns` | Watch the tracks as weight transfers between skis. Try `X=1082 Z=2320 RIG=low`. |
| `snow-stop` | Look through the spray toward the sun with `X=899 Z=1983 RIG=light`. |
| `snow-cross` | A second pass crosses the cuts from the first. Follow both banks away from the intersection. |
| `snow-bank` | A fixed camera watches the next 1.2 seconds of a turn with the airborne spray hidden. |
| `snow-grains` | The same experiment from 18 cm above the snow. |
| `snow-refill` | The camera holds still as the weather advances over a track. The last image shows 75 seconds of accelerated weather. |

## Isolate a change

`--snow` accepts `none`, `all` or a comma-separated list such as
`--snow settle,fill`. The same switches live in `snow_layers` in
[`data/render.ron`](../data/render.ron). In a source build, start with
the defaults and adjust exposure, saturation, contrast and the colour of
shade separately from surface detail.

| Layer | Effect |
| --- | --- |
| `settle` | Loose powder slips off the raised lip of a new track. |
| `fill` | Snowfall and drifting snow soften tracks as the weather advances. |
| `transmission` | Daylight filters through the tops of thin ridges on Medium and High. |
| `powder` | On High, a local volume carries fine spray through the air. The renderer rebuilds it from the spray at the requested instant so a replay can seek. |
| `crystals` | Close to the ground on High, individual facets catch glints as the eye moves. |

The [simulation](../crates/firn-sim/src/snow) owns the snow that affects
the next turn. These layers describe how to draw it. Changing the switches
doesn't change the ski forces or erase an earlier pass.

## Visual references

The [wobble FX snow study](https://dxu.github.io/wobble-fx/snow/) and
[water study](https://dxu.github.io/wobble-fx/realistic-water/) by
@wobsobby inspired the separate comparisons of light, surface detail and
surroundings. A [sand demonstration](https://www.reddit.com/r/aigamedev/comments/1ywb90h/)
suggested the crossing test and the contrast between a smooth bed and a
broken rim. Firn uses its own meshes, materials and shaders.
