//! A restart belongs to the line the skier picked, even after a traverse to
//! another piste. A map preview never changes that selection.
use super::{HOME, Spawn, UserSettings};
use std::collections::BTreeMap;

/// The pins of Alderhorn are saved under this name. Under [`HOME`] itself a
/// file from release 0.1.0 has them in other coordinates, see [`convert`].
const HOME_PINS: &str = "alderhorn-5376";

fn key(place: &str, line: usize) -> String {
    let place = if place == HOME { HOME_PINS } else { place };
    format!("{place}/{line}")
}

impl UserSettings {
    pub fn run_pin(&self, place: &str) -> Option<Spawn> {
        self.run.pins.get(&key(place, self.run.drop_index)).copied()
    }

    pub fn set_run_pin(&mut self, place: &str, pin: Option<Spawn>) {
        let key = key(place, self.run.drop_index);
        if let Some(pin) = pin {
            self.run.pins.insert(key, pin);
        } else {
            self.run.pins.remove(&key);
        }
    }
}

/// Brings the pins of a file from release 0.1.0 into the present shape, once, as
/// it is loaded. There Alderhorn was smaller, with its corner elsewhere and only
/// the first seventeen of its lines, and a pin could be saved for a whole place
/// instead of a line. A pin in the present shape wins over one that is converted.
/// Pins of places that do not exist go.
pub(super) fn convert(pins: &mut BTreeMap<String, Spawn>) {
    const LINES: usize = 17;
    const SIZE: f64 = 3328.;
    const CORNER: (f64, f64) = (1024., 2048.);

    let from_0_1_0: Vec<_> = pins
        .extract_if(.., |key, _| {
            !key.contains('/') || key.strip_prefix(HOME).is_some_and(|k| k.starts_with('/'))
        })
        .collect();
    // A pin of a line comes before one that has to be given a line.
    let (whole, lines): (Vec<_>, Vec<_>) =
        (from_0_1_0.into_iter()).partition(|p| !p.0.contains('/'));
    for (old, mut pin) in lines.into_iter().chain(whole) {
        let (place, line) = match old.split_once('/') {
            Some((place, line)) => (place, line.parse().ok()),
            None => (old.as_str(), None),
        };
        if place == HOME {
            if !(0.0..=SIZE).contains(&pin.x) || !(0.0..=SIZE).contains(&pin.z) {
                continue;
            }
            pin.x += CORNER.0;
            pin.z += CORNER.1;
        }
        let Some(line) = line.or_else(|| nearest_line(place, &pin, LINES)) else {
            continue;
        };
        if place != HOME || line < LINES {
            pins.entry(key(place, line)).or_insert(pin);
        }
    }
    pins.retain(|key, _| {
        (key.split_once('/')).is_some_and(|(place, _)| {
            [HOME_PINS, super::TEST_HILL].contains(&place)
                || firn_world::other_mountains().iter().any(|m| m.id == place)
        })
    });
}

/// The line of a place that passes closest to a pin, of several the first.
fn nearest_line(place: &str, pin: &Spawn, lines: usize) -> Option<usize> {
    if place == super::TEST_HILL {
        return Some(0);
    }
    let mountain = firn_world::mountain(place)?;
    let distance = |line: usize| {
        std::iter::once(mountain.drops[line].at)
            .chain(mountain.route(line))
            .map(|(x, z)| (x - pin.x).powi(2) + (z - pin.z).powi(2))
            .fold(f64::INFINITY, f64::min)
    };
    (0..mountain.drops.len().min(lines)).min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, z: f64) -> Spawn {
        Spawn {
            x,
            z,
            heading: glam::DVec3::Z,
            speed: 0.,
        }
    }

    /// Loads a file with these pins in it.
    fn load(pins: &[(&str, Spawn)]) -> UserSettings {
        let pins: BTreeMap<_, _> = pins.iter().copied().collect();
        let text = format!(
            "(place: \"alderhorn\", pins: {})",
            ron::to_string(&pins).unwrap()
        );
        UserSettings::from_ron_recover(&text)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn horseshoe_remembers_its_own_drop_and_pin_across_visits() {
        let mut settings = UserSettings::default();
        settings.run.drop_index = 12;
        settings.set_run_pin(HOME, Some(at(1405., 2050.)));
        settings.choose_place("horseshoe");
        assert_eq!(settings.run.drop_index, 0);
        settings.run.drop_index = 2;
        settings.set_run_pin("horseshoe", Some(at(2688., 1584.)));
        let mut again = UserSettings::from_ron_recover(&settings.to_ron().unwrap());
        assert_eq!(again.run.place, "horseshoe");
        again.choose_place(HOME);
        assert_eq!(again.run.drop_index, 12);
        assert_eq!(again.run_pin(HOME), Some(at(1405., 2050.)));
        again.choose_place("horseshoe");
        assert_eq!(again.run.drop_index, 2);
        assert_eq!(again.run_pin("horseshoe"), Some(at(2688., 1584.)));
    }

    #[test]
    fn a_pin_belongs_to_the_line_it_was_set_on() {
        let mut settings = UserSettings::default();
        settings.run.drop_index = 17;
        settings.set_run_pin(HOME, Some(at(1405.5, 2049.6)));
        let mut again = UserSettings::from_ron_recover(&settings.to_ron().unwrap());
        assert_eq!(again.run_pin(HOME), Some(at(1405.5, 2049.6)));
        again.run.drop_index = 8;
        assert_eq!(again.run_pin(HOME), None);
        again.run.drop_index = 17;
        again.set_run_pin(HOME, None);
        assert_eq!(again.run_pin(HOME), None);
        assert!(again.run.pins.is_empty());
    }

    #[test]
    fn pins_of_alderhorn_from_0_1_0_move_with_the_mountain() {
        // The player traversed to Pendulum from another start.
        let mut settings = load(&[("alderhorn/8", at(1405.5, 2049.5)), ("firn/3", at(7., 8.))]);
        settings.run.drop_index = 8;
        assert_eq!(settings.run_pin(HOME), Some(at(2429.5, 4097.5)));
        settings.run.drop_index = 10;
        assert_eq!(settings.run_pin(HOME), None);
        // The other one is of a mountain that does not exist.
        assert_eq!(settings.run.pins.len(), 1);
        // Loading the converted file changes nothing more.
        let again = UserSettings::from_ron_recover(&settings.to_ron().unwrap());
        assert_eq!(again.run.pins, settings.run.pins);
        // One set since stays.
        let mut both = load(&[
            ("alderhorn/8", at(1405.5, 2049.5)),
            ("alderhorn-5376/8", at(9., 10.)),
        ]);
        both.run.drop_index = 8;
        assert_eq!(both.run_pin(HOME), Some(at(9., 10.)));
        assert_eq!(both.run.pins.len(), 1);
    }

    #[test]
    fn a_pin_for_a_whole_place_from_0_1_0_goes_to_the_nearest_line() {
        let home = firn_world::mountain(HOME).unwrap();
        // The line before it starts at the same point.
        let (x, z) = home.drops[5].at;
        let (x, z) = (x + 2., z + 3.);
        let mut settings = load(&[
            ("alderhorn", at(x - 1024., z - 2048.)),
            ("test-hill", at(1., 2.)),
        ]);
        settings.run.drop_index = 5;
        assert_eq!(settings.run_pin(HOME), Some(at(x, z)));
        settings.run.drop_index = 0;
        assert_eq!(settings.run_pin(super::super::TEST_HILL), Some(at(1., 2.)));
        assert_eq!(settings.run.pins.len(), 2);
    }
}
