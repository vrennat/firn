# Firn mountain

The crate holds the mountain of the game: `home()` gives it. [docs/mountains.md](../../docs/mountains.md) explains its files and how to change it.

Run `cargo xtask world` from the workspace root. It writes the built world to `cache/alderhorn.bin` and maps, perspective views, a drop key and timings to `evidence/alderhorn/`.

## Simulation and rendering

1. `World::build(mountain)` makes a world, and `World::from_bytes(mountain, bytes)` reads a saved one. The file stores bare ground and trail masks. Making the other maps and obstacles again on load keeps the download smaller. It starts with a key made from the mountain's files and the source of the builder, so an outdated file gives an error. Build the world again then.
2. Call `apply_conditions` before spawning and after every weather change. The call rebuilds the grid from ground and updates drop heights and facing. Only occupied bins run weather columns. Native builds split the bins across up to six scoped workers. Wasm runs them serially. Both collect the results in bin order. Each occupied depth scale shares a tabulated profile across matching nodes.
3. Use the same `Terrain::surface` for collision and mesh sampling. The NW corner is (0, 0), south is +Z, east is +X, and all positions are metres. `drop_points()` gives surface positions and downhill unit tangents. Tree bases and boulder centres stay anchored to ground across weather changes.
4. The 4 m `land` map uses eight compass directions, with signed wind exposure divided by 127 for the weather model.

## Reading the previews

The overview marks the piste in orange. The contour interval is 20 m with heavier lines every 100 m. Numbers on both maps correspond to `drops.csv` and the `drop-*.png` views. Each drop camera looks along the first suggested segment from 7 m above the snow so the crest and landing are visible. The valley camera is 3 m above the river bench. These are software previews with southeast sunlight, simplified trees and haze. The aerial view shows the bounds of the playable tile.

The coloured lines on the contour map are hand-placed suggestions. Tests sample each line for uphill sections and separately let an unsteered point mass descend from each start. Neither test simulates steering through the trees.

## Sculpting

Edit `data/mountains/alderhorn.ron` and build it again. The ground starts from the stored heights each time.

- Each optional `entry` profile pairs horizontal distance along the first segment of a drop's `line` with elevation in metres. Start behind the drop and end on the natural bed. The last two knots bound the blend into the bed. The floor is clear of obstacles up to `width` metres either side of centre. The bank rises about `bank` metres at that edge and blends into the surrounding terrain over the same width. Use `None` to leave a start alone.
- Stamp tuples give centre X and Z, half extents and relief in metres.
