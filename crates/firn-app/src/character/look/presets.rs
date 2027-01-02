//! Ready-made skiers from `data/looks.ron`.

use super::{Look, Text};
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize)]
pub struct Preset {
    pub name: String,
    pub look: Look,
}

pub(super) const FILE: &str = include_str!("../../../../../data/looks.ron");

/// Fewest colours and styles needed to fill in a damaged file. It must not go
/// through [`Look::default`], which reads the presets.
pub(super) fn first() -> Look {
    Look {
        body: Default::default(),
        face: 0,
        sculpt: Default::default(),
        detail: Default::default(),
        skin: 3,
        parts: Default::default(),
    }
}

pub fn presets() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        #[derive(Deserialize)]
        struct Raw {
            name: String,
            look: Text,
        }
        let raw: Vec<Raw> = ron::from_str(FILE).expect("data/looks.ron");
        raw.into_iter()
            .map(|r| Preset {
                name: r.name,
                look: r.look.into(),
            })
            .collect()
    })
}
