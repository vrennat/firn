//! A restart belongs to the line the skier picked, even after a traverse to
//! another piste. A map preview never changes that selection.
use super::{Spawn, UserSettings};

impl UserSettings {
    pub fn run_pin(&self, place: &str) -> Option<Spawn> {
        let key = self.run_key(place);
        self.pins.get(&key).copied().or_else(|| self.old_pin(place))
    }

    pub fn set_run_pin(&mut self, place: &str, pin: Option<Spawn>) {
        // Only replace an old pin when its owner actually edits or clears it.
        if self.old_pin(place).is_some() {
            self.pins.remove(place);
        }
        let key = self.run_key(place);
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
        let pin = *self.pins.get(place)?;
        let Some(mountain) = firn_world::mountain(place) else {
            return Some(pin);
        };
        let nearest = mountain
            .drops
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
