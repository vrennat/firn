//! A small, opt-in reward track. Only the player's milestone is saved.
//! Keep earlier milestones in place when extending the track.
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
    clean_landings: u32,
}

// Place ids and wardrobe indices are the same stable keys used in saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reward<'a> {
    Place(&'a str),
    Skis(SkiPreset),
    Style(Part, u8),
}

const TRACK: [(Reward, &str); 3] = [
    (Reward::Style(Part::Jacket, 1), "Puffer jacket"),
    (Reward::Skis(SkiPreset::Float), "Float skis"),
    (Reward::Place("halfmoon"), "Halfmoon"),
];

impl Progress {
    fn available(self, item: Reward) -> bool {
        self.mode == Mode::AllAccess
            || !TRACK
                .iter()
                .skip(self.clean_landings as usize)
                .any(|&(r, _)| r == item)
    }

    pub fn place(self, id: &str) -> bool {
        self.available(Reward::Place(id))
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

    pub fn clean_landing(&mut self) -> Option<&'static str> {
        if self.mode == Mode::AllAccess {
            return None;
        }
        let (_, name) = TRACK.get(self.clean_landings as usize)?;
        self.clean_landings += 1;
        Some(name)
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
        assert_eq!(p.clean_landing(), None);
        assert_eq!(p, Progress::default());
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
        assert_eq!(s.progress.clean_landing(), Some("Puffer jacket"));
        assert_eq!(s.progress.fit(look, s.look), look);
        s.progress.mode = Mode::AllAccess;
        assert_eq!(s.progress.clean_landing(), None);
        let mut p = UserSettings::from_ron_recover(&s.to_ron().unwrap()).progress;
        p.mode = Mode::Earn;
        assert!(!p.ski(SkiPreset::Float));
        assert_eq!(p.clean_landing(), Some("Float skis"));
        assert!(p.ski(SkiPreset::Float));
        assert!(!p.place("halfmoon"));
        assert_eq!(p.clean_landing(), Some("Halfmoon"));
        assert!(p.place("halfmoon"));
        assert_eq!(p.clean_landing(), None);
    }
}
