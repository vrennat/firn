# Firn credits

The [MIT license](LICENSE) covers Firn's original code, artwork, course
designs, sound edits and documentation. Third-party material retains its
own terms.

## Terrain

- Splitstone, Cinderbank, The Kiln and Stormglass use public-domain
  elevation data from the [USGS 3D Elevation Program](https://www.usgs.gov/3d-elevation-program).
  The project documents its [source grids](https://github.com/vrennat/firn/blob/main/docs/freestyle.md#elevation-data)
  and [terrain transforms](https://github.com/vrennat/firn/blob/main/docs/places.md#where-the-real-ground-comes-from).
- The terrain reference data includes measurements from swissALTI3D
  (©swisstopo, Federal Office of Topography swisstopo).
  [Terms of use](https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices)
  require this attribution when sharing the Swiss data or its derivatives.
  The [measurement records](https://github.com/vrennat/firn/blob/main/data/terrain_targets.ron)
  identify the source tiles.

## Sound

The field recordings are [CC0](https://creativecommons.org/publicdomain/zero/1.0/).
The [source list](https://github.com/vrennat/firn/blob/main/assets/audio/SOURCES.md)
credits each contributor and documents the edits and generated sound effects.

## Libraries and fonts

Rust dependencies and their embedded assets, including the fonts supplied
by egui, retain their respective licenses. [Cargo.lock](https://github.com/vrennat/firn/blob/main/Cargo.lock)
lists the exact crate versions. The native packages include the applicable
texts in `THIRD-PARTY-LICENSES.txt`. Keep that file and the accompanying
credits with the program when redistributing it.
