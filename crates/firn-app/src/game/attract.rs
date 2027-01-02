//! The title skier uses ordinary inputs. Aim through the next bend of the
//! chosen run so a skier in a long menu session stays on the trail.
use super::*;
use firn_sim::pilot::{Pilot, Plan};

pub(super) struct AttractPilot {
    route: Vec<DVec2>,
    pilot: Pilot,
    held: InputFrame,
    next: u64,
    fell: Option<u64>,
}

impl Default for AttractPilot {
    fn default() -> Self {
        Self {
            route: Vec::new(),
            pilot: Pilot::new(Plan::Glide, 2),
            held: InputFrame::default(),
            next: 0,
            fell: None,
        }
    }
}

impl AttractPilot {
    pub(super) fn input(&mut self, ride: &Ride, drop: usize) -> InputFrame {
        let Some(sim) = ride.sim() else {
            return InputFrame::default();
        };
        let s = sim.snapshot();
        // Decide at 50 Hz on the simulation clock, even during slow frames.
        if s.tick < self.next {
            return self.held;
        }
        self.next = s.tick + 20;
        if s.mode == SkierMode::Crashed {
            let down = s.tick - *self.fell.get_or_insert(s.tick);
            let press = match down {
                10_000.. => Buttons::RESTART,
                1500..1700 => Buttons::POLE_PUSH,
                _ => Buttons::default(),
            };
            self.held = InputFrame::from_axes(0., 0., 0., 0., press);
            return self.held;
        }
        self.fell = None;
        if self.route.is_empty()
            && let Some(world) = ride.hill.world()
            && drop < world.mountain().drops.len()
        {
            self.route = world.mountain().route(drop).map(DVec2::from).collect();
        }

        let p = DVec2::new(s.com.x, s.com.z);
        let nearest = self
            .route
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.distance_squared(p).total_cmp(&b.distance_squared(p)));
        // Mountain routes have one sample per metre. Test hills have no route.
        self.pilot.plan = if let Some((i, _)) = nearest {
            let aim = self.route[(i + 26).min(self.route.len() - 1)];
            Plan::Reach {
                x: aim.x,
                z: aim.y,
                speed: 14.,
            }
        } else {
            Plan::Links {
                stick: 0.42,
                across: 0.4,
            }
        };
        let stick = self.pilot.drive(sim, &*ride.hill);
        self.held = if s.velocity.length() < 5. {
            InputFrame::from_axes(stick.steer(), 0., 0.7, 0., Buttons::default())
        } else {
            // Reach swaps edges in a single decision. Roll the demo rider
            // across the skis over several 20 ms decisions instead, leaving
            // some grip in reserve while braking through the next arc.
            let steer = self.held.steer();
            let brake = self.held.slow();
            InputFrame::from_axes(
                steer + 0.18 * (0.83 * stick.steer() - steer),
                stick.stance(),
                stick.go(),
                brake + 0.12 * (stick.slow() - brake),
                stick.buttons,
            )
        };
        self.held
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn top_to_town_demo_stays_on_the_run_at_different_frame_rates() {
        let mut settings = UserSettings::default();
        settings.choose_place(firn_world::HOME);
        settings.run.drop_index = settings
            .mountain()
            .unwrap()
            .drops
            .iter()
            .position(|d| d.name == "Top to Town")
            .unwrap();
        settings.ski = SkiPreset::Powder;
        settings.run.weather_index = weather_presets()
            .iter()
            .position(|w| w.name == "Valley cloud")
            .unwrap();
        let mut ends = Vec::new();
        for hz in [60, 120] {
            let mut game = GameSession::new_sync(settings.clone(), true).unwrap();
            let start = game.ride.spawn();
            let mut previous = 0.;
            let mut turns = 0;
            // The old demo repeatedly ran into the same obstacle by the twelfth second.
            for _ in 0..hz * 22 {
                game.step_frame(
                    1. / f64::from(hz),
                    InputFrame::default(),
                    DVec2::ZERO,
                    MenuActions::default(),
                );
                assert_ne!(game.last_snapshot.mode, SkierMode::Crashed);
                let steer = game.attract.held.steer();
                if game.last_snapshot.velocity.length() >= 6. {
                    assert!((steer - previous).abs() < 0.34);
                    if steer * previous < 0. {
                        turns += 1;
                    }
                }
                previous = steer;
            }
            assert!(turns >= 2);
            assert!(game.last_snapshot.com.z > start.z + 190.);
            assert_eq!(game.ride.spawn(), start);
            ends.push(game.last_snapshot.com);
        }
        assert!(ends[0].distance(ends[1]) < 0.02);
    }
}
