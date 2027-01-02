//! The Crown, both docks and Icehouse. The coarse mountainside is drawn in examples/heights.
//! Finish the landing, waiting shelf and station grades on the two-metre grid.
use crate::{
    Mountain, Mountainside,
    generate::{CARVED, CLEAR, GROOM, TRAIL, noise},
};
use firn_sim::math::{hypot, lerp, smoothstep as ease};
use std::sync::{Arc, LazyLock};

mod bowline;
mod fall_line;
pub(crate) mod link;
mod talus;
mod twins;
pub(crate) mod west;
pub(crate) use twins::BASINS;
pub const ID: &str = "horseshoe";

pub fn places() -> &'static [Arc<Mountain>] {
    static HILLS: LazyLock<[Arc<Mountain>; 1]> = LazyLock::new(|| {
        let mut m = Mountain::parse(
            ID,
            include_str!("../../../data/mountains/horseshoe.ron"),
            include_bytes!("../../../data/mountains/horseshoe.heights"),
        )
        .expect("Horseshoe terrain");
        // Include this final grade in the world cache and private group ID.
        for byte in include_bytes!("horseshoe.rs")
            .iter()
            .chain(include_bytes!("horseshoe/twins.rs"))
            .chain(include_bytes!("horseshoe/link.rs"))
            .chain(include_bytes!("horseshoe/bowline.rs"))
            .chain(include_bytes!("horseshoe/fall_line.rs"))
            .chain(include_bytes!("horseshoe/talus.rs"))
            .chain(include_bytes!("horseshoe/west.rs"))
            .chain(include_bytes!("water.rs"))
            .chain(include_bytes!("snow.rs"))
            .chain(twins::SURVEY)
        {
            m.key = (m.key ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
        [Arc::new(m)]
    });
    &*HILLS
}

pub(crate) fn groves(side: &Mountainside, land: &mut [crate::Land]) {
    twins::groves(side, land);
    fall_line::groves(side, land);
}

pub fn finish(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    for j in 0..m {
        let z = (4 * j) as f64;
        for i in 0..m {
            let x = (4 * i) as f64;
            let shelf = (x - 2678.).abs() < 105. && (1050. ..1690.).contains(&z);
            let dock = ((x - 1350.).abs() < 92. && (z - 2692.).abs() < 57.)
                || ((x - 3800.).abs() < 104. && (z - 3232.).abs() < 56.);
            let gate = (x - 2688.).abs() < 84. && (z - 368.).abs() < 44.;
            let along = ((x - 1392.) * 1248. - (z - 2704.) * 2352.) / 2662.594;
            let off = ((x - 1392.) * 2352. + (z - 2704.) * 1248.) / 2662.594;
            let east = (-(x - 3744.) * 1004. - (z - 3236.) * 2886.) / 3055.652;
            let right = ((x - 3744.) * 2886. - (z - 3236.) * 1004.) / 3055.652;
            let span = ((0. ..2663.).contains(&along) && off.abs() < 13.)
                || ((0. ..3056.).contains(&east) && right.abs() < 13.);
            // Pack the stopping apron so skiers can push away after waiting.
            let sounding = (1260. ..1444.).contains(&z) && (2696. ..=2756.).contains(&x);
            if sounding || (1444. ..=1648.).contains(&z) && (x - 2678.).abs() <= 90. {
                side.mask[j * m + i] |= GROOM | TRAIL;
            }
            if dock || gate {
                side.mask[j * m + i] |= GROOM;
            }
            let ice = (x - 2696.).abs() < 120. && (z - 4790.).abs() < 92.;
            let shuttle = if z > 2750. {
                let dw = (x - 2652., z - 4844.);
                let de = (x - 2752., z - 4840.);
                (z < 4850. && z > 2760. && (dw.0 * 2072. - dw.1 * 1268.).abs() < 13. * 2429.199)
                    || (z < 4850.
                        && z > 3284.
                        && (de.0 * 1544. + de.1 * 1008.).abs() < 13. * 1843.909)
            } else {
                false
            };
            let spur = hypot(x - 1010., z - 3312.) < 50.;
            let bench = hypot(x - 528., z - 1084.) < 65. || hypot(x - 4688., z - 748.) < 65.;
            let slab = (1064. ..2744.).contains(&z)
                && (1680. * (x - 544.) - 712. * (z - 1064.)).abs() < 13. * 1824.649;
            let sugar = (728. ..3264.).contains(&z)
                && (2536. * (x - 4680.) + 752. * (z - 728.)).abs() < 13. * 2645.146;
            if bench || slab || sugar {
                side.mask[j * m + i] |= CLEAR | CARVED;
            }
            if ice {
                side.mask[j * m + i] |= GROOM;
            }
            if shelf || dock || gate || span || ice || shuttle || spur {
                side.mask[j * m + i] |= CLEAR | CARVED;
            }
        }
    }
    // Hold both approaches straight before they join. A metre of
    // rounding at the lip would eat much of the air over this short step.
    for z in (1152..=1672).step_by(2) {
        for x in (2560..=2800).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let (x, z) = (x as f64, z as f64);
            let mut y = f64::from(*h);
            let weight =
                ease(1220., 1248., z) * ease(1398., 1352., z) * ease(24., 11., (x - 2656.).abs());
            let d = z - 1272.;
            let ramp = if d < 0. {
                -0.175 * d
            } else {
                -(d.min(4.8 + 0.4 * d))
            };
            y = lerp(y, 2904. + ramp, weight);
            // The line of sight from the bypass crosses the shoulder of the landing.
            if (0. ..42.).contains(&d) && (2616. ..=2656.).contains(&x) {
                let cap = 2904. - (0.52 * d).min(4.8 + 0.4 * d);
                y = y.min(cap);
            }
            let shelf =
                ease(1424., 1448., z) * ease(1672., 1648., z) * ease(110., 90., (x - 2678.).abs());
            let flat = 2837. - 0.035 * (z - 1448.);
            let bed = lerp(y, flat, shelf);
            // Carry Sounding's grade farther across The Perch. Ease onto
            // the shared snow before the fork, leaving Keel's landing level.
            let lane = ease(2674., 2698., x) * ease(2778., 2752., x);
            // Carry a steady pitch past the sign. Integrate linear
            // changes in grade to avoid a knuckle at either transition.
            let roll_in = |start: f64, end: f64| {
                let width = end - start;
                let t = (z - start).clamp(0., width);
                0.5 * t * t / width + (z - end).max(0.)
            };
            // Two shallow rolls interrupt the long open stretch. No
            // abrupt crest and no flat spot between them.
            let swell = |centre: f64| {
                let u = ((z - centre) / 44.).clamp(-1., 1.);
                (1. - u * u).powi(3)
            };
            let approach = 2903.1 + 0.75 * swell(1260.) + 0.86 * swell(1372.)
                - 0.235 * (z - 1340.)
                - 0.175 * roll_in(1340., 1400.)
                + 0.348 * roll_in(1494., 1530.);
            // Round the join between the steep chute and the run-out
            // over four metres of height on either side of their crossing.
            let rise = approach - bed;
            let roll = if rise.abs() < 4. {
                (rise + 4.).powi(2) / 16.
            } else {
                rise.max(0.)
            };
            let lift = lerp(roll, rise, ease(1400., 1448., z));
            let blend = ease(1152., 1188., z) * ease(1622., 1588., z);
            *h = (bed + blend * lane * lift) as f32;
        }
    }
    fork(side);
    chute_walls(side);
    cornice(side);
    // Leave a full lane on either arm of the fork. The snow between
    // them rolls down to a small projecting bench above the lake.
    for z in (1648..=1936).step_by(2) {
        for x in (2460..=2880).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let (x, z) = (x as f64, z as f64);
            let d = z - 1648.;
            let u = x - 2688.;
            let grain = |s| noise(396, x / s, z / s);
            let west = (-u).max(0.);
            let east = u.max(0.);
            let shoulder = 22. + 0.78 * (west - 9.).max(0.) - 0.12 * (west - 80.).max(0.)
                + 0.81 * (east - 7.).max(0.)
                - 0.20 * (east - 72.).max(0.);
            let ragged = (6. * grain(22.) + 2. * grain(7.)) * ease(6., 28., u.abs());
            let beyond = (d - shoulder - ragged).max(0.);
            let grade = 2830. - 0.12 * d - 0.073 * u.abs().min(1.3 * d);
            let ledge = grade - (2.25 + 0.23 * grain(34.)) * beyond;
            let blend = ease(2460., 2560., x) * ease(2880., 2810., x) * ease(1936., 1810., z);
            let approach = ease(0., 16., d) * ease(90., 44., d);
            // The east turn reaches the lower lip a little later than the west.
            let turn = ease(0., 30., east) * ease(80., 48., d);
            let old = lerp(f64::from(*h), grade, approach.max(turn));
            let cliff = lerp(old, ledge, ease(0., 12., beyond));
            // The spur slopes toward the low end of the slab. Two
            // scallops bite into its nose, leaving a longer west toe.
            let t = x - 2691.;
            let edge = 1747. - 0.26 * t - 0.020 * t * t + 8. * grain(14.) + 3. * grain(6.);
            let drop = (z - edge).max(0.);
            let flank = (t.abs() - 15.).max(0.);
            let snow = 2792.
                - 0.065 * t
                - 0.10 * (z - 1724.)
                - 0.018 * flank * flank
                - (1.9 + 0.42 * grain(14.)) * drop * ease(0., 10., drop)
                + (2.8 * grain(12.) + 1.4 * grain(6.)) * ease(6., 24., hypot(t, z - 1724.));
            let roll = (z - 1670.).max(0.);
            let upper = grade - (1.01 + 0.08 * grain(17.)) * roll * ease(0., 7., roll);
            let depth = upper - snow;
            let slope = lerp(snow, upper, ease(-5., 5., depth));
            let window = ease(1666., 1670., z) * ease(1830., 1780., z);
            let width = 10. + ease(1668., 1722., z) * 18.;
            let face = lerp(
                cliff,
                slope,
                window * ease(width + 14., width, (u - 2.).abs()),
            );
            *h = lerp(f64::from(*h), face, blend) as f32;
        }
    }
    // The cap faces across the shelf. Feed its low end with an even
    // run-in and carry the landing out to the west exit below the rock.
    if let Some(slab) = side
        .mountain
        .scenery
        .places
        .iter()
        .find(|p| p.what == crate::scenery::Model::PerchRock)
    {
        let (origin, down) = slab.at.find(&side.mountain);
        let axis = crate::scenery::turned(down, slab.turn);
        for z in (1664..=1836).step_by(2) {
            for x in (2450..=2768).step_by(2) {
                let d = glam::DVec2::new(x as f64, z as f64) - origin;
                let run = -d.perp_dot(axis);
                let off = d.dot(axis);
                let weight =
                    ease(-65., -38., run) * ease(230., 170., run) * ease(24., 10., off.abs());
                if weight == 0. {
                    continue;
                }
                let grade = crate::generate::curve(
                    &[
                        (-65., 2818.),
                        (-40., 2796.),
                        (-22., 2792.),
                        (-14., 2792.),
                        (2., 2792.),
                        (13., 2795.6),
                        (20., 2795.3),
                        (36., 2791.5),
                        (56., 2782.5),
                        (77., 2778.),
                        (122., 2775.),
                        (205., 2769.),
                        (230., 2762.),
                    ],
                    run,
                    false,
                );
                let h = &mut side.ground[z / 2 * n + x / 2];
                *h = lerp(f64::from(*h), grade + 0.003 * off * off, weight) as f32;
            }
        }
    }
    // Carry the west exit into the landing at a shallow angle. The
    // steeper fall of the exit runs out beside the toe of the snowfield.
    for z in (1680..=1870).step_by(2) {
        for x in (2360..=2640).step_by(2) {
            let dx = 2616. - x as f64;
            let dz = z as f64 - 1704.;
            let along = 0.8542 * dx + 0.5199 * dz;
            let off = 0.8542 * dz - 0.5199 * dx;
            let weight = ease(0., 42., along) * ease(265., 208., along) * ease(33., 15., off.abs());
            let grade = crate::generate::curve(
                &[
                    (0., 2818.),
                    (40., 2806.),
                    (112., 2777.),
                    (160., 2767.),
                    (215., 2750.),
                    (270., 2732.),
                ],
                along,
                false,
            );
            let h = &mut side.ground[z / 2 * n + x / 2];
            *h = lerp(f64::from(*h), grade + 0.003 * off * off, weight) as f32;
        }
    }
    west_rim(side);
    // The lower crossing is close to the second support. Restore its seat
    // after grading the nearby ski lane, without cutting across the lane.
    for z in (2540..2696).step_by(2) {
        for x in (1380..1500).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let dx = x as f64 - 1392.;
            let dz = z as f64 - 2704.;
            let along = (dx * 1248. - dz * 2352.) / 2662.594;
            let off = (dx * 2352. + dz * 1248.) / 2662.594;
            let seat = if along < 92.33 {
                2306. + along * 47.21 / 92.33
            } else {
                2353.21 + (along - 92.33) * (3734.35 - 2353.21) / (2573.75 - 92.33)
            };
            let weight = ease(21., 7., off.abs()) * ease(28., 46., along) * ease(171., 149., along);
            *h = lerp(f64::from(*h), seat, weight) as f32;
        }
    }
    for (cx, cz, y, axis, grade) in [
        (1256, 2744, 2306., (-712., -1680.), 18. / 85.),
        (3928, 3264, 2156., (752., -2536.), 19. / 56.),
        (544, 1064, 3174., (712., 1680.), -27. / 87.),
        (4680, 728, 3282., (-752., 2536.), -20. / 67.),
        (2652, 4844, 1642., (-1268., -2072.), 14.739 / 71.865),
        (2752, 4840, 1642., (1008., -1544.), 18.74 / 64.279),
        (1384, 2772, 2318., (1268., 2072.), -254. / 645.199),
        (3760, 3296, 2168., (-1008., 1544.), -128. / 443.909),
        (1392, 2704, 2306., (1248., -2352.), 47.21 / 92.33),
        (
            2640,
            352,
            3784.,
            (-1248., 2352.),
            -49.65 / (2662.594 - 2573.75),
        ),
        (3744, 3236, 2156., (-1004., -2886.), 30. / 63.78),
        (
            2740,
            350,
            3784.,
            (1004., 2886.),
            -51.055 / (3055.652 - 2968.41),
        ),
    ] {
        forecourt(side, cx, cz, y, axis, grade);
    }
    // A separate level patch for the wind hut and its doorway.
    for z in (1040..=1100).step_by(2) {
        for x in (500..=556).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let d = hypot(x as f64 - 527.427, z as f64 - 1071.024);
            *h = lerp(f64::from(*h), 3174., ease(23., 10., d)) as f32;
        }
    }
    east(side);
    // At each junction give the skier time to straighten before crossing
    // the next slope. Keep the lift pads out of the ends of the runs.
    for (x, z, y, dx, dz, grade, reach) in [
        (
            1328_usize, 2688_usize, 2310., -0.362, 0.932, -0.280, 288_usize,
        ),
        // Sugar Bush turns onto the fall line 32 m above East Dock,
        // leaving the run-out to the riders already on East Rim.
        (3840, 3200, 2162.4, 0.995, -0.1, 0.102, 240),
        (3840, 3232, 2160., 0.594, 0.805, -0.329, 160),
        (4696, 768, 3278., 0.422, 0.907, -0.467, 194),
    ] {
        let bound = reach + 36;
        for j in (z - bound..=z + bound).step_by(2) {
            for i in (x - bound..=x + bound).step_by(2) {
                let u = i as f64 - x as f64;
                let v = j as f64 - z as f64;
                let d = dx * u + dz * v;
                let off = dz * u - dx * v;
                let width = if x == 3840 {
                    lerp(3., 15., ease(5., 56., d))
                } else {
                    15.
                };
                let enter = if x == 1328 {
                    ease(16., 25., v)
                } else if z == 3200 {
                    ease(38., 76., u + (v - 32.) * 0.29)
                } else if x == 3840 {
                    ease(16., 40., v)
                } else {
                    ease(0., 16., d)
                };
                let weight = enter
                    * ease(reach as f64, reach as f64 - 65., d)
                    * ease(width + 20., width, off.abs());
                if weight > 0. {
                    let h = &mut side.ground[j / 2 * n + i / 2];
                    let rise = if x == 1328 {
                        grade * (d - 20.) - 1.35
                    } else {
                        grade * d
                    };
                    *h = lerp(f64::from(*h), y + rise + 0.002 * off * off, weight) as f32;
                }
            }
        }
    }
    icehouse(side);
    twins::fill(side);
    switchyard(side);
    link::connect(side);
    talus::pack(side);
    west::connect(side);
    bowline::shape(side);
    fall_line::shape(side);
}

// Keep a 24 m wide forecourt level under the building. Ease out across
// the approach on both sides. Under the rope the grade must join the
// surveyed straight line before the first crossing.
fn forecourt(
    side: &mut Mountainside,
    cx: usize,
    cz: usize,
    y: f64,
    (ax, az): (f64, f64),
    grade: f64,
) {
    let length = hypot(ax, az);
    let uphill = grade > 0.;
    let n = side.n();
    let radius = match cx {
        3744 => 206,
        1392 => 154,
        _ => 104,
    };
    for z in (cz - radius..=cz + radius).step_by(2) {
        for x in (cx - radius..=cx + radius).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let dx = x as f64 - cx as f64;
            let dz = z as f64 - cz as f64;
            let along = (dx * ax + dz * az) / length;
            let across = (dx * az - dz * ax).abs() / length;
            let run = (along - 6.).max(0.);
            let blend = match (cx, uphill) {
                // Both East Dock lines have a crossing just past the first mast.
                (3744 | 3928, _) => 24.,
                (_, true) => 32.,
                _ => 52.,
            };
            let slope = if run < blend {
                let f = run / blend;
                grade * f * f * ((2. * blend + 18.) - (blend + 12.) * f)
            } else {
                grade * along
            };
            let link = if uphill {
                (4. + 0.12 * along.max(0.)) * ease(13., 35., across)
            } else {
                -4. * ease(13., 52., across)
            };
            let mut rise = lerp(slope, link, ease(11., 46., across));
            // Leave the first mast on its seat and dip under the east shuttle.
            if cx == 2752 {
                rise -= 2.4 * ease(27., 47., along) * ease(26., 9., across);
            }
            let limit = if cx == 348 { 48. } else { 65. };
            let weight = ease(limit, 35., across) * ease(-66., -28., along) * ease(76., 42., along);
            let mut ground = lerp(f64::from(*h), y + rise, weight);
            if cx == 1392 {
                // The finish passes behind the boarding queue. Hold its gentle
                // fall until the skier is through the arch.
                let east = x as f64 - 1328.;
                let south = z as f64 - 2688.;
                let run = 0.853 * east - 0.522 * south;
                let offset = 0.522 * east + 0.853 * south;
                // Join the open slope above the crossing. Keep a shallow
                // trough through the change of pitch, so the last turn
                // brings a skier between the two finish posts.
                let lane =
                    ease(33., 16., offset.abs()) * ease(165., 124., run) * ease(-37., -8., run);
                // The right bank passes directly under the uphill cabin lane.
                let bank = lerp(0.004, 0.006, ease(94., 116., run))
                    * (1. - ease(4., 10., offset) * ease(148., 111., run))
                    * offset
                    * offset
                    * ease(10., 44., run);
                let floor = crate::generate::curve(
                    &[
                        (-37., 2306.5),
                        (0., 2310.),
                        (32., 2313.1),
                        (55., 2316.4),
                        (82., 2323.5),
                        (116., 2347.),
                        (144., 2361.),
                        (165., 2368.),
                        (182., 2371.),
                    ],
                    run,
                    false,
                );
                ground = lerp(ground, floor + bank, lane);
            }
            if cx == 3744 {
                // Keep the east approach descending through the lower crossing.
                let east = x as f64 - 3840.;
                let south = z as f64 - 3232.;
                let run = -0.899 * east - 0.438 * south;
                let offset = 0.438 * east - 0.899 * south;
                let lane =
                    ease(32., 12., offset.abs()) * ease(188., 151., run) * ease(-37., -8., run);
                let bank = 0.009 * offset * offset * ease(18., 55., run) * ease(122., 99., run);
                ground = lerp(
                    ground,
                    2160. + 0.20 * run + bank,
                    lane * ease(5., 18., across),
                );
            }
            *h = ground as f32;
        }
    }
}

// Hold the shared throat through the upper crossing. The long-radius
// turn on East Rim needs a single grade where three cuts peel apart.
fn east(side: &mut Mountainside) {
    use crate::generate::curve;
    let n = side.n();
    for z in (358..=860).step_by(2) {
        for x in (2656..=3040).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let (x, z) = (x as f64, z as f64);
            let along = (x - 2688.) * 0.857493 + (z - 384.) * 0.514496;
            let off = (z - 384.) * 0.857493 - (x - 2688.) * 0.514496;
            let weight = ease(0., 29., along) * ease(310., 267., along) * ease(28., 10., off.abs());
            let grade = 3780. - 0.5 * along + 0.005 * off * off;
            let mut y = lerp(f64::from(*h), grade, weight);
            // Sounding follows the inside of the rock rib under the lift.
            let line = curve(
                &[
                    (384., 2688.),
                    (456., 2720.),
                    (584., 2800.),
                    (720., 2824.),
                    (832., 2816.),
                ],
                z,
                false,
            );
            let fall = curve(
                &[
                    (384., 3780.),
                    (456., 3716.),
                    (584., 3622.),
                    (720., 3447.),
                    (832., 3280.),
                ],
                z,
                false,
            );
            let shift = x - line;
            let lane = ease(398., 433., z) * ease(854., 786., z) * ease(30., 16., shift.abs());
            y = lerp(y, fall + 0.006 * shift * shift, lane);
            *h = y as f32;
        }
    }
    // The two chutes share a roll before the fin. Hold a continuous
    // pitch through the overlap with the route out to the east ridge.
    for z in (380..=452).step_by(2) {
        for x in (2636..=2740).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let d = z as f64 - 384.;
            let x = x as f64 - 2688.;
            let off = x.abs() - d * 4. / 9.;
            let blend = ease(-4., 6., d) * ease(68., 39., d) * ease(19., 6., off.abs());
            let fall = curve(
                &[
                    (-6., 3784.),
                    (0., 3782.),
                    (16., 3771.),
                    (44., 3741.),
                    (72., 3716.),
                ],
                d,
                false,
            );
            *h = lerp(f64::from(*h), fall + 0.006 * off * off, blend) as f32;
        }
    }
    // As the three routes split, the ski line into Bowline bends south
    // across the end of the shared grade. Round the inside of that turn.
    for z in (520..=670).step_by(2) {
        for x in (2898..=3050).step_by(2) {
            let (dx, dz) = (x as f64 - 2928., z as f64 - 528.);
            let run = 0.5775 * dx + 0.8164 * dz;
            let off = 0.8164 * dx - 0.5775 * dz;
            let weight = ease(0., 33., dz) * ease(136., 92., dz) * ease(29., 13., off.abs());
            let grade = curve(
                &[(0., 3640.), (35., 3618.), (108., 3552.), (151., 3514.)],
                run,
                false,
            );
            let h = &mut side.ground[z / 2 * n + x / 2];
            *h = lerp(f64::from(*h), grade + 0.005 * off * off, weight) as f32;
        }
    }
    // A second roll below the steep pitch of Bowline. The snow banks
    // up to the west, on the right as the skier turns out of the chute.
    for z in (792..=1032).step_by(2) {
        for x in (3020..=3172).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let (x, z) = (x as f64, z as f64);
            let centre = curve(
                &[
                    (757., 3063.),
                    (860., 3065.),
                    (912., 3072.),
                    (963., 3095.),
                    (1032., 3139.),
                ],
                z,
                false,
            );
            let fall = curve(
                &[
                    (757., 3399.),
                    (816., 3317.),
                    (858., 3265.),
                    (882., 3237.),
                    (918., 3185.),
                    (963., 3157.),
                    (1032., 3115.),
                ],
                z,
                false,
            );
            let dx = x - centre;
            let bank = ease(853., 944., z) * ease(1032., 985., z) * ease(-7., -29., dx);
            let grade = fall + 0.005 * dx * dx + 14. * bank;
            let weight = ease(792., 831., z) * ease(1032., 982., z) * ease(33., 13., dx.abs());
            *h = lerp(f64::from(*h), grade, weight) as f32;
        }
    }
    // The lift ridge divides the two valleys here. Bowline bends east
    // of the second row of masts, far enough inland for a level crossfall.
    for z in (2220..=2730).step_by(2) {
        for x in (3480..=3730).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let (x, z) = (x as f64, z as f64);
            let centre = curve(
                &[
                    (2209., 3540.),
                    (2272., 3544.),
                    (2380., 3522.),
                    (2432., 3520.),
                    (2515., 3553.),
                    (2648., 3632.),
                    (2771., 3710.),
                ],
                z,
                false,
            );
            let fall = curve(
                &[
                    (2209., 2455.),
                    (2272., 2418.),
                    (2432., 2376.),
                    (2515., 2345.),
                    (2648., 2296.),
                    (2771., 2245.),
                ],
                z,
                false,
            );
            let dx = x - centre;
            let weight = ease(2220., 2260., z) * ease(2730., 2648., z) * ease(35., 14., dx.abs());
            *h = lerp(f64::from(*h), fall + 0.006 * dx * dx, weight) as f32;
        }
    }
}

// Carry the shelf grade over the rim before it steepens. Round the
// last few metres along the fall line, clear of the slab landing.
fn west_rim(side: &mut Mountainside) {
    const FIRST: usize = 1708;
    let n = side.n();
    for x in (2590..=2642).step_by(2) {
        let across = ease(2590., 2608., x as f64) * ease(2642., 2624., x as f64);
        for stride in [1, 2, 1] {
            let mut profile = [0_f32; 14];
            for (j, y) in profile.iter_mut().enumerate() {
                let z = FIRST + 2 * j;
                let k = z / 2 * n + x / 2;
                let mean = (f64::from(side.ground[k - stride * n])
                    + f64::from(side.ground[k + stride * n]))
                    * 0.5;
                let blend = across * ease(1708., 1716., z as f64) * ease(1734., 1724., z as f64);
                *y = lerp(f64::from(side.ground[k]), mean, 0.5 * blend) as f32;
            }
            for (j, y) in profile.into_iter().enumerate() {
                side.ground[(FIRST / 2 + j) * n + x / 2] = y;
            }
        }
    }
}

// Both shores arrive at the same arch. Guide them round onto a shared
// south-facing fan so a skier can choose either shuttle after the gate.
fn icehouse(side: &mut Mountainside) {
    let n = side.n();
    for z in (4670..=4850).step_by(2) {
        for x in (2410..=2970).step_by(2) {
            let h = &mut side.ground[z / 2 * n + x / 2];
            let dx = (x as f64 - 2688.).abs();
            let dz = z as f64 - 4768.;
            let edge = if x < 2688 {
                lerp(-34., 0., ease(43., 136., dx))
            } else {
                lerp(-36., 0., ease(51., 183., dx))
            };
            let feed = ease(11., 53., dx) * ease(25., 9., dz - edge);
            let fall = 1650. + 0.138 * (hypot(dx, 16.) - 16.) - 0.105 * dz
                + feed * (0.105 * (dz - edge) + 0.003 * (dz - edge).powi(2));
            let weight = ease(255., 187., dx) * ease(76., 25., (dz - edge).abs());
            let mut ground = lerp(f64::from(*h), fall, weight);
            // The shuttles climb over both outside banks. Let the apron
            // fall away from the turn before it meets each station pad.
            for (cx, cz, ux, uz) in [
                (2652., 4844., -0.522, -0.853),
                (2752., 4840., 0.547, -0.837),
            ] {
                let x = x as f64 - cx;
                let z = z as f64 - cz;
                let along = x * ux + z * uz;
                let across = (x * uz - z * ux).abs();
                let shoulder =
                    ease(25., 47., along) * ease(115., 76., along) * ease(24., 6., across);
                ground = lerp(ground, ground.min(1642. + 0.189 * along), shoulder);
            }
            *h = ground as f32;
        }
    }
}

// Fan out between the landings. Keep the middle of each approach on
// its own grade while filling the ditch between Sounding and the wall.
fn fork(side: &mut Mountainside) {
    let n = side.n();
    for z in (1360..=1648).step_by(2) {
        let row = z / 2 * n;
        let d = z as f64;
        let keel = f64::from(side.ground[row + 2656 / 2]);
        let sounding = f64::from(side.ground[row + 2720 / 2]);
        let join = ease(1360., 1436., d) * ease(1648., 1616., d);
        // Two setbacks open the mouths of the chutes onto the shelf.
        let first = ease(1410., 1488., d);
        let second = ease(1512., 1598., d);
        let east = 2774. + 38. * first + 42. * second;
        let west = 2584. - 24. * first - 48. * second;
        for x in (2460..=2936).step_by(2) {
            let h = &mut side.ground[row + x / 2];
            let u = x as f64;
            let grain = |s| noise(478, u / s, d / s);
            let floor = lerp(keel, sounding, ease(2666., 2702., u));
            let edge = (u - east).max(west - u);
            let target = if edge <= -12. {
                floor
            } else {
                let toe = (edge + 12.).max(0.);
                let spur = 5. * grain(16.) + 2. * grain(8.);
                let rubble = 0.012 * toe * toe;
                let rock = 3.2 * (edge + spur).max(0.);
                floor + rubble.max(rock)
            };
            let weight = join * ease(42., 10., edge);
            let old = f64::from(*h);
            let y = if !(2646. ..=2732.).contains(&u) {
                target.min(old.max(floor + 0.02 * edge.max(0.)))
            } else {
                target
            };
            *h = lerp(old, y, weight) as f32;
        }
    }
}

// The open chair climbs the west shoulder. Keep its seats on the same
// grade as the landings, with a level bench at each end. Its upper apron
// serves only the jump line, clear of the Crowbar drive and Pry.
fn switchyard(side: &mut Mountainside) {
    let Some(entry) = side
        .mountain
        .drops
        .iter()
        .find(|d| d.name == "Big Air")
        .and_then(|d| d.entry.as_ref())
    else {
        return;
    };
    let (n, m) = (side.n(), side.m());
    for z in (1008..=2208).step_by(2) {
        let d = z as f64 - 1100.;
        let weight = ease(-92., -38., d) * ease(1108., 1004., d);
        let floor = crate::generate::curve(&entry.profile, d, false);
        // Carry the bypass down each shoulder in one pitch, leaving
        // the cut faces of the three takeoffs above the skier.
        let flank = side
            .mountain
            .jumps()
            .iter()
            .filter(|jump| side.mountain.drops[jump.line].name == "Big Air")
            .find_map(|jump| {
                let t = d - jump.at as f64;
                if !(-90. ..130.).contains(&t) {
                    return None;
                }
                let lip = crate::generate::curve(&entry.profile, jump.at as f64, false);
                let grade = (lip - 4. - 0.13 * t).min(floor);
                let blend = ease(-84., -25., t) * ease(130., 70., t);
                Some((jump.width, lerp(floor, grade, blend)))
            });
        for x in (194..=492).step_by(2) {
            let y = &mut side.ground[z / 2 * n + x / 2];
            let u = x as f64;
            let mix = weight * ease(194., 314., u) * ease(396., 382., u);
            let berm = 1.6 * ease(356., 385., u) * ease(396., 378., u);
            *y = lerp(f64::from(*y), floor + berm, mix) as f32;
            if let Some((width, shoulder)) = flank {
                let across = (u - 436.).abs();
                let cut = ease(width, width + 8., across) * ease(56., 42., across);
                *y = lerp(f64::from(*y), shoulder, cut) as f32;
            }
            if z % 4 == 0
                && x % 4 == 0
                && (332..=396).contains(&x)
                && (x <= 364 || !(1200..2020).contains(&z))
            {
                side.mask[z / 4 * m + x / 4] |= CLEAR | CARVED;
            }
        }
    }
    forecourt(side, 348, 1100, 3114.0, (0., 1.), -0.71);
    forecourt(side, 348, 2070, 2717.0, (0., -1.), 0.09);
}

// A piste machine feathers loose snow into the packed apron, keeping
// the depth change gradual where it meets the natural snow.
pub(crate) fn blend_pack(m: usize, cover: &mut [(f32, f32)]) {
    for x in (2680..=2776).step_by(4) {
        for z in [1260, 1444] {
            let at = |row: usize| row / 4 * m + x / 4;
            let above = cover[at(z - 20)].0;
            let below = cover[at(z + 16)].0;
            for row in (z - 16..=z + 12).step_by(4) {
                let s = ease((z - 20) as f64, (z + 16) as f64, row as f64);
                let target = lerp(f64::from(above), f64::from(below), s);
                let share = ease(48., 32., (x as f64 - 2724.).abs());
                let depth = &mut cover[at(row)].0;
                *depth = lerp(f64::from(*depth), target, share) as f32;
            }
        }
    }
}

// Extend the dividing rib between the chutes and meet the natural
// eastern wall above its toe. Follow the actual grade of the lane.
fn chute_walls(side: &mut Mountainside) {
    let n = side.n();
    for z in (1152..=1540).step_by(2) {
        let row = z / 2 * n;
        let floor = f64::from(side.ground[row + 1360]);
        let along = z as f64;
        let weight = ease(1152., 1200., along) * ease(1540., 1450., along);
        let rib = 2683. + 3. * noise(681, along / 43., 1.);
        let rise = 10. + 4. * noise(358, along / 30., 3.);
        for x in (2672..=2808).step_by(2) {
            let at = x as f64;
            let (toe, blend) = if at < 2704. {
                let gain = rise * ease(2704., rib, at);
                (gain, ease(2672., rib, at))
            } else if at > 2752. {
                (0.011 * (at - 2752.).powi(2), ease(2808., 2792., at))
            } else {
                continue;
            };
            let h = &mut side.ground[row + x / 2];
            let old = f64::from(*h);
            let high = old.max(floor + toe);
            // The crest hides a drop onto Keel. Raise the snow at the
            // warning poles, rolling gently back towards Sounding.
            let lip = 1.4
                * ease(1170., 1210., along)
                * ease(1526., 1498., along)
                * ease(2678., 2688., at)
                * ease(2704., 2688., at);
            *h = (lerp(old, high, weight * blend) + lip) as f32;
        }
    }
}

// The wind rounds the crest towards Sounding. Keep the entire landing
// apron through x = 2678 fixed. Spread up to 8 m of displacement over
// 14 m so even the steepest part of the blend preserves sample order.
fn cornice(side: &mut Mountainside) {
    let n = side.n();
    for z in (1192..=1536).step_by(2) {
        let row = z / 2 * n;
        let along = z as f64;
        let extent = ease(1192., 1244., along) * ease(1536., 1468., along);
        let bend = extent
            * ((3. + 5.5 * noise(49, along / 31., 2.) + 2. * noise(45, along / 12., 4.))
                .clamp(-2., 8.));
        let cap = 0.65 + 0.6 * noise(138, along / 17., 7.);
        let section = &mut side.ground[row + 1333..=row + 1353];
        let old: [f32; 21] = (*section).try_into().unwrap();
        let crest = (6..=13).max_by(|&a, &b| old[a].total_cmp(&old[b])).unwrap();
        for (i, h) in section.iter_mut().enumerate().skip(7).take(13) {
            let across = (2 * i) as f64;
            let offset = bend * ease(12., 26., across) * ease(40., 26., across);
            let u = ((across - offset) * 0.5).clamp(0., 19.999);
            let j = u as usize;
            let y = lerp(f64::from(old[j]), f64::from(old[j + 1]), u - j as f64);
            let from_lip = 2. * (u - crest as f64);
            let roll = ease(-4., 0., from_lip) * ease(9., 0., from_lip);
            *h = (y + extent * cap * roll) as f32;
        }
    }
}
