use crate::{M, N, World, generate::GROOM, weights};
use firn_sim::{
    math::{TAU, atan2, cos, sin},
    snow::{ContactProfile, SnowColumn, SnowTuning, SurfaceKind},
    terrain::SiteParams,
    weather::{self, WeatherPreset},
};
const COUNT: usize = 8 * 8 * 4 * 3 * 2;
const SCALES: usize = 21;
const ROCK: u8 = 8;

#[derive(Default, Clone, Copy)]
struct Node {
    id: u16,
    scale: u8,
    flags: u8,
}
impl Node {
    fn key(self) -> usize {
        (self.id as usize * 2 + (self.flags & GROOM) as usize) * SCALES + self.scale as usize
    }
}
pub(crate) struct Snow {
    nodes: Vec<Node>,
    profiles: Vec<ContactProfile>,
    lookup: Vec<usize>,
    archetypes: usize,
}
impl Snow {
    pub fn bare() -> Self {
        Self {
            nodes: vec![Node::default(); M * M],
            profiles: vec![ContactProfile::from_column(
                &SnowColumn::default(),
                &SnowTuning::default(),
            )],
            lookup: vec![0],
            archetypes: 0,
        }
    }
    pub fn parts(&self, x: f64, z: f64) -> [(&ContactProfile, f64); 4] {
        weights(x, z, 4., M).map(|(k, w)| (&self.profiles[self.lookup[self.nodes[k].key()]], w))
    }
}
impl World {
    pub fn archetype_count(&self) -> usize {
        self.snow.archetypes
    }
    pub fn apply_conditions(&mut self, preset: &WeatherPreset, tuning: &SnowTuning) {
        let mut snow = Snow::bare();
        snow.lookup = vec![0; COUNT * 2 * SCALES];
        let (mut east, mut north) = (0., 0.);
        for h in &preset.hours {
            east += sin(h.wind_from) * h.wind;
            north += cos(h.wind_from) * h.wind;
        }
        let dir = ((atan2(east, north).rem_euclid(TAU) * 8. / TAU).round() as usize) % 8;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for &y in self.ground() {
            low = low.min(y);
            high = high.max(y)
        }
        let band = ((high - low) / 8.).max(0.01);
        let mut columns: Vec<Option<SnowColumn>> = vec![None; COUNT * 2];
        let mut relief = Vec::with_capacity(M * M);
        for (k, m) in self.land.iter().enumerate() {
            let elevation = self.side.ground[k / M * 2 * N + k % M * 2];
            let e = (((elevation - low) / band) as usize).min(7);
            let a = (m.aspect as f64 * 8. / TAU).round() as usize % 8;
            let slope = m.slope.to_degrees();
            let s = [15., 30., 45.].partition_point(|&v| slope >= v);
            let wind = m.exposure[dir] as f64 / 127.;
            let w = usize::from(wind > -0.32) + usize::from(wind > 0.32);
            let c = usize::from(m.tree_density > 0.32);
            let id = (((e * 8 + a) * 4 + s) * 3 + w) * 2 + c;
            let groom = self.side.mask[k] & GROOM;
            // Sixteenths keep a compact lookup while changing the actual
            // layer thicknesses (and thus the pressure tables) on thin snow.
            let fill = if groom != 0 {
                1.
            } else {
                1. + (m.curvature * 0.95).clamp(-0.25, 0.25)
            };
            let scale = (16. * fill * (1. - m.rock)).round() as u8;
            let node = Node {
                id: id as u16,
                scale,
                flags: if scale == 0 { ROCK } else { groom },
            };
            snow.nodes[k] = node;
            let key = node.key();
            if scale > 0 && snow.lookup[key] == 0 {
                if columns[2 * id].is_none() {
                    let site = SiteParams {
                        elevation: low as f64 + band as f64 * (e as f64 + 0.5),
                        aspect: a as f64 * TAU / 8.,
                        slope: [7.5_f64, 22.5, 37.5, 50.][s].to_radians(),
                        exposure: (w as f64 - 1.) * 0.7,
                        canopy: c as f64 * 0.7,
                    };
                    columns[2 * id] = Some(weather::build_column(preset, &site).0);
                    snow.archetypes += 1;
                }
                if groom != 0 && columns[2 * id + 1].is_none() {
                    columns[2 * id + 1] =
                        Some(weather::groom(columns[2 * id].as_ref().unwrap(), preset));
                }
                let mut pack = columns[2 * id + groom as usize].clone().unwrap();
                for layer in &mut pack.layers {
                    layer.mass *= scale as f64 / 16.;
                }
                snow.lookup[key] = snow.profiles.len();
                snow.profiles
                    .push(ContactProfile::from_column(&pack, tuning))
            }
            let p = &snow.profiles[snow.lookup[key]];
            let ripple = if p.depth <= 0. {
                0.
            } else if groom != 0 {
                0.00045
            } else {
                0.003
                    + (0.002 + 0.011 * p.surface.weight(SurfaceKind::WindPack))
                        * wind.max(0.) as f32
            };
            relief.push((p.depth as f32, ripple))
        }
        for (k, p) in self.grid.iter_mut().enumerate() {
            let mut depth = 0.;
            let mut amplitude = 0.;
            for (i, w) in weights((k % N * 2) as f64, (k / N * 2) as f64, 4., M) {
                depth += relief[i].0 * w as f32;
                amplitude += relief[i].1 * w as f32;
            }
            p.y = self.side.ground[k] + depth;
            p.amplitude = amplitude;
        }
        self.snow = snow;
        self.update_drops()
    }
}
