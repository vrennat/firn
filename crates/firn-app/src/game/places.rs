//! What the menus show of the mountain and the Test Hill, loaded or not.

use super::*;
use crate::ui::relief::Relief;
use firn_sim::{
    snow::SurfaceKind,
    test_hill::{LANES, LENGTH, TestHill},
};
use firn_world::{
    Cover, Miniature,
    scenery::{Model as PropModel, Spot},
};
use std::sync::{Arc, LazyLock};

/// Visual role of a marked route on the tabletop map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Freeride,
    Groomed,
    Race,
    Park,
}

/// Notable alpine landmark pin on the tabletop relief.
#[derive(Clone, Copy, Debug)]
pub struct MapLandmark {
    pub at: DVec2,
    pub shelter: bool,
}

/// One entry of the list of places.
pub struct Place {
    pub id: String,
    pub name: String,
    /// One line about its character.
    pub about: String,
    /// Width and length of the map, m.
    pub size: DVec2,
    /// Lowest and highest ground, m.
    pub heights: (f64, f64),
    /// Name and course of each line, as (x, z).
    pub lines: Vec<(String, Vec<DVec2>)>,
    /// Style of each line in `lines`.
    pub line_kinds: Vec<LineKind>,
    /// Across each built jump at its lip. Projected only when zoomed in.
    pub lips: Vec<[DVec2; 2]>,
    /// Whether the key explains the mark of a lift.
    pub lift_key: bool,
    /// Refuges, churches, huts and summit beacons.
    pub landmarks: Vec<MapLandmark>,
    /// What to call the lines.
    pub lines_are: &'static str,
    /// None until `cargo xtask world` has made its miniature.
    pub relief: Option<Arc<Relief>>,
    pub(crate) chart: std::sync::OnceLock<crate::ui::screens::Charts>,
}

/// The home mountain, other ski areas and finally the Test Hill.
pub fn places() -> &'static [Place] {
    static ALL: LazyLock<Vec<Place>> = LazyLock::new(|| {
        std::iter::once(home())
            .chain(firn_world::other_mountains())
            .map(|m| Place::new(m))
            .chain([Place::test_hill()])
            .collect()
    });
    &ALL
}

/// Where the lines lead.
fn front(lines: &[(String, Vec<DVec2>)]) -> DVec2 {
    let ends = lines.iter().map(|(_, l)| l[l.len() - 1] - l[0]);
    ends.map(DVec2::normalize_or_zero)
        .sum::<DVec2>()
        .normalize_or(DVec2::Y)
}

fn spot_xz(m: &Mountain, spot: Spot) -> Option<DVec2> {
    match spot {
        Spot::At(x, z) => Some(DVec2::new(x, z)),
        Spot::By(line, at, side) => {
            if line >= m.drops.len() {
                return None;
            }
            let from = at.saturating_sub(16);
            let part: Vec<_> = m.route(line).skip(from).take(33).collect();
            if part.len() < 2 {
                return None;
            }
            let idx = (at - from).min(part.len() - 1);
            let (a, b) = (part[0], part[part.len() - 1]);
            let (x, z) = part[idx];
            let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
            let (dx, dz) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
            Some(DVec2::new(x + dz * side, z - dx * side))
        }
    }
}

impl Place {
    pub fn new(m: &Mountain) -> Self {
        // Fine enough (~12 m) to hug ridges and bowls cleanly in 3D perspective.
        let line = |i: usize| {
            let drop = &m.drops[i];
            let start = drop.at;
            if m.id == "horseshoe" {
                // Anchor the sampling at each bend so shared approaches
                // and exits coincide even when their routes differ in length.
                let mut points = vec![DVec2::from(start)];
                for &end in &drop.line {
                    let a = *points.last().unwrap();
                    let b = DVec2::from(end);
                    let steps = (a.distance(b) / 12.).ceil() as usize;
                    points.extend((1..steps).map(|k| a.lerp(b, k as f64 / steps as f64)));
                    points.push(b);
                }
                return points;
            }
            let way = m.route(i).step_by(12).chain(m.route(i).last());
            std::iter::once(start).chain(way).map(DVec2::from).collect()
        };
        let lines: Vec<(_, Vec<_>)> = (0..m.drops.len())
            .map(|i| (m.drops[i].name.clone(), line(i)))
            .collect();
        let line_kinds = (0..m.drops.len())
            .map(|i| {
                if m.courses.iter().any(|c| c.plan.drop == i) {
                    LineKind::Race
                } else if m.drops[i].freestyle {
                    LineKind::Park
                } else if m.drops[i].is_groomed() {
                    LineKind::Groomed
                } else {
                    LineKind::Freeride
                }
            })
            .collect();
        let landmarks = m
            .scenery
            .places
            .iter()
            .filter_map(|p| {
                let shelter = match p.what {
                    PropModel::Refuge | PropModel::Church | PropModel::Hut | PropModel::RimeHut => {
                        true
                    }
                    PropModel::Mast | PropModel::Cross => false,
                    _ => return None,
                };
                Some(MapLandmark {
                    at: spot_xz(m, p.at)?,
                    shelter,
                })
            })
            .collect();
        Self {
            id: m.id.clone(),
            name: m.name.clone(),
            about: m.about.clone(),
            size: DVec2::splat(m.size as f64),
            heights: m.heights,
            chart: Default::default(),
            relief: m
                .miniature()
                .map(|g| Arc::new(Relief::new(g, front(&lines)))),
            lips: m
                .jumps()
                .iter()
                .map(|j| {
                    let (at, (dx, dz)) = m.lip(j);
                    let half = DVec2::new(dz, -dx) * j.width;
                    [DVec2::from(at) - half, DVec2::from(at) + half]
                })
                .collect(),
            lines,
            line_kinds,
            lift_key: !m.scenery.lifts.is_empty(),
            landmarks,
            lines_are: "Runs",
        }
    }

    fn test_hill() -> Self {
        let hill = TestHill::default();
        let b = hill.bounds();
        let step = 4.;
        let size = DVec2::new(b.max_x - b.min_x, LENGTH);
        let (across, rows) = ((size.x / step) as usize + 1, (size.y / step) as usize + 1);
        let at = |k: usize| {
            let (x, z) = ((k % across) as f64, (k / across) as f64);
            (b.min_x + x * step, b.min_z + z * step)
        };
        let posts = || (0..across * rows).map(at);
        let ground = Miniature {
            across,
            step,
            heights: posts().map(|(x, z)| hill.height(x, z) as f32).collect(),
            cover: posts()
                .map(|(x, z)| Cover {
                    groomed: hill.appearance(x, z).weight(SurfaceKind::Groomed),
                    ..Default::default()
                })
                .collect(),
        };
        let lines: Vec<_> = (LANES.iter())
            .map(|lane| {
                let x = lane.centre() - b.min_x;
                let way = (0..=20).map(|i| DVec2::new(x, 20. + f64::from(i) * 25.));
                (format!("{lane:?}"), way.collect())
            })
            .collect();
        let line_kinds = LANES
            .iter()
            .map(|lane| {
                if *lane == firn_sim::test_hill::Lane::Groomed {
                    LineKind::Groomed
                } else {
                    LineKind::Freeride
                }
            })
            .collect();
        let info = &fallback_drop_infos(None)[0];
        Self {
            id: TEST_HILL.into(),
            name: info.name.clone(),
            about: "Every kind of snow side by side, to try out skis and turns.".into(),
            size,
            heights: (hill.height(20., LENGTH), hill.height(20., b.min_z)),
            chart: Default::default(),
            relief: Some(Arc::new(Relief::new(ground, front(&lines)))),
            lips: Vec::new(),
            lines,
            line_kinds,
            lift_key: false,
            landmarks: Vec::new(),
            lines_are: "Lanes",
        }
    }
}

#[test]
fn horseshoe_keeps_each_bend_on_the_shared_west_exit() {
    let mountain = firn_world::mountain("horseshoe").unwrap();
    let place = Place::new(mountain);
    let exit = &place.lines[2].1[1..];
    for &bend in &mountain.drops[2].line {
        assert!(exit.contains(&DVec2::from(bend)));
    }
    assert!(place.lines[0].1.ends_with(exit));
    let east = &place.lines[1].1;
    let fork = east.iter().position(|&p| p == exit[0]).unwrap();
    assert!(east[fork + 1].x > exit[0].x);
    assert_eq!(east.last(), Some(&DVec2::from(mountain.stations[1].at)));
}
