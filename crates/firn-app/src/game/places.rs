//! What the menus show of every mountain and park, loaded or not.

use super::*;
use crate::ui::relief::Relief;
use firn_sim::{
    snow::SurfaceKind,
    test_hill::{LANES, LENGTH, TestHill},
};
use firn_world::{Cover, Kind, Miniature};
use std::sync::LazyLock;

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
    /// What to call the lines.
    pub lines_are: &'static str,
    /// None until `cargo xtask world ID` has made its miniature.
    pub relief: Option<Relief>,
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

impl Place {
    pub fn new(m: &Mountain) -> Self {
        // Corners enough for a curve.
        let line = |i: usize| {
            let start = m.drops[i].at;
            let way = m.route(i).step_by(20).chain(m.route(i).last());
            std::iter::once(start).chain(way).map(DVec2::from).collect()
        };
        let lines: Vec<(_, Vec<_>)> = (0..m.drops.len())
            .map(|i| (m.drops[i].name.clone(), line(i)))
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
            relief: m.miniature().map(|g| Relief::new(g, front(&lines))),
            lines,
            lines_are: "DROPS",
        }
    }

    fn test_hill() -> Self {
        let hill = TestHill::default();
        let b = hill.bounds();
        let step = 5.;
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
        let info = &fallback_drop_infos(None)[0];
        Self {
            id: TEST_HILL.into(),
            name: info.name.clone(),
            about: "Every kind of snow side by side, to try out skis and turns.".into(),
            credit: String::new(),
            kind: "PRACTICE",
            size,
            heights: (hill.height(20., LENGTH), hill.height(20., b.min_z)),
            relief: Some(Relief::new(ground, front(&lines))),
            lines,
            lines_are: "LANES",
        }
    }
}
