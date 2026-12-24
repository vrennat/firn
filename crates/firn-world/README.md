# Firn mountain

The crate holds every mountain and park: `mountains()` lists them and `mountain("firn")` finds one. [docs/mountains.md](../../docs/mountains.md) explains their files and how to add one.

Run `cargo xtask world [ID]` from the workspace root. It writes the built world to `cache/<id>.bin` and maps, perspective views, a drop key and timings to `evidence/<id>/`.

## Simulation and rendering

1. `World::build(mountain)` makes a world, and `World::from_bytes(mountain, bytes)` reads a saved one. The file stores bare ground, trail masks and skyline. Making the other maps and obstacles again on load keeps the download smaller. It starts with a key made from the place's files and the source of the builder, so an outdated file gives an error. Build the world again then.
2. Call `apply_conditions` before spawning and after every weather change. The call rebuilds the grid from ground and updates drop heights and facing. Only occupied bins run weather columns. Native builds split the bins across up to six scoped workers. Wasm runs them serially. Both collect the results in bin order. Each occupied depth scale shares a tabulated profile across matching nodes.
3. Use the same `Terrain::surface` for collision and mesh sampling. The NW corner is (0, 0), south is +Z, east is +X, and all positions are metres. `drop_points()` gives surface positions and downhill unit tangents. Tree bases and boulder centres stay anchored to ground across weather changes.
4. `horizon` and `sun_visibility` take clockwise azimuth from north in radians. Solar elevation is radians above horizontal. The skyline samples 16 directions on an 8 m grid and interpolates between them. The 4 m `land` map uses eight compass directions, with signed wind exposure divided by 127 for the weather model.

## Reading the previews

The overview marks the piste in orange and the cat track in yellow. The contour interval is 20 m with heavier lines every 100 m. Numbers on both maps correspond to `drops.csv` and the `drop-*.png` views. Each drop camera looks along the first suggested segment from 7 m above the snow so the crest and landing are visible. The valley camera is 3 m above the river bench. These are software previews with southeast sunlight, simplified trees and haze. The aerial view shows the bounds of the playable tile.

The coloured lines on the contour map are hand-placed suggestions. Tests sample each line for uphill sections and separately let an unsteered point mass descend from each start. Neither test simulates steering through the trees.

## Sculpting

Edit the place's file in `data/mountains` and build it again. The ground starts from the skeleton each time. These are the parts of a `Ridge`:

- `crest` maps X to Z and `crown` maps X to ridge elevation. `face` maps distance down the face to elevation. `shoulder` maps Z to the elevation of the eastern bench.
- The `lines` paths and `piste_path` are (X, Z) knots ordered by increasing Z in metres. Positive relief makes an arête and negative relief makes a basin.
- The first segment of a drop's `line` orients its entry and camera. With `on_piste` the line follows the piste spline.
- Each optional `entry` profile pairs horizontal distance along that bearing with elevation in metres. Start behind the drop and end on the natural bed. The last two knots bound the blend into the bed. The floor is clear of obstacles up to `width` metres either side of centre. The bank rises about `bank` metres at that edge and blends into the surrounding terrain over the same width. Use `None` to leave a start alone.
- Stamp tuples give centre X and Z, half extents and relief in metres. For smoothing and flattening, the last field gives blend strength. For the cat track it gives downhill grade towards the east. The piste tuple gives nominal X, starting Z, half width, cut and fill extent from the centreline, and bank coefficient.

## Elevation reference

`cargo xtask terrain-fit` uses five equally weighted 1 km² windows. It records source dates, crop offsets in source pixels, licences, measurements, tolerances and selected parameters in `data/terrain_targets.ron`. The Swiss 0.5 m samples are averaged into 1 m pixels first. Both datasets then use the same 2 m grid and statistics. Download or verification failure produces built-in targets marked `unfitted`.

With the `fit` feature, `real::RealTile::load(path, crop_origin, profile)` returns a playable `Terrain` with uniform snow. For example, use `cache/dem/USGS_one_meter_x27y419_CO_SanJuan_NF_2017.tif` and `[4506, 4506]`. The cached GeoTIFFs stay out of Git.

[USGS 3DEP, public domain](https://data.usgs.gov/datacatalog/data/USGS%3A77ae0551-c61e-4979-aedd-d797abdcde0e) and [© swisstopo, swissALTI3D](https://www.swisstopo.admin.ch/en/height-model-swissalti3d) under the [swisstopo terms of use](https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices).
