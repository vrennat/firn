//! A restart belongs to the line the skier picked, even after a traverse to
//! another piste. A map preview never changes that selection.
use super::{HOME, Spawn, UserSettings, saved_place};

/// All seventeen front runs kept their numbers and moved together. Only
/// saved pins move. Input recordings still need the original terrain.
const FRONT_RUNS: usize = 17;

fn on_expanded_front(mut pin: Spawn) -> Option<Spawn> {
    if !(0.0..=3328.).contains(&pin.x) || !(0.0..=3328.).contains(&pin.z) {
        return None;
    }
    pin.x += 1024.;
    pin.z += 2048.;
    Some(pin)
}

impl UserSettings {
    pub fn run_pin(&self, place: &str) -> Option<Spawn> {
        if let Some(pin) = self.pins.get(&self.run_key(saved_place(place))) {
            return Some(*pin);
        }
        if place == HOME
            && self.drop_index < FRONT_RUNS
            && let Some(pin) = self.pins.get(&self.run_key(place))
        {
            return on_expanded_front(*pin);
        }
        self.old_pin(place)
    }

    pub fn set_run_pin(&mut self, place: &str, pin: Option<Spawn>) {
        // Only replace an old pin when its owner actually edits or clears it.
        if self.old_pin(place).is_some() {
            self.pins.remove(place);
        }
        if place == HOME && self.drop_index < FRONT_RUNS {
            self.pins.remove(&self.run_key(place));
        }
        let key = self.run_key(saved_place(place));
        if let Some(pin) = pin {
            self.pins.insert(key, pin);
        } else {
            self.pins.remove(&key);
        }
    }

    fn run_key(&self, place: &str) -> String {
        format!("{place}/{}", self.drop_index)
    }

    /// Older pins have no start ID. Use the nearest marked line, breaking
    /// ties in map order so changing the selected run cannot move the pin.
    fn old_pin(&self, place: &str) -> Option<Spawn> {
        let mut pin = *self.pins.get(place)?;
        let Some(mountain) = firn_world::mountain(place) else {
            return Some(pin);
        };
        let mut drops = mountain.drops.as_slice();
        if place == HOME {
            pin = on_expanded_front(pin)?;
            drops = &drops[..FRONT_RUNS];
        }
        let nearest = drops
            .iter()
            .enumerate()
            .map(|(index, drop)| {
                let distance = std::iter::once(drop.at)
                    .chain(mountain.route(index))
                    .map(|(x, z)| (x - pin.x).powi(2) + (z - pin.z).powi(2))
                    .fold(f64::INFINITY, f64::min);
                (index, distance)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        (nearest.0 == self.drop_index).then_some(pin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alderhorn_line_pins_move_once_and_stay_on_the_chosen_line() {
        let mut settings = UserSettings::default();
        // The player traversed to Pendulum from another start.
        let pin = Spawn {
            x: 1405.53,
            z: 2049.66,
            heading: glam::DVec3::Z,
            speed: 0.,
        };
        let key = "alderhorn/8";
        settings.pins.insert(key.into(), pin);
        settings.drop_index = 10;
        assert_eq!(settings.run_pin(HOME), None);
        settings.drop_index = 8;
        let moved = Spawn {
            x: pin.x + 1024.,
            z: pin.z + 2048.,
            ..pin
        };
        assert_eq!(settings.run_pin(HOME), Some(moved));
        assert_eq!(settings.pins[key], pin);
        settings.set_run_pin(HOME, Some(moved));
        let mut again = UserSettings::from_ron_recover(&settings.to_ron().unwrap());
        assert_eq!(again.run_pin(HOME), Some(moved));
        again.set_run_pin(HOME, None);
        assert_eq!(again.run_pin(HOME), None);
        // A new pin inside the old bounds is already in current coordinates.
        again.drop_index = 17;
        again.set_run_pin(HOME, Some(pin));
        assert_eq!(again.run_pin(HOME), Some(pin));
    }
}
