//! Prints layered snow-pit profiles (depth, density, temperature, grain, bond,
//! water) plus contact mechanics summary for weather presets and sites.
//!
//! Usage:
//!   cargo run -p firn-sim --example snowpit -- [preset] [elev_m] [slope_deg] [aspect_deg] [exposure] [canopy]
//! Run with no arguments to print four contrasting showcase pits.

use std::env;
use std::time::Instant;

use firn_sim::math::PI;
use firn_sim::snow::{ContactProfile, SnowColumn, SnowTuning};
use firn_sim::terrain::SiteParams;
use firn_sim::weather::{WeatherPreset, build_column, build_column_with_heat, groom, presets};

fn print_pit(title: &str, preset: &WeatherPreset, site: &SiteParams, show_groomed: bool) {
    let (col, mass, heat) = build_column_with_heat(preset, site);
    let tuning = SnowTuning::default();
    let profile = ContactProfile::from_column(&col, &tuning);
    let sink_cm = profile.depth_at(2500.0) * 100.0;

    println!("==============================================================================");
    println!("{title}");
    println!(
        "Preset: {} | elev={:.0}m slope={:.0}° aspect={:.0}° exp={:+.2} canopy={:.2}",
        preset.name,
        site.elevation,
        site.slope * 180.0 / PI,
        site.aspect * 180.0 / PI,
        site.exposure,
        site.canopy
    );
    println!(
        "Total depth: {:.1} cm | layers: {} | mass err: {:.2e} | heat err: {:.2e}",
        col.depth() * 100.0,
        col.layers.len(),
        mass.relative_error(),
        heat.relative_error()
    );
    println!(
        "Mass (kg/m²): start={:.2} snow={:.2} rain={:.2} wind={:+.2} vap={:+.4} runoff={:.2} end={:.2}",
        mass.start, mass.snowfall, mass.rain, mass.wind, mass.vapour, mass.runoff, mass.end
    );
    println!(
        "Contact: depth_at(2500Pa)={:.2} cm | crust_break={:.0} Pa | mu={:.3} | surface={:?}",
        sink_cm,
        profile.crust_break,
        profile.mu,
        profile.surface.dominant()
    );
    print_layers(&col);

    if show_groomed {
        let g = groom(&col, preset);
        let gp = ContactProfile::from_column(&g, &tuning);
        let gtop = g.surface().unwrap();
        println!(
            "Groomed top: {:.0} kg/m³ {:?} T={:.1}°C w={:.3} bond={:.2} | sink={:.3} cm | surface={:?}",
            gtop.density,
            gtop.grain,
            gtop.temperature,
            gtop.water,
            gtop.bond,
            gp.depth_at(2500.0) * 100.0,
            gp.surface.dominant()
        );
    }
    println!();
}

fn print_layers(col: &SnowColumn) {
    println!("  From top (cm)  Thick(cm)  Dens(kg/m3)  Temp(C)  Water  Bond   Grain(mm)");
    println!("  -------------  ---------  -----------  -------  -----  ----   ---------");
    let mut depth_from_top = 0.0;
    for l in col.layers.iter().rev() {
        let dz_cm = l.thickness() * 100.0;
        let top_cm = depth_from_top;
        let bot_cm = depth_from_top + dz_cm;
        println!(
            "  {:5.1} - {:5.1}   {:7.2}     {:7.1}   {:6.2}  {:5.3}  {:4.2}   {:?} ({:.2})",
            top_cm, bot_cm, dz_cm, l.density, l.temperature, l.water, l.bond, l.grain, l.grain_mm
        );
        depth_from_top = bot_cm;
    }
}

fn run_benchmark() {
    let all = presets();
    let runs = 10usize;
    let deg = |d: f64| d * PI / 180.0;

    println!(
        "Benchmark: 1,536 archetypes (8 elev x 8 aspect x 4 slope x 3 exp x 2 canopy), single-core release"
    );
    println!("Sample size: N = {runs} runs per preset (after 1 warm-up run)\n");

    for preset in &all {
        let build_all = || -> (f64, f64) {
            let t0 = Instant::now();
            let mut depth_sum = 0.0;
            for ie in 0..8 {
                let elevation = 1600.0 + ie as f64 * 180.0;
                for ia in 0..8 {
                    let aspect = ia as f64 * (2.0 * PI / 8.0);
                    for is in 0..4 {
                        let slope = deg(10.0 + is as f64 * 10.0);
                        for ix in 0..3 {
                            let exposure = -1.0 + ix as f64;
                            for ic in 0..2 {
                                let canopy = ic as f64 * 0.7;
                                let site = SiteParams {
                                    elevation,
                                    slope,
                                    aspect,
                                    exposure,
                                    canopy,
                                };
                                let (col, _) = build_column(preset, &site);
                                depth_sum += col.depth();
                            }
                        }
                    }
                }
            }
            (t0.elapsed().as_secs_f64() * 1000.0, depth_sum)
        };

        // Warm-up.
        let _ = build_all();

        let mut samples = Vec::with_capacity(runs);
        let mut checksum = 0.0;
        for _ in 0..runs {
            let (ms, sum) = build_all();
            samples.push(ms);
            checksum += sum;
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = samples.iter().sum::<f64>() / runs as f64;
        let var = samples.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / runs as f64;
        let sd = var.sqrt();
        println!(
            "{:<18} ({:2} h): mean {:6.1} ms | sd {:4.1} ms | min {:6.1} ms | max {:6.1} ms | {:.1} us/col (chk {:.0})",
            preset.name,
            preset.hours.len(),
            mean,
            sd,
            samples[0],
            samples[runs - 1],
            mean * 1000.0 / 1536.0,
            checksum / runs as f64
        );
    }
}

fn main() {
    let all = presets();
    let args: Vec<String> = env::args().skip(1).collect();

    if args.first().is_some_and(|s| s == "--bench") {
        run_benchmark();
        return;
    }

    if !args.is_empty() {
        let key = args[0].to_lowercase();
        let preset = all
            .iter()
            .find(|p| p.name.to_lowercase().contains(&key))
            .unwrap_or(&all[0]);
        let elevation = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2300.0);
        let slope_deg: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(30.0);
        let aspect_deg: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let exposure = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let canopy = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let site = SiteParams {
            elevation,
            slope: slope_deg * PI / 180.0,
            aspect: aspect_deg * PI / 180.0,
            exposure,
            canopy,
        };
        print_pit("Custom Snow Pit", preset, &site, true);
        return;
    }

    let n30 = SiteParams {
        elevation: 2300.0,
        slope: 30.0 * PI / 180.0,
        aspect: 0.0,
        exposure: 0.0,
        canopy: 0.0,
    };
    let s30 = SiteParams { aspect: PI, ..n30 };
    let lee_n30 = SiteParams {
        exposure: -1.0,
        ..n30
    };
    let windward_n30 = SiteParams {
        exposure: 1.0,
        ..n30
    };

    print_pit(
        "1. Bluebird powder — 2300 m sheltered 30° North",
        &all[0],
        &n30,
        true,
    );
    print_pit(
        "2. Bluebird powder — 2300 m sheltered 30° South",
        &all[0],
        &s30,
        false,
    );
    print_pit(
        "3. Spring corn — 2300 m sunny 30° South",
        &all[1],
        &s30,
        true,
    );
    print_pit(
        "4. Spring corn — 2300 m shaded 30° North",
        &all[1],
        &n30,
        true,
    );
    print_pit(
        "5. Storm day — 2300 m sheltered 30° North",
        &all[2],
        &n30,
        true,
    );
    print_pit(
        "6. Storm day — 2300 m loaded lee 30° North",
        &all[2],
        &lee_n30,
        false,
    );
    print_pit(
        "7. Storm day — 2300 m scoured windward 30° North",
        &all[2],
        &windward_n30,
        false,
    );
    print_pit(
        "8. Boilerplate — 2300 m sheltered 30° North",
        &all[3],
        &n30,
        true,
    );
    print_pit(
        "9. Boilerplate — 2300 m sunny 30° South",
        &all[3],
        &s30,
        false,
    );
}
