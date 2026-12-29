//! A first-day kit and a permanent, local gear track. A clean trick or
//! completed run is worth one mark. All character features are available
//! immediately. Previously saved free-ski profiles keep their equipment.
use crate::character::look::{Look, Part};
use firn_sim::ski::SkiPreset;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    AllAccess,
    Earn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub mode: Mode,
    /// Name retained in settings so earlier clean landings carry over.
    clean_landings: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reward {
    Skis(SkiPreset),
    Style(Part, u8),
}

// Style indices and milestone order are stable across profiles. The first
// two are also the rewards from the earlier clean-landing-only track.
const TRACK: &[(u32, Reward, &str)] = &[
    (1, Reward::Style(Part::Jacket, 1), "Puffer jacket"),
    (2, Reward::Skis(SkiPreset::Float), "Float skis"),
    (3, Reward::Style(Part::Poles, 3), "Park poles"),
    (4, Reward::Skis(SkiPreset::Powder), "Powder skis"),
    (5, Reward::Style(Part::Jacket, 2), "Anorak"),
    (6, Reward::Style(Part::Gloves, 2), "Mittens"),
    (8, Reward::Skis(SkiPreset::Compact), "Compact skis"),
    (10, Reward::Style(Part::Pack, 2), "Airbag pack"),
    (12, Reward::Style(Part::Jacket, 4), "Racer jacket"),
    (14, Reward::Style(Part::Poles, 1), "Race poles"),
    (16, Reward::Skis(SkiPreset::FlatTail), "Flat tail skis"),
    (18, Reward::Style(Part::Trousers, 3), "Bib pants"),
    (20, Reward::Style(Part::Pack, 3), "Tour pack"),
    (22, Reward::Style(Part::Poles, 2), "Touring poles"),
    (
        24,
        Reward::Skis(SkiPreset::UltraCompact),
        "Ultra-compact skis",
    ),
];

impl Progress {
    fn available(self, item: Reward) -> bool {
        self.mode == Mode::AllAccess
            || !TRACK
                .iter()
                .any(|&(at, reward, _)| reward == item && self.clean_landings < at)
    }

    pub fn place(self, id: &str) -> bool {
        self.mode == Mode::AllAccess || id == firn_world::HOME
    }

    pub fn ski(self, ski: SkiPreset) -> bool {
        self.available(Reward::Skis(ski))
    }
    pub fn style(self, part: Part, style: u8) -> bool {
        self.available(Reward::Style(part, style))
    }

    /// Codes and presets may include a locked item. Keep the current cut
    /// for that part while still applying colours and the rest of the look.
    pub fn fit(self, mut look: Look, fallback: Look) -> Look {
        for part in Part::ALL {
            if !self.style(part, look.part(part).style) {
                look.part_mut(part).style = fallback.part(part).style;
            }
        }
        look
    }

    pub fn next(self) -> Option<(u32, &'static str)> {
        if self.mode == Mode::AllAccess {
            return None;
        }
        let (at, _, name) = TRACK.iter().find(|&&(at, _, _)| self.clean_landings < at)?;
        Some((at - self.clean_landings, name))
    }

    /// True progress, even on the marks between two rewards. The caller
    /// persists each earned mark and shows the name only when unlocked.
    pub fn earn(&mut self) -> Option<&'static str> {
        let (remaining, name) = self.next()?;
        self.clean_landings += 1;
        (remaining == 1).then_some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::UserSettings;

    #[test]
    fn old_saves_and_dev_runs_leave_everything_open_without_earning() {
        let mut p = UserSettings::from_ron_recover("(ski: Powder)").progress;
        assert_eq!(p.mode, Mode::AllAccess);
        assert!(firn_world::mountains().iter().all(|m| p.place(&m.id)));
        assert!(SkiPreset::ALL.into_iter().all(|ski| p.ski(ski)));
        for part in Part::ALL {
            assert!((0..part.styles().len()).all(|i| p.style(part, i as u8)));
        }
        assert_eq!(p.earn(), None);
        assert_eq!(p, Progress::default());
    }

    #[test]
    fn fresh_players_can_create_a_skier_and_earn_every_item() {
        let storage = crate::settings::MemoryStorage::default();
        let mut s = UserSettings::load(&storage);
        assert_eq!(s.progress.mode, Mode::Earn);
        assert_eq!(
            SkiPreset::ALL
                .into_iter()
                .filter(|&p| s.progress.ski(p))
                .count(),
            3
        );
        assert!(s.progress.ski(SkiPreset::TwinTip));
        for part in [Part::Hair, Part::Headwear, Part::Face, Part::Eyewear] {
            assert!((0..part.styles().len()).all(|i| s.progress.style(part, i as u8)));
        }
        assert!(s.progress.style(Part::Poles, 4));
        let mut before = 0;
        for &(at, reward, name) in TRACK {
            assert!(at > before);
            if let Reward::Style(part, style) = reward {
                assert_eq!(part.styles()[style as usize].like, style);
            }
            assert!(!s.progress.available(reward));
            for step in before..at {
                assert_eq!(s.progress.next(), Some((at - step, name)));
                assert_eq!(s.progress.earn(), (step + 1 == at).then_some(name));
                s.save(&storage).unwrap();
                s = UserSettings::load(&storage);
            }
            assert!(s.progress.available(reward));
            before = at;
        }
        assert_eq!(s.progress.next(), None);
        assert_eq!(s.progress.earn(), None);
        assert!(SkiPreset::ALL.into_iter().all(|ski| s.progress.ski(ski)));
        assert!(!s.progress.place("halfmoon"));
    }

    #[test]
    fn track_survives_save_reload_and_dev_access() {
        let mut s =
            UserSettings::from_ron_recover("(progress:(mode:Earn),ski:Float,place:\"halfmoon\")");
        assert_eq!(s.ski, SkiPreset::AllMountain);
        assert_ne!(s.place, "halfmoon");
        assert_eq!(Part::Jacket.styles()[1].name, "Puffer");
        assert!(firn_world::mountain("halfmoon").is_some());
        let mut look = s.look;
        look.part_mut(Part::Jacket).style = 1;
        assert_eq!(s.progress.fit(look, s.look), s.look);
        assert_eq!(s.progress.earn(), Some("Puffer jacket"));
        assert_eq!(s.progress.fit(look, s.look), look);
        s.progress.mode = Mode::AllAccess;
        assert_eq!(s.progress.earn(), None);
        let mut p = UserSettings::from_ron_recover(&s.to_ron().unwrap()).progress;
        p.mode = Mode::Earn;
        assert!(!p.ski(SkiPreset::Float));
        assert_eq!(p.earn(), Some("Float skis"));
        assert!(p.ski(SkiPreset::Float));
        assert!(!p.place("halfmoon"));
        assert_eq!(p.earn(), Some("Park poles"));
        assert!(!p.place("halfmoon"));
        assert!(p.style(Part::Poles, 3));
        assert_eq!(p.next(), Some((1, "Powder skis")));
    }
}
