# Firn mountain

Run `cargo xtask world` from the workspace root. Seed 27 is the designed and tested face. Other seeds keep the same stamps and vary the rock, erosion, forest and detail. The command writes the binary to `cache/world.bin` and maps, terrain-only sightlines, a drop key and timings to `evidence/8/`.

## Simulation and rendering

1. Pass local or fetched bytes to `World::from_bytes`. The versioned cache stores bare ground, trail masks, drops, skyline and seed. Regenerating the other maps and obstacles on load keeps the download smaller. A cache error is recoverable. Regenerate with the world command.
2. Call `apply_conditions` before spawning and after every weather change. The call rebuilds the grid from ground and updates drop heights and facing. Archetypes run in first-use order on both native and wasm. Each occupied depth scale shares a tabulated profile across matching nodes.
3. Use the same `Terrain::surface` for collision and mesh sampling. The NW corner is (0, 0), south is +Z, east is +X, and all positions are metres. `drop_points()` gives surface positions and downhill unit tangents. Tree bases and boulder centres stay anchored to ground across weather changes.
4. `horizon` and `sun_visibility` take clockwise azimuth from north in radians. Solar elevation is radians above horizontal. The skyline samples 16 directions on an 8 m grid and interpolates between them. The 4 m `land` map uses eight compass directions, with signed wind exposure divided by 127 for the weather model.

For offline sculpting, parse the RON with `Mountain::parse`, edit the ordered `stamps`, then use `generate_ground` and `World::from_ground`. Rebuild from the skeleton each time. The first four stamp fields give centre and half extents in metres. For the piste they give the starting centre, half width and turn wavelength. The final field gives relief, blend strength, cat track grade or piste turn amplitude.

## Elevation reference

`cargo xtask terrain-fit` uses five equally weighted 1 km² windows. It records source dates, crop offsets in source pixels, licences, measurements, tolerances and selected parameters in `data/terrain_targets.ron`. The Swiss 0.5 m samples are averaged into 1 m pixels first. Both datasets then use the same 2 m grid and statistics. Download or verification failure produces built-in targets marked `unfitted`.

With the `fit` feature, `real::RealTile::load(path, crop_origin, profile)` returns a playable `Terrain` with uniform snow. For example, use `cache/dem/USGS_one_meter_x27y419_CO_SanJuan_NF_2017.tif` and `[4506, 4506]`. The cached GeoTIFFs stay out of Git.

[USGS 3DEP, public domain](https://data.usgs.gov/datacatalog/data/USGS%3A77ae0551-c61e-4979-aedd-d797abdcde0e) and [© swisstopo, swissALTI3D](https://www.swisstopo.admin.ch/en/height-model-swissalti3d) under the [swisstopo terms of use](https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices).
