//! The two rows of navigation share one ordering for pointer, keys and pad.
//! Visual grouping never changes the order of parts in an outfit code.
use super::{FacePage, Part, Row, Tab, Wardrobe};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    Looks,
    Body,
    Face,
    Clothing,
    Gear,
}

impl Section {
    pub const ALL: [Self; 5] = [
        Self::Looks,
        Self::Body,
        Self::Face,
        Self::Clothing,
        Self::Gear,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Looks => "Looks",
            Self::Body => "Body",
            Self::Face => "Face",
            Self::Clothing => "Clothing",
            Self::Gear => "Gear",
        }
    }

    pub fn tabs(self) -> &'static [Tab] {
        use Part::*;
        match self {
            Self::Looks => &[Tab::Looks],
            Self::Body => &[Tab::Body, Tab::Part(Hair)],
            Self::Face => &[
                Tab::Sculpt(FacePage::Shape),
                Tab::Sculpt(FacePage::Jaw),
                Tab::Sculpt(FacePage::Brows),
                Tab::Sculpt(FacePage::Eyes),
                Tab::Sculpt(FacePage::Nose),
                Tab::Sculpt(FacePage::Mouth),
                Tab::Sculpt(FacePage::Skin),
                Tab::FacialHair,
            ],
            Self::Clothing => &[
                Tab::Part(Jacket),
                Tab::Part(Trousers),
                Tab::Part(Gloves),
                Tab::Part(Scarf),
                Tab::Part(Boots),
            ],
            Self::Gear => &[
                Tab::Part(Skis),
                Tab::Part(Headwear),
                Tab::Part(Eyewear),
                Tab::Part(Face),
                Tab::Part(Pack),
            ],
        }
    }

    pub(super) fn step(self, forward: bool) -> Self {
        let n = Self::ALL.len();
        Self::ALL[(self as usize + if forward { 1 } else { n - 1 }) % n]
    }
}

impl Tab {
    pub(crate) fn section(self) -> Option<Section> {
        if self == Self::Share {
            return Some(Section::Looks);
        }
        Section::ALL.into_iter().find(|s| s.tabs().contains(&self))
    }

    pub(super) fn next_part(self, by: i32) -> Self {
        let Some(section) = self.section() else {
            return self;
        };
        let tabs = section.tabs();
        let at = tabs.iter().position(|&t| t == self).expect("wardrobe part");
        tabs[(at as i32 + by).rem_euclid(tabs.len() as i32) as usize]
    }
}

impl Wardrobe {
    pub(crate) fn last_in(&self, section: Section) -> Tab {
        self.last_tab[section as usize]
    }

    /// Share occupies the next cell after the presets. When it has a row to
    /// itself, remember the column we came from for the trip back up.
    pub(super) fn next_look(&self, down: i32, rows: &[Row]) -> usize {
        let share = rows.len() - 1;
        let i = self.row;
        if down == 0 {
            let paired = i ^ 1;
            return if paired <= share { paired } else { i };
        }
        if i == share && share.is_multiple_of(2) {
            let last = share.saturating_sub(1);
            return if down < 0 {
                if last % 2 == self.look_column {
                    last
                } else {
                    last.saturating_sub(1)
                }
            } else {
                self.look_column.min(last)
            };
        }
        if down > 0 {
            if share % 2 == 1 {
                (i + 2) % rows.len()
            } else {
                (i + 2).min(share)
            }
        } else {
            // Up from the top row remains a shortcut to sharing.
            i.checked_sub(2).unwrap_or(share)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_has_one_home_outside_sharing() {
        let all: Vec<_> = Section::ALL
            .into_iter()
            .flat_map(|s| s.tabs().iter().copied())
            .collect();
        assert_eq!(all.len(), Tab::all().count());
        for tab in Tab::all() {
            assert_eq!(all.iter().filter(|&&t| t == tab).count(), 1, "{tab:?}");
            assert!(tab.section().unwrap().tabs().contains(&tab));
        }
        assert_eq!(Tab::POLES.section(), None);
        assert!(!all.contains(&Tab::POLES));
        assert!(!all.contains(&Tab::Share));
    }
}
