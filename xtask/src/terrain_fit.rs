//! Fixed provenance, no personalised requests. The STAC asset, licence
//! text and DEM are cached together so fitting can also run offline.
use firn_world::{
    DEFAULT_SEED, Mountain, Relief,
    real::RealTile,
    stats::{Source, Stats, Targets},
};
use std::{fs, path::PathBuf, process::Command};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const US: &str =
    "https://data.usgs.gov/datacatalog/data/USGS%3A77ae0551-c61e-4979-aedd-d797abdcde0e";
const CH: &str = "https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices";
fn fetch(url: &str, file: &str) -> Result<PathBuf> {
    let path = PathBuf::from("cache/dem").join(file);
    if !path.exists() {
        let tmp = path.with_extension("partial");
        let status = Command::new("curl")
            .args([
                "-q",
                "-fsSL",
                "--proto",
                "=https",
                "--max-time",
                "300",
                "-A",
                "TerrainFit/1",
                "-o",
            ])
            .arg(&tmp)
            .arg(url)
            .status()?;
        if !status.success() {
            return Err(format!("download failed: {url}").into());
        }
        fs::rename(tmp, &path)?;
    }
    Ok(path)
}
fn sources() -> Result<Vec<Source>> {
    fs::create_dir_all("cache/dem")?;
    for (url, file, terms) in [
        (US, "us.html", "All 3DEP products are public domain"),
        (
            CH,
            "ch.html",
            "free use for all purposes and oblige the user to indicate the source",
        ),
    ] {
        if !fs::read_to_string(fetch(url, file)?)?.contains(terms) {
            return Err(format!("verify licence at {url}").into());
        }
    }
    let mut sources = vec![];
    for (tile, date) in [
        (
            "USGS_one_meter_x27y419_CO_SanJuan_NF_2017",
            "2017-09-16/2017-10-24",
        ),
        ("swissalti3d_2019_2639-1157", "2019-01-01"),
        ("swissalti3d_2019_2640-1156", "2019-01-01"),
    ] {
        let swiss = tile.starts_with("swiss");
        let (url, licence) = if swiss {
            let item = format!(
                "https://data.geo.admin.ch/api/stac/v0.9/collections/ch.swisstopo.swissalti3d/items/{tile}"
            );
            let asset = format!(
                "https://data.geo.admin.ch/ch.swisstopo.swissalti3d/{tile}/{tile}_0.5_2056_5728.tif"
            );
            let metadata = fs::read_to_string(fetch(&item, &format!("{tile}.json"))?)?;
            if !metadata.split('"').any(|s| s == asset) || !metadata.contains(date) {
                return Err("Swiss STAC asset or date changed".into());
            }
            (asset, format!("© swisstopo, OGD with attribution, {CH}"))
        } else {
            let project = "https://prd-tnm.s3.amazonaws.com/StagedProducts/Elevation/1m/Projects/CO_SanJuan_NF_2017";
            let file = format!("{tile}_meta.xml");
            let metadata =
                fs::read_to_string(fetch(&format!("{project}/metadata/{file}"), &file)?)?;
            if !metadata.contains("<begdate>20170916</begdate>")
                || !metadata.contains("<enddate>20171024</enddate>")
            {
                return Err("USGS survey dates changed".into());
            }
            (
                format!("{project}/TIFF/{tile}.tif"),
                format!("USGS 3DEP public domain, {US}"),
            )
        };
        let path = fetch(&url, url.rsplit('/').next().unwrap())?;
        let crops: &[_] = if swiss {
            &[[0, 0]]
        } else {
            &[[4506, 4506], [2506, 6506], [6506, 2506]]
        };
        let before = sources.len();
        for &crop_origin in crops {
            let dem = match RealTile::load(&path, crop_origin, Default::default()) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("{tile} {crop_origin:?}: {e}");
                    continue;
                }
            };
            println!("{tile} {crop_origin:?} {:?}", dem.stats);
            sources.push(Source {
                tile: tile.into(),
                date: date.into(),
                url: url.clone(),
                licence: licence.clone(),
                input_spacing: dem.input_spacing,
                crop_origin,
                stats: dem.stats,
            });
        }
        if before == sources.len() {
            return Err(format!("no valid crops in {tile}").into());
        }
    }
    Ok(sources)
}

pub fn run(args: &[String]) -> std::result::Result<(), String> {
    if !args.is_empty() {
        return Err("usage: cargo xtask terrain-fit".into());
    }
    fit().map_err(|e| e.to_string())
}
fn fit() -> Result<()> {
    let mountain = Mountain::parse(&fs::read_to_string("data/mountain.ron")?)?;
    let sources = sources().unwrap_or_else(|e| {
        eprintln!("unfitted: {e}");
        vec![]
    });
    let unfitted = sources.is_empty();
    let mean = if unfitted {
        Stats {
            slope: [0.26, 0.32, 0.23, 0.14, 0.04, 0.01],
            cliff_fraction: 0.01,
            roughness: [0.05, 0.52, 3.6],
            gully_spacing: 128.,
            curvature: 0.036,
        }
    } else {
        sources.iter().fold(Stats::default(), |s, d| {
            s.zip(d.stats, |v, x| v + x / sources.len() as f64)
        })
    };
    // Allow between-crop variation (two population standard deviations)
    // and a design floor for the long apron and groomed shoulder.
    let sd = sources.iter().fold(Stats::default(), |s, d| {
        s.zip(d.stats.zip(mean, |a, b| (a - b).powi(2)), |v, x| {
            v + x / sources.len() as f64
        })
    });
    let floor = Stats {
        slope: [0.15, 0.14, 0.12, 0.12, 0.08, 0.025],
        cliff_fraction: 0.025,
        roughness: [0.035, 0.33, 2.4],
        gully_spacing: 72.,
        curvature: 0.028,
    };
    let tolerance = floor.zip(sd, |a, v| a.max(2. * v.sqrt()));
    let mut t = Targets {
        unfitted,
        sources,
        mean,
        tolerance,
        fit: Relief {
            detail: 1.,
            ridge: 1.,
            rock: 5.,
        },
    };
    let mut best = f64::INFINITY;
    for detail in [1.45, 1.78, 2.1, 2.4] {
        for (ridge, rock) in [(0.86, 4.), (0.86, 8.), (1., 6.), (1.2, 8.)] {
            let params = Relief {
                detail,
                ridge,
                rock,
            };
            let s = mountain.generate_ground(DEFAULT_SEED, params).statistics();
            let score = t.error(s).values().into_iter().map(|x| x * x).sum::<f64>();
            println!("{params:?} loss {score:.4} {s:?}");
            if score < best {
                best = score;
                t.fit = params
            }
        }
    }
    println!("unfitted={unfitted}, selected {:?}, target {mean:?}", t.fit);
    let data = ron::ser::to_string_pretty(&t, Default::default())?;
    fs::create_dir_all("data")?;
    fs::write(
        "data/terrain_targets.ron",
        format!(
            "// Equal-weight 1 km crops. Source dates. Box filtered to 1 m then 2 m.\n{data}\n"
        ),
    )?;
    Ok(())
}
