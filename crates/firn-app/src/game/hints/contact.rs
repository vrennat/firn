//! Feedback from the loaded edges. A ski in the air cannot contribute a
//! surface, even if its last solver report still has a name for one.
use firn_sim::{
    snapshot::{SkiSnap, SkierMode, Snapshot},
    snow::SurfaceKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Glide,
    Grip,
    Skid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Contact {
    pub surface: SurfaceKind,
    pub edge: Edge,
}

impl Contact {
    pub fn label(self) -> &'static str {
        match self.surface {
            SurfaceKind::Powder => "Powder",
            SurfaceKind::Groomed => "Groomed",
            SurfaceKind::WindPack => "Windpack",
            SurfaceKind::Ice => "Ice",
            SurfaceKind::Crust => "Crust",
            SurfaceKind::Wet => "Wet snow",
            SurfaceKind::Hoar => "Hoar",
            SurfaceKind::Rock => "Rock",
        }
    }

    fn read(skis: &[SkiSnap; 2], speed: f64) -> Option<Self> {
        let mut load = 0.;
        let mut slip = 0.;
        let mut angle = 0.;
        let mut used = 0.;
        let mut main: Option<&SkiSnap> = None;
        for ski in skis.iter().filter(|s| s.attached && s.load > 1.) {
            if main.is_none_or(|m| ski.load > m.load) {
                main = Some(ski);
            }
            load += ski.load;
            slip += ski.load * ski.slip_speed.abs();
            used += ski.load * ski.grip_used;
            angle += ski.load * ski.edge_angle.abs();
        }
        let surface = main?.surface;
        // Grip used is a force ratio. A lightly loaded ski on ice can
        // still skid. Require real sideways motion before calling a skid.
        let edge = if speed < 2. || surface == SurfaceKind::Rock {
            Edge::Glide
        } else if slip / load > (speed * 0.08).max(1.2) {
            Edge::Skid
        } else if angle / load > 0.20
            && (0.10..0.995).contains(&(used / load))
            && slip / load < (speed * 0.065).max(0.8)
        {
            Edge::Grip
        } else {
            Edge::Glide
        };
        Some(Self { surface, edge })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Underfoot {
    pub shown: Option<Contact>,
    material: Change<SurfaceKind>,
    edge: Change<Edge>,
}

/// A change of edging must not restart the clock for a new surface.
#[derive(Clone, Copy, Debug)]
struct Change<T> {
    next: Option<T>,
    elapsed: f32,
}

impl<T> Default for Change<T> {
    fn default() -> Self {
        Self {
            next: None,
            elapsed: 0.,
        }
    }
}

impl<T: Copy + Eq> Change<T> {
    fn settled(&mut self, value: Option<T>, dt: f32) -> bool {
        if value != self.next {
            self.next = value;
            self.elapsed = 0.;
        }
        self.elapsed += dt;
        self.elapsed >= 0.090
    }
}

impl Underfoot {
    pub(super) fn step(&mut self, snap: &Snapshot, rail: bool, dt: f32) {
        if rail || snap.mode != SkierMode::Skiing {
            *self = Self::default();
            return;
        }
        self.sample(Contact::read(&snap.skis, snap.velocity.length()), dt);
    }

    fn sample(&mut self, next: Option<Contact>, dt: f32) {
        // Draw the first contact immediately. On choppy snow a single
        // unloaded frame or change of outside foot shouldn't flash text.
        let material = self.material.settled(next.map(|c| c.surface), dt);
        let edge = self.edge.settled(next.map(|c| c.edge), dt);
        match (&mut self.shown, next) {
            (Some(now), Some(n)) => {
                if material {
                    now.surface = n.surface;
                }
                if edge {
                    now.edge = n.edge;
                }
            }
            (None, _) => self.shown = next,
            (_, None) if material => self.shown = None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn contact(load: f64, surface: SurfaceKind, slip: f64) -> SkiSnap {
        SkiSnap {
            attached: true,
            load,
            edge_angle: 0.5,
            slip_speed: slip,
            grip_used: 0.65,
            surface,
            ..Default::default()
        }
    }

    #[test]
    fn the_loaded_foot_owns_the_surface_and_sideways_motion_is_unsigned() {
        let strong = contact(700., SurfaceKind::Groomed, -0.5);
        let mut other = contact(12., SurfaceKind::Powder, 7.);
        for pair in [[strong, other], [other, strong]] {
            let at = Contact::read(&pair, 18.).unwrap();
            assert_eq!((at.label(), at.edge), ("Groomed", Edge::Grip));
        }
        other.load = 1100.;
        assert_eq!(
            Contact::read(&[strong, other], 18.).unwrap().edge,
            Edge::Skid
        );
        other.attached = false;
        assert_eq!(Contact::read(&[other, other], 18.), None);
        assert_eq!(
            Contact::read(&[other, strong], 0.).unwrap().edge,
            Edge::Glide
        );
    }

    #[test]
    fn crossing_a_seam_does_not_flash_another_surface() {
        let edge = Edge::Grip;
        let ice = Some(Contact {
            surface: SurfaceKind::Ice,
            edge,
        });
        let groomed = Some(Contact {
            surface: SurfaceKind::Groomed,
            edge,
        });
        for hz in [30, 60, 120, 240] {
            let mut readout = Underfoot::default();
            let dt = 1. / hz as f32;
            readout.sample(ice, dt);
            for _ in 0..hz {
                readout.sample(groomed, dt);
                readout.sample(None, dt);
                readout.sample(ice, dt);
                assert_eq!(readout.shown, ice);
            }
            for _ in 0..hz / 10 {
                readout.sample(groomed, dt);
            }
            assert_eq!(readout.shown, groomed);
            for i in 0..hz / 10 {
                let edge = if i % 2 == 0 { Edge::Skid } else { Edge::Grip };
                readout.sample(
                    Some(Contact {
                        surface: SurfaceKind::Ice,
                        edge,
                    }),
                    dt,
                );
            }
            assert_eq!(readout.shown, ice);
        }
    }
}
