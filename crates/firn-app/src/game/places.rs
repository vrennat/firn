//! What the menus show of every mountain and park, loaded or not.

use super::*;
use crate::ui::relief::Relief;
use firn_sim::{
    snow::SurfaceKind,
    test_hill::{LANES, LENGTH, TestHill},
};
use firn_world::{
    Cover, Kind, Miniature,
    scenery::{LiftKind, Model as PropModel, Spot},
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

/// Lift cable shown on the tabletop relief.
#[derive(Clone, Debug)]
pub struct MapLift {
    pub gondola: bool,
    pub from: DVec2,
    pub to: DVec2,
    pub towers: usize,
    pub height: f64,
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
    pub credit: String,
    pub kind: &'static str,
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
    /// Lifts standing on this mountain.
    pub lifts: Vec<MapLift>,
    /// Refuges, churches, huts and summit beacons.
    pub landmarks: Vec<MapLandmark>,
    /// What to call the lines.
    pub lines_are: &'static str,
    /// None until `cargo xtask world ID` has made its miniature.
    pub relief: Option<Arc<Relief>>,
}

/// Every mountain and park, and the Test Hill at the end.
pub fn places() -> &'static [Place] {
    static ALL: LazyLock<Vec<Place>> = LazyLock::new(|| {
        let hill = std::iter::once_with(Place::test_hill);
        mountains()
            .iter()
            .map(|m| Place::new(m))
            .chain(hill)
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
            let start = m.drops[i].at;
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
                } else if m.kind == Kind::Park || m.drops[i].freestyle {
                    LineKind::Park
                } else if m.drops[i].is_groomed() {
                    LineKind::Groomed
                } else {
                    LineKind::Freeride
                }
            })
            .collect();
        let lifts = m
            .scenery
            .lifts
            .iter()
            .map(|l| MapLift {
                gondola: l.kind == LiftKind::Gondola,
                from: DVec2::from(l.from),
                to: DVec2::from(l.to),
                towers: l.towers,
                height: l.height,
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
                    PropModel::Mast | PropModel::Bell | PropModel::Cross => false,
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
            credit: m.credit.clone(),
            kind: match m.kind {
                Kind::Mountain => "MOUNTAIN",
                Kind::Park => "PARK",
            },
            size: DVec2::splat(m.size as f64),
            heights: m.heights,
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
            lifts,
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
            credit: String::new(),
            kind: "PRACTICE",
            size,
            heights: (hill.height(20., LENGTH), hill.height(20., b.min_z)),
            relief: Some(Arc::new(Relief::new(ground, front(&lines)))),
            lips: Vec::new(),
            lines,
            line_kinds,
            lifts: Vec::new(),
            landmarks: Vec::new(),
            lines_are: "Lanes",
        }
    }
}
