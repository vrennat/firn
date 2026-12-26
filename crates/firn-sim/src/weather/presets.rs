//! Weather presets (SPEC section 14) and seeded custom weather builder.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::math::{PI, Pcg32, TAU, clamp, cos, fmax, sin};
use crate::snow::{Grain, Layer};

use super::{BasePack, HourWeather, Outlook, WeatherPreset};

/// Sliders for the custom weather preset (SPEC section 14).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomWeather {
    pub seed: u64,
    /// Total storm snowfall water equivalent at reference elevation, mm (0 to 120).
    pub storm_snowfall_mm: f64,
    /// Mean storm air temperature at reference elevation, °C (-20 to 2).
    pub storm_temp_c: f64,
    /// Characteristic wind speed, m/s (0 to 25).
    pub wind_ms: f64,
    /// Days elapsed between the end of the storm and the run (0 to 7).
    pub days_since_storm: f64,
    /// Post-storm clear sky / sunshine factor, 0 (overcast) to 1 (clear).
    pub sun: f64,
    /// Rain event water equivalent, mm (0 to 40).
    pub rain_mm: f64,
}

impl Default for CustomWeather {
    fn default() -> Self {
        Self {
            seed: 2026,
            storm_snowfall_mm: 40.0,
            storm_temp_c: -8.0,
            wind_ms: 4.0,
            days_since_storm: 1.0,
            sun: 0.85,
            rain_mm: 0.0,
        }
    }
}

/// How many presets there are. In the settings the number after them is the custom
/// weather.
pub const PRESETS: usize = 8;

/// The weathers to choose from. Saved runs name them by number, so new ones go last.
pub fn presets() -> Vec<WeatherPreset> {
    let all: [_; PRESETS] = [
        bluebird_powder(),
        spring_corn(),
        storm_day(),
        boilerplate(),
        windblown(),
        valley_cloud(),
        wet_snow(),
        flat_light(),
    ];
    all.into()
}

/// Builds a seeded weather preset from user sliders.
pub fn custom(cfg: CustomWeather) -> WeatherPreset {
    let mut rng = Pcg32::new(cfg.seed, 0x5745_4154);

    let snowfall_mm = clamp(cfg.storm_snowfall_mm, 0.0, 150.0);
    let storm_temp = clamp(cfg.storm_temp_c, -25.0, 4.0);
    let wind_base = clamp(cfg.wind_ms, 0.0, 30.0);
    let days_after = clamp(cfg.days_since_storm, 0.0, 7.0);
    let sun = clamp(cfg.sun, 0.0, 1.0);
    let rain_mm = clamp(cfg.rain_mm, 0.0, 60.0);

    let storm_hours = if snowfall_mm > 0.5 { 36usize } else { 0usize };
    let rain_hours = if rain_mm > 0.5 { 8usize } else { 0usize };
    let post_hours = (days_after * 24.0 + 0.5) as usize;
    let total_hours = (storm_hours + rain_hours + post_hours).max(12);

    let run_hour = 11.0;
    let day_of_year = if storm_temp > -2.0 && sun > 0.6 {
        95
    } else {
        40
    };
    let main_wind_from = rng.range(3.6, 5.2);

    let mut hours = Vec::with_capacity(total_hours);
    let start_abs_hour = run_hour - total_hours as f64;

    for idx in 0..total_hours {
        let h_of_day = ((start_abs_hour + idx as f64) % 24.0 + 24.0) % 24.0;
        let diurnal = -cos(TAU * (h_of_day - 3.0) / 24.0); // min at 03:00, max at 15:00
        let jitter_t = rng.range(-0.6, 0.6);
        let jitter_w = rng.range(0.75, 1.25);

        let hw = if idx < storm_hours {
            let phase = idx as f64 / storm_hours as f64;
            let envelope = 0.5 + 0.8 * sin(PI * phase);
            let mean_rate = snowfall_mm / storm_hours as f64;
            HourWeather {
                air: storm_temp + 1.2 * diurnal + jitter_t,
                precip: fmax(0.0, mean_rate * envelope * rng.range(0.7, 1.3)),
                wind: clamp(wind_base * jitter_w, 0.5, 30.0),
                wind_from: main_wind_from + rng.range(-0.25, 0.25),
                cloud: clamp(0.85 + rng.range(0.0, 0.15), 0.0, 1.0),
                humidity: clamp(0.82 + rng.range(-0.05, 0.12), 0.3, 0.98),
            }
        } else if idx < storm_hours + rain_hours {
            let rate = rain_mm / rain_hours as f64;
            HourWeather {
                air: 2.5 + 0.8 * diurnal + jitter_t * 0.5,
                precip: fmax(0.0, rate * rng.range(0.8, 1.2)),
                wind: clamp(fmax(wind_base * 0.8, 3.0) * jitter_w, 1.0, 25.0),
                wind_from: main_wind_from + rng.range(-0.2, 0.2),
                cloud: 0.98,
                humidity: 0.95,
            }
        } else {
            let post_temp = if rain_mm > 0.5 {
                // Hard post-frontal freeze after rain.
                -7.5 + 3.0 * sun * diurnal
            } else {
                clamp(storm_temp + 2.5, -14.0, 1.5) + (2.0 + 3.5 * sun) * diurnal
            };
            let cloud = clamp(1.0 - sun + rng.range(-0.06, 0.06), 0.0, 1.0);
            let post_wind = clamp(wind_base * (0.4 + 0.3 * (1.0 - sun)) * jitter_w, 0.4, 25.0);
            HourWeather {
                air: post_temp + jitter_t * 0.5,
                precip: 0.0,
                wind: post_wind,
                wind_from: main_wind_from + rng.range(-0.3, 0.3),
                cloud,
                humidity: clamp(0.46 + 0.36 * cloud + rng.range(-0.04, 0.04), 0.3, 0.95),
            }
        };
        hours.push(hw);
    }

    // Normalize storm snowfall and rain totals to match the requested sliders.
    normalize_precip(&mut hours[..storm_hours], snowfall_mm);
    if rain_hours > 0 {
        normalize_precip(&mut hours[storm_hours..storm_hours + rain_hours], rain_mm);
    }

    let falling_snow = if days_after < 0.05 && snowfall_mm > 2.0 && storm_temp < 0.5 {
        clamp(snowfall_mm / 40.0, 0.2, 1.0)
    } else {
        0.0
    };
    let murk = clamp(
        1.0 - sun * (if falling_snow > 0.0 { 0.3 } else { 1.0 }),
        0.05,
        0.95,
    );

    WeatherPreset {
        name: String::from("Custom"),
        summary: String::from("Seeded custom weather history"),
        seed: cfg.seed,
        base: winter_base_packs(false),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year,
        run_hour,
        sky: Outlook {
            murk,
            snow: falling_snow,
            // Clouds break up as the sun wins, and the last of a storm comes in squalls.
            cloud: 0.6 * (1.0 - murk),
            sea: 0.0,
            change: if falling_snow > 0.0 { 0.9 } else { 0.6 },
        },
    }
}

fn normalize_precip(slice: &mut [HourWeather], target_mm: f64) {
    let sum: f64 = slice.iter().map(|h| h.precip).sum();
    if sum > 1e-9 && target_mm > 0.0 {
        let scale = target_mm / sum;
        for h in slice {
            h.precip *= scale;
        }
    }
}

fn firm_layer(depth: f64, density: f64, temperature: f64, grain: Grain, bond: f64) -> Layer {
    Layer {
        mass: depth * density,
        density,
        temperature,
        water: 0.0,
        grain,
        grain_mm: if grain == Grain::MeltForm { 1.8 } else { 0.45 },
        bond,
        age: 240.0,
    }
}

fn winter_base_packs(with_soft_top: bool) -> Vec<BasePack> {
    let bands = [
        (1500.0, 0.85, -2.5),
        (2000.0, 1.25, -5.5),
        (2500.0, 1.65, -8.0),
    ];
    let mut packs = Vec::with_capacity(bands.len());
    for (elev, depth, temp) in bands {
        let mut layers = vec![
            firm_layer(depth * 0.55, 420.0, temp * 0.40, Grain::Rounded, 0.82),
            firm_layer(depth * 0.45, 360.0, temp, Grain::Rounded, 0.72),
        ];
        if with_soft_top {
            // Soft settled snow atop the base so rain + freeze forms a breakable crust.
            layers.push(Layer {
                mass: 0.32 * 165.0,
                density: 165.0,
                temperature: temp - 1.5,
                water: 0.0,
                grain: Grain::Decomposing,
                grain_mm: 0.55,
                bond: 0.22,
                age: 36.0,
            });
        }
        packs.push(BasePack {
            from_elevation: elev,
            layers,
        });
    }
    packs
}

fn spring_base_packs() -> Vec<BasePack> {
    let bands = [
        (1500.0, 0.90, -2.0),
        (2000.0, 1.45, -4.0),
        (2500.0, 1.95, -5.5),
    ];
    let mut packs = Vec::with_capacity(bands.len());
    for (elev, depth, temp) in bands {
        let deep = fmax(depth - 0.23, 0.40);
        packs.push(BasePack {
            from_elevation: elev,
            layers: vec![
                firm_layer(deep * 0.55, 475.0, temp * 0.45, Grain::MeltForm, 0.88),
                firm_layer(deep * 0.45, 460.0, temp * 0.85, Grain::MeltForm, 0.86),
                firm_layer(0.10, 455.0, temp, Grain::MeltForm, 0.88),
                firm_layer(0.05, 455.0, temp, Grain::MeltForm, 0.90),
                firm_layer(0.04, 455.0, temp - 0.4, Grain::Crust, 0.93),
                firm_layer(0.04, 460.0, temp - 0.8, Grain::Crust, 0.95),
            ],
        });
    }
    packs
}

/// Hours of weather up to `run_hour`, each made from its number, the time of the day as a
/// wave from -1 at three in the night to 1 at three in the afternoon, and chance.
fn history(
    rng: &mut Pcg32,
    total: usize,
    run_hour: f64,
    mut hour: impl FnMut(usize, f64, &mut Pcg32) -> HourWeather,
) -> Vec<HourWeather> {
    (0..total)
        .map(|i| {
            let time = run_hour - (total - i) as f64;
            hour(i, -cos(TAU * (time - 3.0) / 24.0), rng)
        })
        .collect()
}

fn bluebird_powder() -> WeatherPreset {
    let seed = 1001;
    let mut rng = Pcg32::new(seed, 1);
    let storm_hours = 72usize;
    let clear_night = 10usize;
    let sunny_morning = 5usize;
    let total = storm_hours + clear_night + sunny_morning;
    let run_hour = 11.0;
    let start_abs = run_hour - total as f64;
    let mut hours = Vec::with_capacity(total);

    for i in 0..total {
        let hod = ((start_abs + i as f64) % 24.0 + 24.0) % 24.0;
        let diurnal = -cos(TAU * (hod - 3.0) / 24.0);
        if i < storm_hours {
            // Three cold storm days, staying cold so the storm snow stays
            // light and airy (60-110 kg/m³).
            let frac = i as f64 / storm_hours as f64;
            let wave = 0.65 + 0.55 * sin(TAU * frac * 1.5);
            hours.push(HourWeather {
                air: -10.5 - 3.5 * frac + 0.9 * diurnal + rng.range(-0.4, 0.4),
                precip: fmax(0.0, 0.78 * wave * rng.range(0.75, 1.25)),
                wind: clamp(1.8 + rng.range(-0.5, 0.8), 0.8, 3.2),
                wind_from: 4.5 + rng.range(-0.2, 0.2),
                cloud: clamp(0.90 + rng.range(-0.05, 0.10), 0.75, 1.0),
                humidity: clamp(0.78 + rng.range(-0.04, 0.06), 0.65, 0.90),
            });
        } else if i < storm_hours + clear_night {
            // Clear, calm, dry post-frontal night: frigid surface, minimal wind.
            hours.push(HourWeather {
                air: -12.0 + 1.0 * diurnal + rng.range(-0.3, 0.3),
                precip: 0.0,
                wind: clamp(1.8 + rng.range(-0.3, 0.4), 1.0, 2.5),
                wind_from: 0.4 + rng.range(-0.2, 0.2),
                cloud: 0.02,
                humidity: 0.46,
            });
        } else {
            // Bright bluebird morning: south aspects warm under sun, north stays cold.
            let m = (i - storm_hours - clear_night) as f64 / sunny_morning as f64;
            hours.push(HourWeather {
                air: -10.5 + 5.0 * m + rng.range(-0.2, 0.2),
                precip: 0.0,
                wind: clamp(1.8 + rng.range(-0.3, 0.4), 1.0, 2.5),
                wind_from: 0.4 + rng.range(-0.2, 0.2),
                cloud: 0.04,
                humidity: 0.45,
            });
        }
    }
    // ~54 mm SWE -> ~55-64 cm of light 70-105 kg/m³ powder.
    normalize_precip(&mut hours[..storm_hours], 54.0);

    WeatherPreset {
        name: String::from("Bluebird powder"),
        summary: String::from("Three cold storm days, a clear calm night and a sunny morning"),
        seed,
        base: winter_base_packs(false),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 38,
        run_hour,
        sky: Outlook {
            murk: 0.04,
            snow: 0.0,
            cloud: 0.15,
            sea: 0.0,
            change: 0.6,
        },
    }
}

fn spring_corn() -> WeatherPreset {
    let seed = 2002;
    let mut rng = Pcg32::new(seed, 2);
    // Three spring melt-freeze days ending at 12:00 (prime midday corn).
    let total = 72usize;
    let run_hour = 12.0;
    let start_abs = run_hour - total as f64;
    let mut hours = Vec::with_capacity(total);

    for i in 0..total {
        let hod = ((start_abs + i as f64) % 24.0 + 24.0) % 24.0;
        let diurnal = -cos(TAU * (hod - 3.5) / 24.0);
        // Overnight lows around -10.5 °C refreeze the pack solidly each night;
        // midday air around -1.5 °C lets strong spring sun thaw 2-6 cm of wet
        // corn on south aspects while shaded north aspects stay frozen.
        let air = -6.0 + 4.5 * diurnal + rng.range(-0.25, 0.25);
        hours.push(HourWeather {
            air,
            precip: 0.0,
            wind: clamp(
                2.8 + 0.8 * fmax(diurnal, 0.0) + rng.range(-0.3, 0.3),
                1.6,
                4.4,
            ),
            wind_from: 3.9 + rng.range(-0.2, 0.2),
            cloud: clamp(0.05 + rng.range(0.0, 0.05), 0.0, 0.18),
            humidity: clamp(0.46 - 0.08 * diurnal + rng.range(-0.03, 0.03), 0.30, 0.58),
        });
    }

    WeatherPreset {
        name: String::from("Spring corn"),
        summary: String::from("Old settled pack with daily melt and freeze"),
        seed,
        base: spring_base_packs(),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 81,
        run_hour,
        sky: Outlook {
            murk: 0.05,
            snow: 0.0,
            cloud: 0.35,
            sea: 0.0,
            change: 0.7,
        },
    }
}

fn storm_day() -> WeatherPreset {
    let seed = 3003;
    let mut rng = Pcg32::new(seed, 3);
    let total = 42usize;
    let run_hour = 11.0;
    let start_abs = run_hour - total as f64;
    let mut hours = Vec::with_capacity(total);

    for i in 0..total {
        let hod = ((start_abs + i as f64) % 24.0 + 24.0) % 24.0;
        let diurnal = -cos(TAU * (hod - 3.0) / 24.0);
        let frac = i as f64 / total as f64;
        // Strong SW storm wind with active snowfall right into the run hour.
        let wind = clamp(
            10.5 + 3.5 * sin(PI * frac) + rng.range(-1.2, 1.5),
            7.5,
            16.5,
        );
        let precip = fmax(
            0.0,
            0.95 * (0.7 + 0.5 * sin(PI * frac)) * rng.range(0.75, 1.25),
        );
        hours.push(HourWeather {
            air: -6.0 + 0.8 * diurnal + rng.range(-0.5, 0.5),
            precip,
            wind,
            wind_from: 4.1 + rng.range(-0.18, 0.18),
            cloud: clamp(0.95 + rng.range(-0.03, 0.05), 0.90, 1.0),
            humidity: clamp(0.90 + rng.range(-0.03, 0.05), 0.82, 0.98),
        });
    }
    // ~42 mm SWE -> ~30-37 cm new on sheltered N slope; deeper wind-slab on lee,
    // scoured thin on windward ridges.
    normalize_precip(&mut hours, 42.0);

    WeatherPreset {
        name: String::from("Storm day"),
        summary: String::from("Active snow, flat light and strong wind loading lee slopes"),
        seed,
        base: winter_base_packs(false),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 22,
        run_hour,
        sky: Outlook {
            murk: 0.7,
            snow: 0.55,
            cloud: 0.55,
            sea: 0.0,
            change: 0.9,
        },
    }
}

fn boilerplate() -> WeatherPreset {
    let seed = 4004;
    let mut rng = Pcg32::new(seed, 4);
    let rain_hours = 5usize;
    let freeze_hours = 25usize;
    let total = rain_hours + freeze_hours;
    let run_hour = 10.0;
    let start_abs = run_hour - total as f64;
    let mut hours = Vec::with_capacity(total);

    for i in 0..total {
        let hod = ((start_abs + i as f64) % 24.0 + 24.0) % 24.0;
        let diurnal = -cos(TAU * (hod - 3.0) / 24.0);
        if i < rain_hours {
            // Brief mild warm-sector rain wetting only the top 2-3 cm.
            hours.push(HourWeather {
                air: 1.7 + 0.2 * diurnal + rng.range(-0.1, 0.1),
                precip: 1.1 * rng.range(0.85, 1.15),
                wind: clamp(2.2 + rng.range(-0.4, 0.4), 1.4, 3.5),
                wind_from: 3.8 + rng.range(-0.2, 0.2),
                cloud: 0.98,
                humidity: 0.95,
            });
        } else {
            // Sharp arctic cold front and brisk dry freeze (no hoar).
            let f = (i - rain_hours) as f64 / freeze_hours as f64;
            let ramp = clamp(f * 3.0, 0.0, 1.0);
            let air = -4.0 - 8.5 * ramp + 1.5 * diurnal + rng.range(-0.3, 0.3);
            hours.push(HourWeather {
                air,
                precip: 0.0,
                wind: clamp(5.5 - 1.0 * ramp + rng.range(-0.4, 0.4), 3.5, 7.0),
                wind_from: 5.5 + rng.range(-0.2, 0.2),
                cloud: clamp(0.45 * (1.0 - ramp) + 0.05, 0.04, 0.55),
                humidity: clamp(0.68 - 0.26 * ramp, 0.38, 0.72),
            });
        }
    }
    // ~5.5 mm rain wets the top 2-3 cm without saturating the soft snow beneath.
    normalize_precip(&mut hours[..rain_hours], 5.5);

    WeatherPreset {
        name: String::from("Boilerplate"),
        summary: String::from("Rain then a hard freeze: ice on the piste, breakable crust off it"),
        seed,
        base: winter_base_packs(true),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 40,
        run_hour,
        sky: Outlook {
            murk: 0.1,
            snow: 0.0,
            cloud: 0.35,
            sea: 0.0,
            change: 0.5,
        },
    }
}

fn windblown() -> WeatherPreset {
    let seed = 5005;
    let mut rng = Pcg32::new(seed, 5);
    let storm = 30;
    let run_hour = 12.0;
    // A cold storm, then a clear gale out of the northwest that carries what fell over
    // the ridges: bare and hard to windward, deep and stiff behind them.
    let mut hours = history(&mut rng, storm + 16, run_hour, |i, day, rng| {
        let snowing = i < storm;
        HourWeather {
            air: -9.0 + 1.5 * day + rng.range(-0.4, 0.4),
            precip: if snowing { rng.range(0.7, 1.3) } else { 0.0 },
            wind: if snowing { 5.0 } else { 13.0 } + rng.range(-1.0, 1.0),
            wind_from: 5.4 + rng.range(-0.15, 0.15),
            cloud: if snowing { 0.95 } else { 0.15 },
            humidity: if snowing { 0.85 } else { 0.5 },
        }
    });
    normalize_precip(&mut hours[..storm], 38.0);
    WeatherPreset {
        name: String::from("Windblown"),
        summary: String::from("A clear gale after the storm: hard ridges, deep lee slopes"),
        seed,
        base: winter_base_packs(false),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 30,
        run_hour,
        sky: Outlook {
            murk: 0.06,
            snow: 0.0,
            cloud: 0.38,
            sea: 0.0,
            change: 0.9,
        },
    }
}

fn valley_cloud() -> WeatherPreset {
    let seed = 6006;
    let mut rng = Pcg32::new(seed, 6);
    let storm = 14;
    let run_hour = 10.0;
    // Some snow, then three clear, still days. The cold air has run down into the valley
    // and filled it with cloud, and frost has grown on the snow in the nights.
    let mut hours = history(&mut rng, storm + 70, run_hour, |i, day, rng| {
        let snowing = i < storm;
        HourWeather {
            air: if snowing { -8.0 } else { -5.0 + 2.5 * day } + rng.range(-0.3, 0.3),
            precip: if snowing { rng.range(0.7, 1.3) } else { 0.0 },
            wind: rng.range(0.6, 1.6),
            wind_from: 3.4 + rng.range(-0.3, 0.3),
            cloud: if snowing { 0.95 } else { 0.03 },
            humidity: if snowing { 0.85 } else { 0.62 },
        }
    });
    normalize_precip(&mut hours[..storm], 22.0);
    WeatherPreset {
        name: String::from("Valley cloud"),
        summary: String::from("Sun and settled snow up high, and a sea of cloud to ski down into"),
        seed,
        base: winter_base_packs(false),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 12,
        run_hour,
        sky: Outlook {
            murk: 0.03,
            snow: 0.0,
            cloud: 0.06,
            sea: 0.4,
            change: 0.7,
        },
    }
}

fn wet_snow() -> WeatherPreset {
    let seed = 7007;
    let mut rng = Pcg32::new(seed, 7);
    let sunny = 48;
    let run_hour = 11.0;
    // Two mild days that baked the sunny sides, and since yesterday thick, heavy snow
    // hardly below freezing, with no wind.
    let mut hours = history(&mut rng, sunny + 26, run_hour, |i, day, rng| {
        let snowing = i >= sunny;
        HourWeather {
            air: if snowing {
                -1.0 + 0.4 * day
            } else {
                1.0 + 4.5 * day
            } + rng.range(-0.15, 0.15),
            precip: if snowing { rng.range(0.7, 1.3) } else { 0.0 },
            wind: rng.range(1.0, 2.2),
            wind_from: 3.6 + rng.range(-0.3, 0.3),
            cloud: if snowing { 1.0 } else { 0.1 },
            humidity: if snowing { 0.96 } else { 0.6 },
        }
    });
    normalize_precip(&mut hours[sunny..], 44.0);
    WeatherPreset {
        name: String::from("Heavy snowfall"),
        summary: String::from("Big flakes, no wind and deep, damp snow that grabs the skis"),
        seed,
        base: winter_base_packs(false),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 60,
        run_hour,
        sky: Outlook {
            murk: 0.97,
            snow: 0.8,
            cloud: 0.0,
            sea: 0.0,
            change: 0.3,
        },
    }
}

fn flat_light() -> WeatherPreset {
    let seed = 8008;
    let mut rng = Pcg32::new(seed, 8);
    let storm = 10;
    let run_hour = 13.0;
    // A little snow four days ago that has settled since, now under a high grey lid.
    let mut hours = history(&mut rng, storm + 90, run_hour, |i, day, rng| {
        let snowing = i < storm;
        HourWeather {
            air: -2.0 + 4.0 * day + rng.range(-0.3, 0.3),
            precip: if snowing { rng.range(0.7, 1.3) } else { 0.0 },
            wind: rng.range(2.0, 4.0),
            wind_from: 4.4 + rng.range(-0.3, 0.3),
            cloud: if i < storm + 60 { 0.1 } else { 1.0 },
            humidity: 0.7,
        }
    });
    normalize_precip(&mut hours[..storm], 12.0);
    WeatherPreset {
        name: String::from("Flat light"),
        summary: String::from("High grey cloud over settled snow, and no shadows to read it by"),
        seed,
        base: winter_base_packs(false),
        hours,
        reference_elevation: 2300.0,
        latitude: 46.0,
        day_of_year: 50,
        run_hour,
        sky: Outlook {
            murk: 0.95,
            snow: 0.0,
            cloud: 0.0,
            sea: 0.0,
            change: 0.1,
        },
    }
}
