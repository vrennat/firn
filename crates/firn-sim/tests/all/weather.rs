//! Stage 9 exit tests and contract tests for the 1D weather & snowpack model
//! (SPEC sections 6.1–6.3, 14, and 16 stage 9).

use std::time::Instant;

use firn_sim::math::PI;
use firn_sim::snow::{
    ContactProfile, Grain, Layer, MAX_LAYERS, SnowColumn, SnowTuning, SurfaceKind,
};
use firn_sim::terrain::SiteParams;
use firn_sim::weather::{
    BasePack, CustomWeather, HourWeather, WeatherPreset, build_column, build_column_with_heat,
    custom, groom, presets,
};

fn deg(d: f64) -> f64 {
    d * PI / 180.0
}

fn site_n30() -> SiteParams {
    SiteParams {
        elevation: 2300.0,
        slope: deg(30.0),
        aspect: 0.0,
        exposure: 0.0,
        canopy: 0.0,
    }
}

fn uniform_base(depth: f64, density: f64, temp: f64, grain: Grain, bond: f64) -> Vec<BasePack> {
    vec![BasePack {
        from_elevation: 0.0,
        layers: vec![Layer {
            mass: depth * density,
            density,
            temperature: temp,
            water: 0.0,
            grain,
            grain_mm: 0.5,
            bond,
            age: 48.0,
        }],
    }]
}

fn new_snow_depth_and_mean_density(col: &SnowColumn, base_depth_threshold: f64) -> (f64, f64) {
    // Sum layers above the firm base (density < 250 kg/m³ or age < 100 h).
    let mut depth = 0.0;
    let mut mass = 0.0;
    for l in col.layers.iter().rev() {
        if l.age < 100.0 && l.density < 260.0 {
            depth += l.thickness();
            mass += l.mass;
        } else if depth > base_depth_threshold {
            break;
        }
    }
    let mean_rho = if depth > 1e-6 { mass / depth } else { 0.0 };
    (depth, mean_rho)
}

// ---------------------------------------------------------------------------
// Stage 9 SPEC exit tests (all except "Felt" and "Seen", thresholds unchanged)
// ---------------------------------------------------------------------------

/// Stage 9 — Mass: Layer mass equals snowfall minus melt and wind transfer to 1 part in 10^9.
#[test]
fn stage9_mass_conservation() {
    let sites = [
        site_n30(),
        SiteParams {
            aspect: PI,
            ..site_n30()
        },
        SiteParams {
            exposure: -1.0,
            ..site_n30()
        },
        SiteParams {
            exposure: 1.0,
            ..site_n30()
        },
        SiteParams {
            elevation: 1600.0,
            aspect: PI,
            canopy: 0.6,
            ..site_n30()
        },
        SiteParams {
            elevation: 2800.0,
            slope: deg(40.0),
            aspect: deg(90.0),
            exposure: -0.7,
            canopy: 0.0,
        },
    ];

    for preset in presets() {
        for site in sites {
            let (col, mass) = build_column(&preset, &site);
            assert!(
                col.layers.len() <= MAX_LAYERS,
                "{}: exceeded MAX_LAYERS ({})",
                preset.name,
                col.layers.len()
            );
            let err = mass.relative_error();
            assert!(
                err < 1.0e-9,
                "{} at elev={} exp={}: mass ledger error {err:e} >= 1e-9 ({mass:?})",
                preset.name,
                site.elevation,
                site.exposure
            );
        }
    }

    // Also verify heavy melt + runoff scenario closes to 1e-9.
    let melt_preset = WeatherPreset {
        name: "Heavy melt".into(),
        summary: String::new(),
        seed: 77,
        base: uniform_base(0.60, 350.0, -1.0, Grain::Rounded, 0.7),
        hours: vec![
            HourWeather {
                air: 8.0,
                precip: 3.0,
                wind: 6.0,
                wind_from: 0.0,
                cloud: 0.2,
                humidity: 0.85,
            };
            24
        ],
        reference_elevation: 2000.0,
        latitude: 46.0,
        day_of_year: 140,
        run_hour: 16.0,
        falling_snow: 0.0,
        murk: 0.0,
    };
    let (_col, mass, heat) = build_column_with_heat(&melt_preset, &site_n30());
    assert!(
        mass.runoff > 10.0,
        "expected substantial runoff, got {}",
        mass.runoff
    );
    assert!(
        mass.relative_error() < 1.0e-9,
        "melt mass error {:e}",
        mass.relative_error()
    );
    assert!(
        heat.relative_error() < 0.01,
        "melt heat error {:e}",
        heat.relative_error()
    );
}

/// Stage 9 — Heat: Heat accounting closes within 1%.
#[test]
fn stage9_heat_accounting() {
    let sites = [
        site_n30(),
        SiteParams {
            aspect: PI,
            ..site_n30()
        },
        SiteParams {
            exposure: -1.0,
            ..site_n30()
        },
        SiteParams {
            exposure: 1.0,
            ..site_n30()
        },
        SiteParams {
            elevation: 1700.0,
            aspect: PI,
            ..site_n30()
        },
    ];

    for preset in presets() {
        for site in sites {
            let (_col, mass, heat) = build_column_with_heat(&preset, &site);
            assert!(mass.relative_error() < 1.0e-9);
            let err = heat.relative_error();
            assert!(
                err < 0.01,
                "{} at elev={} aspect={}: heat error {err:e} >= 1% ({heat:?})",
                preset.name,
                site.elevation,
                site.aspect
            );
        }
    }
}

/// Stage 9 — Settlement: New snow densifies steadily over two days.
#[test]
fn stage9_settlement_over_two_days() {
    let site = site_n30();
    let make_preset = |calm_hours: usize| WeatherPreset {
        name: "Settlement test".into(),
        summary: String::new(),
        seed: 1,
        base: uniform_base(1.0, 380.0, -5.0, Grain::Rounded, 0.8),
        hours: {
            let mut h = Vec::with_capacity(6 + calm_hours);
            // 6 hours of cold light snow.
            for _ in 0..6 {
                h.push(HourWeather {
                    air: -9.0,
                    precip: 4.0,
                    wind: 1.5,
                    wind_from: 0.0,
                    cloud: 1.0,
                    humidity: 0.85,
                });
            }
            // Subsequent overcast calm hours at -5 °C (no melt, steady settling).
            for _ in 0..calm_hours {
                h.push(HourWeather {
                    air: -5.0,
                    precip: 0.0,
                    wind: 1.5,
                    wind_from: 0.0,
                    cloud: 0.9,
                    humidity: 0.70,
                });
            }
            h
        },
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 30,
        run_hour: 10.0,
        falling_snow: 0.0,
        murk: 0.0,
    };

    let mut mean_densities = Vec::new();
    for hours in [0usize, 12, 24, 36, 48] {
        let (col, mass) = build_column(&make_preset(hours), &site);
        assert!(mass.relative_error() < 1.0e-9);
        let (d, rho) = new_snow_depth_and_mean_density(&col, 0.05);
        assert!(d > 0.10, "expected new snow layer at {hours}h");
        mean_densities.push(rho);
    }

    for i in 1..mean_densities.len() {
        assert!(
            mean_densities[i] > mean_densities[i - 1],
            "density should rise steadily over 48h: {mean_densities:?}"
        );
    }
    let gain = mean_densities.last().unwrap() - mean_densities[0];
    assert!(
        gain > 20.0,
        "expected meaningful settlement over 48h, got {gain:.1} kg/m³ ({mean_densities:?})"
    );
}

/// Stage 9 — Aspect: After a warm sunny day and a clear night, the sunny aspect
/// has a crust and the shaded one is still cold and dry.
#[test]
fn stage9_aspect_sun_crust_vs_cold_shade() {
    let mut hours = Vec::new();
    // 10-hour warm sunny day (08:00 to 18:00), then 13-hour clear cold night (18:00 to 07:00).
    for i in 0..23 {
        let hod = (8 + i) % 24;
        let is_day = (8..18).contains(&hod);
        hours.push(HourWeather {
            air: if is_day { 0.5 } else { -8.0 },
            precip: 0.0,
            wind: 2.0,
            wind_from: 0.0,
            cloud: 0.02,
            humidity: 0.45,
        });
    }

    let preset = WeatherPreset {
        name: "Aspect sun crust".into(),
        summary: String::new(),
        seed: 2,
        base: vec![BasePack {
            from_elevation: 0.0,
            layers: vec![
                Layer {
                    mass: 1.0 * 380.0,
                    density: 380.0,
                    temperature: -5.0,
                    water: 0.0,
                    grain: Grain::Rounded,
                    grain_mm: 0.5,
                    bond: 0.8,
                    age: 120.0,
                },
                Layer {
                    mass: 0.30 * 140.0,
                    density: 140.0,
                    temperature: -7.0,
                    water: 0.0,
                    grain: Grain::Decomposing,
                    grain_mm: 0.5,
                    bond: 0.15,
                    age: 24.0,
                },
            ],
        }],
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 85,
        run_hour: 7.0,
        falling_snow: 0.0,
        murk: 0.0,
    };

    let south = SiteParams {
        aspect: PI,
        ..site_n30()
    };
    let north = site_n30();

    let (col_s, mass_s) = build_column(&preset, &south);
    let (col_n, mass_n) = build_column(&preset, &north);
    assert!(mass_s.relative_error() < 1.0e-9);
    assert!(mass_n.relative_error() < 1.0e-9);

    let top_s = col_s.surface().unwrap();
    let top_n = col_n.surface().unwrap();

    assert!(
        matches!(top_s.grain, Grain::Crust | Grain::Ice),
        "sunny south aspect should refreeze into a crust, got {top_s:?}"
    );
    assert!(
        !matches!(top_n.grain, Grain::Crust | Grain::Ice | Grain::MeltForm),
        "shaded north aspect should stay cold dry snow, got {top_n:?}"
    );
    assert!(
        top_n.temperature < -3.0 && top_n.water == 0.0,
        "shaded north aspect should be cold and dry: {top_n:?}"
    );
}

/// Stage 9 — Wind: Lee slopes are deeper than windward ones and topped with
/// wind-packed snow.
#[test]
fn stage9_wind_lee_deeper_and_wind_packed() {
    let storm = presets()
        .into_iter()
        .find(|p| p.name == "Storm day")
        .unwrap();

    let lee = SiteParams {
        exposure: -1.0,
        ..site_n30()
    };
    let windward = SiteParams {
        exposure: 1.0,
        ..site_n30()
    };

    let (col_lee, mass_lee) = build_column(&storm, &lee);
    let (col_wind, mass_wind) = build_column(&storm, &windward);

    assert!(mass_lee.relative_error() < 1.0e-9);
    assert!(mass_wind.relative_error() < 1.0e-9);
    assert!(
        mass_lee.wind > 10.0,
        "lee slope should gain wind-drifted mass: {}",
        mass_lee.wind
    );
    assert!(
        mass_wind.wind < -1.0,
        "windward slope should lose scoured mass: {}",
        mass_wind.wind
    );
    assert!(
        col_lee.depth() > col_wind.depth() + 0.15,
        "lee depth ({:.3}m) should clearly exceed windward depth ({:.3}m)",
        col_lee.depth(),
        col_wind.depth()
    );
    assert_eq!(
        col_lee.surface().unwrap().grain,
        Grain::WindPacked,
        "lee slope should be topped with WindPacked snow"
    );
}

/// Stage 9 — Hoar: A clear calm night grows surface hoar on sheltered open
/// slopes only.
#[test]
fn stage9_hoar_on_sheltered_open_slopes_only() {
    let clear_calm_night = WeatherPreset {
        name: "Clear calm humid night".into(),
        summary: String::new(),
        seed: 3,
        base: uniform_base(1.2, 220.0, -7.0, Grain::Rounded, 0.4),
        hours: vec![
            HourWeather {
                air: -7.5,
                precip: 0.0,
                wind: 1.2,
                wind_from: 0.0,
                cloud: 0.0,
                humidity: 0.88,
            };
            10
        ],
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 25,
        run_hour: 6.0,
        falling_snow: 0.0,
        murk: 0.0,
    };

    let sheltered_open = site_n30();
    let forested = SiteParams {
        canopy: 0.75,
        ..site_n30()
    };
    let exposed_ridge = SiteParams {
        exposure: 0.85,
        ..site_n30()
    };

    let (col_open, m_open) = build_column(&clear_calm_night, &sheltered_open);
    let (col_trees, m_trees) = build_column(&clear_calm_night, &forested);
    let (col_ridge, m_ridge) = build_column(&clear_calm_night, &exposed_ridge);

    assert!(m_open.relative_error() < 1.0e-9);
    assert!(m_trees.relative_error() < 1.0e-9);
    assert!(m_ridge.relative_error() < 1.0e-9);

    assert_eq!(
        col_open.surface().unwrap().grain,
        Grain::SurfaceHoar,
        "sheltered open slope should grow surface hoar: {:?}",
        col_open.surface()
    );
    assert!(m_open.vapour > 0.0);
    assert_ne!(
        col_trees.surface().unwrap().grain,
        Grain::SurfaceHoar,
        "forested slope should not grow surface hoar"
    );
    assert_ne!(
        col_ridge.surface().unwrap().grain,
        Grain::SurfaceHoar,
        "exposed ridge should not grow surface hoar"
    );

    // Cloudy night also suppresses surface hoar on open slopes.
    let mut cloudy = clear_calm_night;
    for h in &mut cloudy.hours {
        h.cloud = 0.95;
    }
    let (col_cloudy, _) = build_column(&cloudy, &sheltered_open);
    assert_ne!(
        col_cloudy.surface().unwrap().grain,
        Grain::SurfaceHoar,
        "cloudy night should not grow surface hoar"
    );
}

/// Stage 9 — Rain: Rain then frost leaves an ice or crust layer.
#[test]
fn stage9_rain_then_frost_leaves_ice_or_crust() {
    let mut hours = Vec::new();
    for _ in 0..5 {
        hours.push(HourWeather {
            air: 2.2,
            precip: 1.5,
            wind: 2.5,
            wind_from: 3.5,
            cloud: 1.0,
            humidity: 0.95,
        });
    }
    for _ in 0..16 {
        hours.push(HourWeather {
            air: -10.0,
            precip: 0.0,
            wind: 4.5,
            wind_from: 5.5,
            cloud: 0.1,
            humidity: 0.45,
        });
    }
    let preset = WeatherPreset {
        name: "Rain then frost".into(),
        summary: String::new(),
        seed: 4,
        base: uniform_base(1.0, 180.0, -5.0, Grain::Decomposing, 0.25),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 45,
        run_hour: 9.0,
        falling_snow: 0.0,
        murk: 0.0,
    };

    let (col, mass) = build_column(&preset, &site_n30());
    assert!(mass.relative_error() < 1.0e-9);
    assert!(mass.rain > 5.0);
    let top = col.surface().unwrap();
    assert!(
        matches!(top.grain, Grain::Crust | Grain::Ice),
        "rain then frost must leave Crust or Ice on top, got {top:?}"
    );
    assert!(top.temperature < -2.0 && top.water == 0.0);
}

// ---------------------------------------------------------------------------
// Additional physics, presets, grooming, contact profile, and speed tests
// ---------------------------------------------------------------------------

#[test]
fn faceting_under_steep_temperature_gradient() {
    // Shallow 35 cm cold snowpack over 0 °C ground under -16 °C air -> > 35 °C/m gradient.
    let preset = WeatherPreset {
        name: "Cold clear faceting".into(),
        summary: String::new(),
        seed: 5,
        base: uniform_base(0.35, 160.0, -8.0, Grain::Rounded, 0.35),
        hours: vec![
            HourWeather {
                air: -16.0,
                precip: 0.0,
                wind: 3.0,
                wind_from: 0.0,
                cloud: 0.1,
                humidity: 0.40,
            };
            72
        ],
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 15,
        run_hour: 9.0,
        falling_snow: 0.0,
        murk: 0.0,
    };
    let (col, mass, heat) = build_column_with_heat(&preset, &site_n30());
    assert!(mass.relative_error() < 1.0e-9);
    assert!(heat.relative_error() < 0.01);
    assert!(
        col.layers
            .iter()
            .any(|l| matches!(l.grain, Grain::Faceted | Grain::DepthHoar)),
        "steep gradient (>10 C/m) should grow faceted grains: {:?}",
        col.layers
    );
}

#[test]
fn elevation_lapse_rate_and_orographic_snowfall() {
    let bluebird = &presets()[0];
    let low = SiteParams {
        elevation: 1700.0,
        ..site_n30()
    };
    let high = SiteParams {
        elevation: 2900.0,
        ..site_n30()
    };
    let (col_lo, m_lo) = build_column(bluebird, &low);
    let (col_hi, m_hi) = build_column(bluebird, &high);

    assert!(
        m_hi.snowfall > m_lo.snowfall * 1.4,
        "higher elevation should receive substantially more snow ({:.1} vs {:.1} kg/m²)",
        m_hi.snowfall,
        m_lo.snowfall
    );
    assert!(
        col_hi.surface().unwrap().temperature < col_lo.surface().unwrap().temperature - 4.0,
        "higher elevation should be colder ({:.1} vs {:.1} °C)",
        col_hi.surface().unwrap().temperature,
        col_lo.surface().unwrap().temperature
    );
}

#[test]
fn presets_meet_all_snowpack_and_contact_targets() {
    let all = presets();
    assert_eq!(all.len(), 4);
    let names: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Bluebird powder", "Spring corn", "Storm day", "Boilerplate"]
    );

    let tuning = SnowTuning::default();
    let n30 = site_n30();
    let s30 = SiteParams { aspect: PI, ..n30 };

    // 1. Bluebird powder: 45-70 cm of 60-110 kg/m³ snow over firmer base, cold surface,
    //    standing sinkage 12-30 cm, groomed 400-470 kg/m³ and sinkage < 1 cm.
    let (bb_col, _) = build_column(&all[0], &n30);
    let (bb_depth, bb_rho) = new_snow_depth_and_mean_density(&bb_col, 0.10);
    assert!(
        (0.45..=0.70).contains(&bb_depth),
        "Bluebird new depth {:.3}m outside 0.45..0.70",
        bb_depth
    );
    assert!(
        (60.0..=110.0).contains(&bb_rho),
        "Bluebird mean new density {:.1} outside 60..110",
        bb_rho
    );
    assert!(
        bb_col.surface().unwrap().temperature < -5.0,
        "Bluebird surface should be cold"
    );
    let bb_prof = ContactProfile::from_column(&bb_col, &tuning);
    let bb_sink = bb_prof.depth_at(2500.0);
    assert!(
        (0.12..=0.30).contains(&bb_sink),
        "Bluebird standing sinkage {:.3}m outside 0.12..0.30",
        bb_sink
    );

    let bb_groomed = groom(&bb_col, &all[0]);
    let bb_gtop = bb_groomed.surface().unwrap();
    assert_eq!(bb_gtop.grain, Grain::Groomed);
    assert!(
        (400.0..=470.0).contains(&bb_gtop.density),
        "Bluebird groomed density {:.1} outside 400..470",
        bb_gtop.density
    );
    let bb_gprof = ContactProfile::from_column(&bb_groomed, &tuning);
    assert!(
        bb_gprof.depth_at(2500.0) < 0.01,
        "Bluebird groomed sinkage {:.4}m >= 1 cm",
        bb_gprof.depth_at(2500.0)
    );

    // 2. Spring corn: sunny aspect has 2-6 cm of wet MeltForm corn over firm refrozen
    //    base; shaded aspect is still frozen; groomed is firm/hardpack in shade and
    //    soft/wet in sun.
    let (sc_s, _) = build_column(&all[1], &s30);
    let (sc_n, _) = build_column(&all[1], &n30);
    let mut wet_depth = 0.0;
    for l in sc_s.layers.iter().rev() {
        if l.water > 0.015 && l.grain == Grain::MeltForm {
            wet_depth += l.thickness();
        } else {
            break;
        }
    }
    assert!(
        (0.02..=0.06).contains(&wet_depth),
        "Spring corn south wet depth {:.3}m outside 0.02..0.06",
        wet_depth
    );
    // Underlying base below wet corn must be refrozen (T < 0, w == 0).
    let below_corn = sc_s
        .layers
        .iter()
        .rev()
        .find(|l| l.water == 0.0)
        .expect("Spring corn south must have a refrozen base");
    assert!(
        below_corn.temperature < 0.0 && below_corn.density >= 450.0,
        "Spring corn base should be firm and refrozen: {below_corn:?}"
    );
    assert!(
        sc_n.surface().unwrap().temperature < -1.0 && sc_n.surface().unwrap().water == 0.0,
        "Spring corn north should still be frozen: {:?}",
        sc_n.surface()
    );

    let sc_g_shade = groom(&sc_n, &all[1]);
    let sc_g_sun = groom(&sc_s, &all[1]);
    assert!(
        sc_g_shade.surface().unwrap().density >= 470.0
            && sc_g_shade.surface().unwrap().water == 0.0,
        "Groomed spring corn in shade should be firm/hardpack dry: {:?}",
        sc_g_shade.surface()
    );
    assert!(
        sc_g_sun.surface().unwrap().water > 0.02,
        "Groomed spring corn in sun should be soft and wet: {:?}",
        sc_g_sun.surface()
    );
    let sc_gp_shade = ContactProfile::from_column(&sc_g_shade, &tuning);
    let sc_gp_sun = ContactProfile::from_column(&sc_g_sun, &tuning);
    assert!(sc_gp_shade.depth_at(2500.0) < 0.01);
    assert!(sc_gp_sun.depth_at(2500.0) > sc_gp_shade.depth_at(2500.0));

    // 3. Storm day: 25-40 cm new on sheltered N, wind slab on lee, scoured windward.
    let (st_n, _) = build_column(&all[2], &n30);
    let (st_depth, _) = new_snow_depth_and_mean_density(&st_n, 0.05);
    assert!(
        (0.25..=0.40).contains(&st_depth),
        "Storm day sheltered N new snow {:.3}m outside 0.25..0.40",
        st_depth
    );
    let st_groomed = groom(&st_n, &all[2]);
    assert!(ContactProfile::from_column(&st_groomed, &tuning).depth_at(2500.0) < 0.01);

    // 4. Boilerplate: 1-4 cm crust/ice surface, breakable over softer snow off-piste,
    //    ice-like (>580 kg/m³ or Grain::Ice) on groomed piste.
    let (bp_n, _) = build_column(&all[3], &n30);
    let bp_top = bp_n.surface().unwrap();
    assert!(
        matches!(bp_top.grain, Grain::Crust | Grain::Ice),
        "Boilerplate off-piste top must be Crust or Ice, got {bp_top:?}"
    );
    assert!(
        (0.01..=0.04).contains(&bp_top.thickness()),
        "Boilerplate crust thickness {:.4}m outside 0.01..0.04",
        bp_top.thickness()
    );
    let bp_prof = ContactProfile::from_column(&bp_n, &tuning);
    assert!(
        bp_prof.crust_break > 10_000.0 && bp_prof.crust_break < 200_000.0,
        "Boilerplate off-piste should have breakable crust_break, got {:.0} Pa",
        bp_prof.crust_break
    );

    let bp_groomed = groom(&bp_n, &all[3]);
    let bp_gtop = bp_groomed.surface().unwrap();
    assert!(
        bp_gtop.density > 580.0 || bp_gtop.grain == Grain::Ice,
        "Boilerplate groomed should be ice-like: {bp_gtop:?}"
    );
    assert_eq!(
        ContactProfile::from_column(&bp_groomed, &tuning)
            .surface
            .dominant(),
        SurfaceKind::Ice
    );
}

#[test]
fn every_preset_differs_across_aspects() {
    let n30 = site_n30();
    let s30 = SiteParams { aspect: PI, ..n30 };
    let e30 = SiteParams {
        aspect: 0.5 * PI,
        ..n30
    };
    let w30 = SiteParams {
        aspect: 1.5 * PI,
        ..n30
    };

    for preset in presets() {
        let cols: Vec<SnowColumn> = [n30, e30, s30, w30]
            .iter()
            .map(|s| build_column(&preset, s).0)
            .collect();
        let top_n = cols[0].surface().unwrap();
        let top_s = cols[2].surface().unwrap();
        let top_e = cols[1].surface().unwrap();
        let top_w = cols[3].surface().unwrap();

        let ns_diff = (top_n.temperature - top_s.temperature).abs()
            + (top_n.density - top_s.density).abs() * 0.2
            + (top_n.water - top_s.water).abs() * 200.0
            + (cols[0].depth() - cols[2].depth()).abs() * 100.0;
        let ew_diff = (top_e.temperature - top_w.temperature).abs()
            + (top_e.density - top_w.density).abs() * 0.2
            + (top_e.water - top_w.water).abs() * 200.0
            + (cols[1].depth() - cols[3].depth()).abs() * 100.0;

        assert!(
            ns_diff > 2.0 || ew_diff > 2.0,
            "{}: aspects should produce clearly different snow (ns={ns_diff:.2}, ew={ew_diff:.2})",
            preset.name
        );
    }
}

#[test]
fn custom_weather_is_deterministic_and_responds_to_sliders() {
    let cfg_pow = CustomWeather {
        seed: 99,
        storm_snowfall_mm: 55.0,
        storm_temp_c: -11.0,
        wind_ms: 2.0,
        days_since_storm: 0.5,
        sun: 0.9,
        rain_mm: 0.0,
    };
    let p1 = custom(cfg_pow);
    let p2 = custom(cfg_pow);
    assert_eq!(p1, p2, "same seed and sliders must be bit-identical");

    let cfg_rain = CustomWeather {
        storm_snowfall_mm: 15.0,
        storm_temp_c: -4.0,
        wind_ms: 5.0,
        days_since_storm: 1.5,
        sun: 0.8,
        rain_mm: 10.0,
        ..cfg_pow
    };
    let p_rain = custom(cfg_rain);

    let (c_pow, m_pow, h_pow) = build_column_with_heat(&p1, &site_n30());
    let (c_rain, m_rain, h_rain) = build_column_with_heat(&p_rain, &site_n30());
    assert!(m_pow.relative_error() < 1.0e-9);
    assert!(h_pow.relative_error() < 0.01);
    assert!(m_rain.relative_error() < 1.0e-9);
    assert!(h_rain.relative_error() < 0.01);

    assert!(c_pow.depth() > c_rain.depth() + 0.15);
    assert!(
        matches!(
            c_rain.surface().unwrap().grain,
            Grain::Crust | Grain::Ice | Grain::MeltForm
        ),
        "rain slider followed by freeze should form crust/ice: {:?}",
        c_rain.surface()
    );
}

#[test]
fn archetypes_1500_build_under_three_seconds() {
    // 8 elevations × 8 aspects × 4 slopes × 3 exposures × 2 canopies = 1,536 archetypes
    // (SPEC section 6.3).
    let preset = &presets()[0]; // Bluebird powder: longest history (87 hours = 348 steps).
    let t0 = Instant::now();
    let mut count = 0usize;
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
                        let (col, _mass) = build_column(preset, &site);
                        depth_sum += col.depth();
                        count += 1;
                    }
                }
            }
        }
    }
    let elapsed = t0.elapsed();
    assert_eq!(count, 1536);
    assert!(depth_sum > 100.0);
    assert!(
        elapsed.as_secs_f64() < 3.0,
        "1,536 archetype columns took {:.3}s (budget < 3.0s)",
        elapsed.as_secs_f64()
    );
}

#[test]
fn thin_crust_and_hoar_survive_layer_merging() {
    // Build a column with a thin buried crust and a thin buried surface hoar
    // layer, then bury them under 40 hours of varied snowfall so layer merging
    // is forced to stay within MAX_LAYERS.
    let mut base_layers = vec![
        Layer {
            mass: 300.0,
            density: 400.0,
            temperature: -5.0,
            water: 0.0,
            grain: Grain::Rounded,
            grain_mm: 0.5,
            bond: 0.85,
            age: 120.0,
        },
        Layer {
            mass: 4.5, // 1 cm thin crust
            density: 450.0,
            temperature: -6.0,
            water: 0.0,
            grain: Grain::Crust,
            grain_mm: 1.5,
            bond: 0.95,
            age: 48.0,
        },
        Layer {
            mass: 20.0,
            density: 140.0,
            temperature: -7.0,
            water: 0.0,
            grain: Grain::Decomposing,
            grain_mm: 0.5,
            bond: 0.2,
            age: 24.0,
        },
        Layer {
            mass: 0.30, // 5 mm thin surface hoar
            density: 60.0,
            temperature: -8.0,
            water: 0.0,
            grain: Grain::SurfaceHoar,
            grain_mm: 5.0,
            bond: 0.06,
            age: 8.0,
        },
    ];
    // Add 22 more distinct snow layers to force immediate merging.
    for k in 0..22 {
        base_layers.push(Layer {
            mass: 5.0,
            density: 80.0 + k as f64 * 4.0,
            temperature: -8.0 - (k % 3) as f64,
            water: 0.0,
            grain: Grain::New,
            grain_mm: 0.6,
            bond: 0.05,
            age: 2.0,
        });
    }

    let mut hours = Vec::new();
    for h in 0..36 {
        hours.push(HourWeather {
            air: -12.0 + (h % 6) as f64 * 1.5,
            precip: 1.2,
            wind: 1.5,
            wind_from: 0.0,
            cloud: 0.95,
            humidity: 0.80,
        });
    }

    let preset = WeatherPreset {
        name: "Buried weak layers".into(),
        summary: String::new(),
        seed: 88,
        base: vec![BasePack {
            from_elevation: 0.0,
            layers: base_layers,
        }],
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 30,
        run_hour: 10.0,
        falling_snow: 0.0,
        murk: 0.0,
    };

    let (col, mass, heat) = build_column_with_heat(&preset, &site_n30());
    assert!(col.layers.len() <= MAX_LAYERS);
    assert!(mass.relative_error() < 1.0e-9);
    assert!(heat.relative_error() < 0.01);
    assert!(
        col.layers.iter().any(|l| l.grain == Grain::Crust),
        "thin Crust layer must survive layer merging: {:?}",
        col.layers
    );
    assert!(
        col.layers.iter().any(|l| l.grain == Grain::SurfaceHoar),
        "thin SurfaceHoar layer must survive layer merging: {:?}",
        col.layers
    );
}
