//! Choosing what the skier looks like: tabs and rows, undo, and the skier who
//! stands on a block of snow in front of the mountain meanwhile. The look
//! itself is `settings.look`, so the next choice can be made while the last is being sewn.

mod sculpt;
mod sections;
pub use sculpt::{FacePage, Feature};
pub(crate) use sections::Section;

use super::*;
use crate::character::{
    draw::{Fitting, Shown},
    look::{Body, DYES, Dye, FACES, Look, Part, Pattern, SKIN_TONES, presets},
    model::Model,
    people::bare_face,
};

/// How the skier is shown, from `data/wardrobe.ron`.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
struct Tuning {
    fov: f64,
    spin: f64,
    rest: f64,
    sun_side: f64,
    direct: [f32; 3],
    ambient: [f32; 3],
    face_fill: [f32; 3],
    exposure: f32,
    whole: Shot,
    portrait: Shot,
    detail: Shot,
    eyes: Shot,
    mouth: Shot,
    profile: Shot,
    head: Shot,
    upper: Shot,
    back: Shot,
    legs: Shot,
    feet: Shot,
    skis: Shot,
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
struct Shot {
    at: f64,
    away: f64,
    above: f64,
    turn: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        ron::from_str(include_str!("../../../../data/wardrobe.ron")).expect("data/wardrobe.ron")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// Ready-made skiers. Only show the code when asked.
    #[default]
    Looks,
    Share,
    Body,
    Sculpt(FacePage),
    FacialHair,
    Part(Part),
}

const BODY: [Row; 5] = [Row::Piece, Row::Height, Row::Build, Row::Shape, Row::Name];

impl Tab {
    /// The gear picker uses the same full-body fitting and colour tools as Skier.
    pub const POLES: Self = Self::Part(Part::Poles);

    #[cfg(not(target_arch = "wasm32"))]
    pub fn all() -> impl Iterator<Item = Self> {
        [Self::Looks, Self::Body]
            .into_iter()
            .chain(FacePage::ALL.map(Self::Sculpt))
            .chain([Self::FacialHair])
            .chain(Part::ALL.map(Self::Part))
            .filter(|&tab| tab != Self::POLES)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Looks => "Looks",
            Self::Share => "Share outfit",
            Self::Body => "Body",
            Self::Sculpt(page) => page.label(),
            Self::FacialHair => "Facial hair",
            Self::Part(Part::Face) => "Face cover",
            Self::Part(part) => part.label(),
        }
    }

    pub(crate) fn extra_roll(self) -> Option<(&'static str, Dress)> {
        match self {
            Self::Share | Self::POLES => None,
            Self::Looks => Some(("Random all", Dress::RandomAll)),
            _ => Some(("Random page", Dress::RandomPage)),
        }
    }

    /// Read only the controls on this page, as if the player had picked
    /// them by hand. A cover and facial hair share a slot but not a menu.
    fn roll_page(self, before: Look, seed: u64, progress: crate::progression::Progress) -> Look {
        let rows = self.rows();
        for attempt in 0..8 {
            let seed = seed.wrapping_add(attempt);
            let mut sample = Look::random(seed);
            if matches!(self, Self::Sculpt(_)) {
                sample = sample.random_face(seed.rotate_left(13));
            }
            let mut look = before;
            for &row in &rows {
                if row.count(self) == 0 {
                    continue;
                }
                let mut value = row.value(self, &sample);
                if row == Row::Style {
                    let available: Vec<_> = (0..row.count(self))
                        .filter(|&i| self.style_choice(i, progress).is_some())
                        .collect();
                    if available.is_empty() {
                        continue;
                    }
                    if !available.contains(&value) || self == Self::FacialHair {
                        value = available[seed as usize % available.len()];
                    }
                }
                row.set(self, &mut look, value);
            }
            if look != before {
                return look;
            }
        }
        before
    }

    fn style_part(self) -> Option<Part> {
        match self {
            Self::FacialHair => Some(Part::Face),
            Self::Part(part) => Some(part),
            _ => None,
        }
    }

    /// Both face tabs share one saved style. Each shows None when the other is worn.
    fn includes_style(self, i: usize) -> bool {
        let facial_hair = matches!(i, 1 | 4); // Beard, Stubble
        match self {
            Self::FacialHair => i == 0 || facial_hair,
            Self::Part(Part::Face) => !facial_hair,
            _ => true,
        }
    }

    /// One source for the visible buttons and the stops on either arrow.
    pub(crate) fn style_choice(
        self,
        i: usize,
        progress: crate::progression::Progress,
    ) -> Option<&'static str> {
        let part = self.style_part()?;
        let style = part.styles().get(i)?;
        let name = if part == Part::Face && i == 0 {
            "None"
        } else {
            style.name
        };
        (self.includes_style(i) && Row::Style.offered(part, i, progress)).then_some(name)
    }

    pub fn rows(self) -> Vec<Row> {
        match self {
            Self::Looks => (0..presets().len())
                .map(Row::Preset)
                .chain([Row::Share])
                .collect(),
            Self::Share => vec![Row::Copy, Row::Paste],
            Self::Body => BODY.to_vec(),
            Self::Sculpt(page) => page.rows().to_vec(),
            Self::FacialHair => vec![Row::Piece, Row::Style],
            Self::Part(part) => {
                let style = part
                    .styles()
                    .windows(2)
                    .any(|pair| pair[0].like != pair[1].like)
                    .then_some(Row::Style);
                let pattern = (part.patterns().len() > 1).then_some(Row::Pattern);
                (part != Part::Poles)
                    .then_some(Row::Piece)
                    .into_iter()
                    .chain((part == Part::Skis).then_some(Row::SkiType))
                    .chain(style)
                    .chain(pattern)
                    .chain((0..part.dyes().len()).map(Row::Dye))
                    .collect()
            }
        }
    }

    /// Empty hands have no shaft, grip or basket to recolour.
    pub fn rows_for(self, look: &Look) -> Vec<Row> {
        if self == Self::POLES && !look.has_poles() {
            vec![Row::Style]
        } else {
            self.rows()
        }
    }

    /// Cells side by side when the rows are laid out as a grid.
    pub fn columns(self) -> usize {
        if matches!(self, Self::Looks | Self::Share) {
            2
        } else {
            1
        }
    }
}

/// One thing to choose. What it means depends on the tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Name,
    SkiType,
    Preset(usize),
    Share,
    Piece,
    Copy,
    Paste,
    Height,
    Build,
    Shape,
    Face,
    Sculpt(Feature),
    Skin,
    Style,
    Pattern,
    Dye(usize),
}

/// Colours side by side in the palette: two families of eight.
pub const PALETTE_COLUMNS: usize = 16;

impl Row {
    pub fn label(self, tab: Tab) -> &'static str {
        match (self, tab) {
            (Self::Preset(i), _) => &presets()[i].name,
            (Self::Share, _) => Tab::Share.label(),
            (Self::Piece, _) => tab.label(),
            (Self::Name, _) => "Name",
            (Self::SkiType, _) => "Ski type",
            (Self::Copy, _) => "Copy code",
            (Self::Paste, _) => "Paste code",
            (Self::Height, _) => "Height",
            (Self::Build, _) => "Build",
            (Self::Shape, _) => "Hips to shoulders",
            (Self::Face, _) => "Base face",
            (Self::Sculpt(feature), _) => feature.label(),
            (Self::Skin, _) => "Skin tone",
            (Self::Style, _) => "Style",
            (Self::Pattern, _) => "Pattern",
            (Self::Dye(i), Tab::Part(part)) => part.dyes()[i],
            (Self::Dye(_), _) => "Colour",
        }
    }

    /// Buttons and arrows offer the same cuts. Keep their numbers in saved
    /// looks, even when several names have one cut.
    pub fn offered(self, part: Part, i: usize, progress: crate::progression::Progress) -> bool {
        self != Self::Style
            || (usize::from(part.styles()[i].like) == i && progress.style(part, i as u8))
    }

    /// Number of values in the file, including any the menu skips.
    pub fn count(self, tab: Tab) -> usize {
        match (self, tab) {
            (Self::Height | Self::Build | Self::Shape, _) => {
                let [first, last] = Body::ENDS;
                usize::from(last.abs_diff(first)) + 1
            }
            (Self::Face, _) => FACES.len(),
            (Self::Sculpt(feature), _) => feature.last() + 1,
            (Self::Skin, _) => SKIN_TONES.len(),
            (Self::Style, _) => tab.style_part().map_or(0, |part| part.styles().len()),
            (Self::Pattern, Tab::Part(part)) => part.patterns().len(),
            (Self::Dye(_), Tab::Part(_)) => DYES.len(),
            _ => 0,
        }
    }

    pub fn is_slider(self) -> bool {
        matches!(self, Self::Height | Self::Build | Self::Shape)
    }

    pub fn value(self, tab: Tab, look: &Look) -> usize {
        match (self, tab) {
            (Self::Height, _) => body_value(look, 0),
            (Self::Build, _) => body_value(look, 1),
            (Self::Shape, _) => body_value(look, 2),
            (Self::Face, _) => look.features(),
            (Self::Sculpt(feature), _) => feature.value(look),
            (Self::Skin, _) => look.skin.into(),
            // Styles that are drawn alike are one here.
            (Self::Style, _) => tab.style_part().map_or(0, |part| {
                let i = usize::from(look.drawn().part(part).style);
                if tab.includes_style(i) { i } else { 0 }
            }),
            (Self::Pattern, Tab::Part(part)) => {
                let pattern = look.part(part).pattern;
                let mut all = part.patterns().iter();
                all.position(|&p| p == pattern).unwrap_or(0)
            }
            (Self::Dye(i), Tab::Part(part)) => look.part(part).dyes[i].0.into(),
            _ => 0,
        }
    }

    fn set(self, tab: Tab, look: &mut Look, value: usize) {
        let small = value as u8;
        match (self, tab) {
            (Self::Preset(i), _) => {
                let kit = presets()[i].look;
                // Ready-made skiers are starting points. Once the player
                // edits a person, the same cards become clothing changes.
                let untouched = presets().iter().any(|p| on_skier(p.look, *look) == p.look);
                *look = if untouched { kit } else { on_skier(kit, *look) };
            }
            (Self::Height, _) => set_body(look, 0, value),
            (Self::Build, _) => set_body(look, 1, value),
            (Self::Shape, _) => set_body(look, 2, value),
            (Self::Face, _) => look.set_features(value),
            (Self::Sculpt(feature), Tab::Sculpt(_)) => {
                feature.set(look, value);
            }
            (Self::Skin, _) => {
                let face = look.features();
                look.skin = small;
                look.set_features(face);
            }
            // Keep aliases and the other face tab's style when the selection is unchanged.
            (Self::Style, _) if self.value(tab, look) != value => {
                if let Some(part) = tab.style_part() {
                    look.part_mut(part).style = small;
                }
            }
            (Self::Pattern, Tab::Part(part)) => {
                let patterns: &[Pattern] = part.patterns();
                look.part_mut(part).pattern = patterns[value.min(patterns.len() - 1)];
            }
            (Self::Dye(i), Tab::Part(part)) => look.part_mut(part).dyes[i] = Dye(small),
            _ => {}
        }
        *look = look.sanitized();
    }
}

fn body_value(look: &Look, i: usize) -> usize {
    look.body.places()[i].abs_diff(Body::ENDS[0]).into()
}

fn set_body(look: &mut Look, i: usize, value: usize) {
    look.body
        .set_place(i, Body::ENDS[0].saturating_add(value.min(127) as i8));
}

/// What a click, a key or a button does in the wardrobe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dress {
    Name,
    Skis(SkiPreset),
    RunSetup,
    /// A direct click goes to editing. Traversing sections stays on the part selector.
    Tab(Tab),
    Browse(Tab),
    /// Moves the focus to a row.
    Focus(usize),
    Set(Row, usize),
    ResetFeature,
    TurnFace,
    Random,
    RandomPage,
    RandomAll,
    Previous,
    Next,
    Undo,
    Copy,
    Paste,
}

/// Changes of one row that follow each other this fast are undone together, s.
const ONE_CHANGE: f64 = 0.7;
const UNDO_STEPS: usize = 100;

/// Saves and share codes still contain a complete look. Trying on an
/// outfit keeps the equipment selected for the run, including its colours.
fn with_poles(mut outfit: Look, worn: Look) -> Look {
    *outfit.part_mut(Part::Poles) = worn.part(Part::Poles);
    outfit
}

fn on_skier(mut outfit: Look, skier: Look) -> Look {
    outfit.body = skier.body;
    outfit.face = skier.face;
    outfit.sculpt = skier.sculpt;
    outfit.detail = skier.detail;
    outfit.skin = skier.skin;
    *outfit.part_mut(Part::Hair) = skier.part(Part::Hair);
    outfit
}

pub(crate) fn same_outfit(a: Look, b: Look) -> bool {
    with_poles(on_skier(a, b), b) == b
}

/// A roll saves both its result and any custom look it would replace.
/// The worn look determines the position, including after Undo or a restart.
/// Browsing and editing never discard newer rolls.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Vec<String>", into = "Vec<String>")]
pub struct Outfits {
    saved: Vec<Look>,
    /// Old saves may include an outfit several times with different poles.
    /// Keep those codes intact, but give each outfit one stop in the picker.
    choices: Vec<usize>,
}

impl Outfits {
    const CAPACITY: usize = 100;

    fn index_choices(&mut self) {
        self.choices.clear();
        for (i, &look) in self.saved.iter().enumerate() {
            if !self.saved[..i].iter().any(|&old| same_outfit(old, look)) {
                self.choices.push(i);
            }
        }
    }

    // Compare what will actually be worn. A locked jacket can otherwise
    // make two different rolls look like the same skier.
    fn roll(
        &self,
        seed: u64,
        worn: Look,
        progress: crate::progression::Progress,
        all: bool,
    ) -> Look {
        let cut = |look: Look| {
            [Part::Headwear, Part::Jacket, Part::Trousers].map(|part| look.part(part).style)
        };
        let mut best = worn;
        let mut fewest = usize::MAX;
        for step in 0..16 {
            let seed = seed.wrapping_add(step);
            let sample = Look::random(seed);
            let sample = if all {
                sample.random_face(seed.rotate_left(13))
            } else {
                on_skier(sample, worn)
            };
            let next = with_poles(progress.fit(sample, worn), worn);
            let close_build = all
                && next.body.height.abs_diff(worn.body.height) < 3
                && next.body.build.abs_diff(worn.body.build) < 3
                && next.body.shape.abs_diff(worn.body.shape) < 3;
            let same_color = next.part(Part::Jacket).dyes[0] == worn.part(Part::Jacket).dyes[0];
            let same_cut = cut(next) == cut(worn)
                || self
                    .saved
                    .iter()
                    .rev()
                    .take(3)
                    .any(|&old| cut(next) == cut(old));
            let repeats =
                usize::from(close_build) + usize::from(same_color) + usize::from(same_cut);
            if repeats < fewest {
                best = next;
                fewest = repeats;
                if repeats == 0 {
                    break;
                }
            }
        }
        best
    }

    fn keep(&mut self, look: Look) {
        if self.saved.iter().any(|&old| same_outfit(old, look)) {
            return;
        }
        if self.saved.len() == Self::CAPACITY {
            self.saved.remove(0);
        }
        self.saved.push(look);
        self.index_choices();
    }

    /// Zero-based position. An edited look sits just past the newest outfit.
    pub fn position(&self, look: Look) -> (usize, usize) {
        let count = self.choices.len();
        (
            self.choices
                .iter()
                .position(|&i| same_outfit(self.saved[i], look))
                .unwrap_or(count),
            count,
        )
    }

    fn browse(&mut self, worn: Look, next: bool) -> Option<Look> {
        let (at, count) = self.position(worn);
        let row = if next { at + 1 } else { at.checked_sub(1)? };
        let target = self.saved[*self.choices.get(row)?];
        // Save a custom edit only when leaving it. Read the destination
        // first because a full history shifts left on insertion.
        if at == count {
            self.keep(worn);
        }
        Some(target)
    }
}

impl From<Vec<String>> for Outfits {
    fn from(codes: Vec<String>) -> Self {
        let mut outfits = Self::default();
        let (full, looks): (Vec<_>, Vec<_>) =
            codes.iter().partition(|code| Look::is_full_code(code));
        // Somebody with more detail is listed before the close matches, which give the
        // order.
        let read = |code: &String| Look::from_code(code).ok();
        let mut full: Vec<_> = full.into_iter().filter_map(read).collect();
        for look in looks
            .iter()
            .skip(looks.len().saturating_sub(Self::CAPACITY))
        {
            let Some(mut look) = read(look) else {
                continue;
            };
            if let Some(i) = full.iter().position(|f| f.close_match() == look) {
                look = full.remove(i);
            }
            if !outfits.saved.contains(&look) {
                outfits.saved.push(look);
            }
        }
        // A damaged match takes nobody along.
        for look in full {
            if !outfits.saved.contains(&look) {
                outfits.saved.push(look);
            }
        }
        let over = outfits.saved.len().saturating_sub(Self::CAPACITY);
        outfits.saved.drain(..over);
        outfits.index_choices();
        outfits
    }
}

impl From<Outfits> for Vec<String> {
    fn from(outfits: Outfits) -> Self {
        // An older build takes the last ones of the list and skips what it cannot read.
        // So it finds a close match of everybody.
        let saved = || outfits.saved.iter().copied();
        // Who is the close match of another is written in full too, or a later build could
        // not tell which of the two stands where.
        let matches: Vec<_> = (saved().filter(|look| look.has_detail()))
            .map(Look::close_match)
            .collect();
        let full = saved().filter(|look| matches.contains(&look.close_match()));
        (full.map(|look| look.full_code()))
            .chain(saved().map(|look| look.close_match().code()))
            .collect()
    }
}

pub struct Wardrobe {
    pub tab: Tab,
    last_tab: [Tab; Section::ALL.len()],
    /// Return to the same column when Share is on a line of its own.
    look_column: usize,
    pub worn: Option<Look>,
    /// The chosen look cannot be made, so that one stays on.
    pub gave_up: bool,
    ordered: f64,
    pub row: usize,
    /// The arrows move through the colours of the row and not between rows.
    pub in_palette: bool,
    /// Where the free part of the window has its middle, -1 to 1, and the
    /// window's width over its height. The screen tells.
    pub stage: [f32; 2],
    cfg: Tuning,
    model: Model,
    ordered_look: Option<Look>,
    dt: f64,
    past: Vec<Look>,
    /// Row and time of the last change.
    changed: Option<(Tab, Row, f64)>,
    clock: f64,
    seed: u64,
    /// Middle of the block of snow, and the way the camera looks.
    place: DVec3,
    ahead: DVec3,
    shot: Shot,
    portrait: sculpt::Portrait,
    turn: f64,
    /// The side a part is seen from, until the skier has turned there.
    goal: Option<f64>,
    /// A horizontal arrow also feeds the camera until the key is released.
    /// Which way the arrow that changes a row is held: -1, 1, or 0 for none.
    navigating: i8,
    zoom: f64,
    /// When the skier last stood still on purpose.
    touched: f64,
    /// The picture to return to.
    view: View,
}

/// Difference between two angles, -pi to pi.
fn angle_to(from: f64, to: f64) -> f64 {
    let d = to - from;
    d - (d / std::f64::consts::TAU).round() * std::f64::consts::TAU
}

impl Wardrobe {
    fn new(settings: &UserSettings, ski: SkiPreset, hill: &dyn Terrain, view: View) -> Self {
        let cfg = Tuning::default();
        let sun = settings.run.time_of_day.lighting().0.map(f64::from);
        let sun = DVec2::new(sun[0], sun[2]).normalize_or(DVec2::X);
        // The sun stands behind the camera and to its side. Of the two sides
        // take the one that looks more down the valley.
        let turned = |a: f64| DVec2::from_angle(a.to_radians()).rotate(-sun);
        let (one, other) = (turned(cfg.sun_side), turned(-cfg.sun_side));
        let ahead = if one.y > other.y { one } else { other };
        // Off the side of the map, where no slope puts it in the shade, at a
        // height that has the whole mountain behind the skier.
        let b = hill.bounds();
        let middle = DVec2::new(b.min_x + b.max_x, b.min_z + b.max_z) * 0.5;
        let half = DVec2::new(b.max_x - b.min_x, b.max_z - b.min_z) * 0.5;
        let across = (0..81).map(|i| {
            let at = DVec2::new(f64::from(i % 9) / 4. - 1., f64::from(i / 9) / 4. - 1.) * 0.98;
            hill.height(middle.x + at.x * half.x, middle.y + at.y * half.y)
        });
        let (low, high) = across.fold((f64::MAX, f64::MIN), |(l, h), y| (l.min(y), h.max(y)));
        let place = middle - ahead * (half.length() + 60.);
        // The off-map ridge can be higher than the slopes behind the skier.
        // Clear it all the way back to the camera at the narrowest framing.
        let height = (0..=8).fold(low + (high - low) * 0.62, |height, i| {
            let p = place - ahead * (8. * f64::from(i));
            height.max(crate::range::surface(hill, p.x, p.y).height)
        });
        let shot = cfg.whole;
        let row = presets()
            .iter()
            .position(|p| same_outfit(p.look, settings.look))
            .unwrap_or(0);
        Self {
            tab: Tab::default(),
            last_tab: Section::ALL.map(|section| section.tabs()[0]),
            look_column: row % 2,
            worn: None,
            gave_up: false,
            ordered: 0.,
            row,
            in_palette: false,
            stage: [0.45, 1.6],
            model: Model::new(ski),
            ordered_look: None,
            dt: 0.,
            past: vec![],
            changed: None,
            clock: 0.,
            seed: crate::shell::now().to_bits(),
            place: DVec3::new(place.x, height + 20., place.y),
            ahead: DVec3::new(ahead.x, 0., ahead.y),
            turn: shot.turn,
            shot,
            portrait: Default::default(),
            goal: None,
            navigating: 0,
            zoom: 1.,
            touched: 0.,
            view,
            cfg,
        }
    }

    pub fn waiting(&self) -> bool {
        self.clock - self.ordered > 0.5 && self.worn != self.ordered_look && !self.gave_up
    }

    /// Turns the skier by hand.
    pub fn turn_by(&mut self, radians: f64) {
        if radians != 0. {
            self.turn += radians;
            self.goal = None;
            self.touched = self.clock;
        }
    }

    pub fn zoom_by(&mut self, factor: f64) {
        let nearest = match self.tab {
            // Keep the same fine eye detail available on demand even though
            // the default view now includes the whole head.
            Tab::Sculpt(FacePage::Eyes) => 0.56,
            Tab::Sculpt(_) => 0.8,
            _ => 0.55,
        };
        self.zoom = (self.zoom * factor).clamp(nearest, 1.35);
    }

    pub fn side_on(&self) -> bool {
        angle_to(0., self.goal.unwrap_or(self.turn)).abs() > 0.7
    }

    /// Triggers move between face pages without replacing the skier.
    pub(crate) fn face_page(&self, forward: bool) -> Dress {
        let tab = self.tab.next_part(if forward { 1 } else { -1 });
        if self.row == 0 {
            Dress::Browse(tab)
        } else {
            Dress::Tab(tab)
        }
    }

    fn wanted(&self) -> Shot {
        let c = &self.cfg;
        match self.tab {
            Tab::Sculpt(page) => match page.rows().get(self.row) {
                Some(Row::Sculpt(
                    Feature::Chin | Feature::Bridge | Feature::NoseLength | Feature::NoseTip,
                )) => c.profile,
                Some(Row::Sculpt(Feature::Nose | Feature::Lines | Feature::Freckles)) => c.detail,
                Some(Row::Sculpt(Feature::Mouth | Feature::Lips)) => c.mouth,
                _ if page == FacePage::Eyes => c.eyes,
                _ => c.portrait,
            },
            Tab::FacialHair => c.portrait,
            Tab::Looks | Tab::Share | Tab::Body => c.whole,
            Tab::Part(part) => match part {
                Part::Hair | Part::Headwear | Part::Eyewear | Part::Face | Part::Scarf => c.head,
                Part::Jacket | Part::Gloves => c.upper,
                Part::Pack => c.back,
                Part::Trousers => c.legs,
                Part::Boots => c.feet,
                Part::Skis => c.skis,
                Part::Poles => c.whole,
            },
        }
    }

    /// Whether the face itself is being chosen.
    pub(crate) fn on_face(&self) -> bool {
        matches!(self.tab, Tab::Sculpt(_) | Tab::FacialHair)
    }

    /// What the skier has on in the picture: nothing before a face that is being chosen.
    fn fitted(&self, look: &Look) -> Look {
        if self.on_face() || self.tab == Tab::Part(Part::Hair) {
            // Only the fitting preview changes. The rider keeps the helmet.
            let mut preview = bare_face(*look);
            if let Some(none) = Part::Headwear.styles().iter().find(|s| s.name == "None") {
                preview.part_mut(Part::Headwear).style = none.like;
            }
            if matches!(self.tab, Tab::Sculpt(_)) {
                preview.part_mut(Part::Face).style = 0;
            }
            preview
        } else {
            *look
        }
    }

    /// The look on the skier, for its name: with what is off only to show the face.
    pub fn named(&self, chosen: &Look) -> Option<Look> {
        let worn = self.worn?;
        Some(if worn == self.fitted(chosen) {
            *chosen
        } else {
            worn
        })
    }

    /// Moves the focus, and the skier when another part of him is to be seen.
    fn focus(&mut self, row: usize) {
        let before = self.wanted().turn;
        self.row = row;
        if self.tab == Tab::Looks && row < presets().len() {
            self.look_column = row % 2;
        }
        if self.on_face() && self.wanted().turn != before {
            self.goal = Some(self.wanted().turn);
            self.zoom = 1.;
        }
    }

    fn fit_focus(&mut self, look: &Look) {
        if self.tab == Tab::POLES && !look.has_poles() {
            self.focus(0);
            self.in_palette = false;
        }
    }

    fn open(&mut self, tab: Tab, browse: bool, look: &Look) {
        let previous = self.tab;
        self.tab = tab;
        if tab != Tab::Share
            && let Some(section) = tab.section()
        {
            self.last_tab[section as usize] = tab;
        }
        self.row = match tab {
            Tab::Looks if previous == Tab::Share => presets().len(),
            Tab::Looks => {
                let row = presets()
                    .iter()
                    .position(|p| same_outfit(p.look, *look))
                    .unwrap_or(0);
                self.look_column = row % 2;
                row
            }
            Tab::Share | Tab::POLES => 0,
            _ => usize::from(!browse),
        };
        self.in_palette = false;
        self.zoom = 1.;
        self.changed = None;
        self.goal = Some(self.wanted().turn);
    }

    /// Keeps the look from before a change, once for a quick row of changes.
    fn remember(&mut self, before: Look, row: Option<Row>) {
        let now = self.clock;
        let same = |(tab, r, t)| tab == self.tab && Some(r) == row && now - t < ONE_CHANGE;
        if !(self.changed.is_some_and(same) && !self.past.is_empty()) {
            if self.past.len() == UNDO_STEPS {
                self.past.remove(0);
            }
            self.past.push(before);
        }
        self.changed = row.map(|r| (self.tab, r, now));
    }

    /// Moves skier and camera on and gives the picture.
    fn advance(&mut self, look: &Look, dt: f64, still: bool) -> View {
        self.clock += dt;
        let want = self.wanted();
        let face = self.on_face();
        let ease = if still {
            1.
        } else {
            1. - (-dt * if face { 10. } else { 6. }).exp()
        };
        let size = f64::from(self.worn.as_ref().unwrap_or(look).body.scale());
        let aim = if face {
            self.portrait.target(self.place, self.ahead, size, want.at)
        } else {
            self.place + DVec3::Y * want.at * size
        };
        let target = self.portrait.follow(aim, ease);
        let s = &mut self.shot;
        s.away += (want.away - s.away) * ease;
        s.above += (want.above - s.above) * ease;
        if let Some(goal) = self.goal {
            let left = angle_to(self.turn, goal);
            self.turn += left * ease;
            self.touched = self.clock;
            if left.abs() < 0.02 {
                self.goal = None;
            }
        } else if !self.on_face() && self.clock - self.touched > self.cfg.rest && !still {
            self.turn += self.cfg.spin * dt;
        }
        // Before a face that is being chosen nothing is worn.
        let fitted = self.fitted(look);
        if self.ordered_look.replace(fitted) != Some(fitted) {
            self.ordered = self.clock;
        }
        self.dt = dt;

        let [x, aspect] = self.stage.map(f64::from);
        // On a narrow stage, leave space for both sleeves and the tips of
        // the skis. The close-up still follows the player's own zoom.
        let room = ((1. - x) * aspect).max(0.1);
        let needed = match self.tab {
            Tab::Part(Part::Skis) => 0.94,
            Tab::Part(Part::Jacket | Part::Gloves | Part::Pack) => 0.8,
            _ => 0.62,
        };
        let fit = (needed / room).max(1.);
        let away = self.shot.away * size.max(0.95) * self.zoom * fit;
        let eye = target - self.ahead * away + DVec3::Y * self.shot.above;
        let half = (self.cfg.fov.to_radians() * 0.5).tan();
        let aside = (x * aspect * half).atan();
        let direct = (target - eye).normalize();
        View {
            eye,
            direction: glam::DQuat::from_rotation_y(aside) * direct,
            fov: self.cfg.fov,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkiChoice {
    Pick,
    RunSetup,
    Fixed,
}

impl GameSession {
    // A tape can have a different pair from the one saved for the next run.
    pub(crate) fn fitting_ski(&self) -> SkiPreset {
        if self.ride.is_playing_back()
            && matches!(
                self.screen,
                Screen::Pause
                    | Screen::Wardrobe {
                        return_to: ReturnTo::Pause
                    }
            )
            && let Some(sim) = self.ride.sim()
        {
            return sim.setup.ski;
        }
        self.settings.ski
    }

    pub(crate) fn wardrobe_skis(&self) -> SkiChoice {
        match self.screen {
            Screen::Wardrobe {
                return_to: ReturnTo::Title,
            } => SkiChoice::Pick,
            Screen::Wardrobe {
                return_to: ReturnTo::Pause,
            } if !self.ride.is_playing_back() && self.expedition.is_none() && !self.on_ridge() => {
                SkiChoice::RunSetup
            }
            _ => SkiChoice::Fixed,
        }
    }

    /// The skier of the wardrobe while it is open.
    pub(crate) fn model(&mut self, fitting: Fitting) -> Option<Shown> {
        let room = self.wardrobe.as_mut()?;
        let toward = (-room.ahead.x).atan2(-room.ahead.z);
        let look = room.fitted(&self.settings.look);
        let shown = room.model.show(
            fitting,
            &look,
            std::mem::take(&mut room.dt),
            room.place,
            toward + room.turn,
        );
        room.portrait.observe(&shown);
        Some(shown)
    }

    pub(super) fn enter_wardrobe(&mut self) {
        self.play_ui(UiSound::Select);
        let new_here =
            self.settings.progress.next().is_some() && self.settings.look == Default::default();
        let tab = if new_here { Tab::Body } else { Tab::Looks };
        self.open_wardrobe(self.return_to(), tab);
    }

    /// Back closes the palette or the page for sharing before it leaves the room.
    pub(super) fn close_wardrobe_page(&mut self) -> bool {
        let Some(room) = &mut self.wardrobe else {
            return false;
        };
        if room.in_palette {
            room.in_palette = false;
            self.menus.scroll_to_focus = true;
            return true;
        }
        let sharing = room.tab == Tab::Share;
        if sharing {
            self.dress(Dress::Tab(Tab::Looks));
        }
        sharing
    }

    pub(super) fn open_wardrobe(&mut self, return_to: ReturnTo, tab: Tab) {
        let mut room = Wardrobe::new(
            &self.settings,
            self.fitting_ski(),
            &*self.ride.hill,
            self.last_view,
        );
        if tab != room.tab {
            room.open(tab, false, &self.settings.look);
        }
        self.wardrobe = Some(Box::new(room));
        self.set_screen(Screen::Wardrobe { return_to });
        self.sync_settings_to_subsystems();
        self.show_model(0.);
    }

    /// Whatever screen comes next gets its own light and picture back.
    pub(super) fn leave_wardrobe(&mut self) {
        if let Some(room) = self.wardrobe.take() {
            self.last_view = room.view;
        }
    }

    /// Clear daylight, whatever the weather outside.
    pub(super) fn light_wardrobe(&mut self) {
        if let Some(room) = &self.wardrobe {
            let to = &mut self.render_cfg;
            to.night = false;
            to.direct = room.cfg.direct;
            to.ambient = if room.on_face() {
                room.cfg.face_fill
            } else {
                room.cfg.ambient
            };
            to.exposure = room.cfg.exposure;
        }
    }

    fn show_model(&mut self, dt: f64) {
        self.light_wardrobe();
        if let Some(room) = &mut self.wardrobe {
            let still = self.settings.ui.reduced_motion;
            self.last_view = room.advance(&self.settings.look, dt, still);
        }
    }

    pub(super) fn step_wardrobe(&mut self, dt: f64, look: DVec2, actions: MenuActions) {
        let Some(room) = &mut self.wardrobe else {
            return;
        };
        // Menu repeats only fire periodically, but a held arrow contributes
        // to look on every frame. Leave the right stick free between edits.
        let way = i8::from(actions.right) - i8::from(actions.left);
        // The other arrow is a fresh press, even without a frame in between.
        let held = actions.nav_repeat || way != 0 && way == room.navigating;
        room.navigating = match way {
            _ if look.x == 0. => 0,
            0 => room.navigating,
            way => way,
        };
        if room.navigating == 0 {
            room.turn_by(look.x * dt * 2.6);
        }
        self.wardrobe_input(MenuActions {
            nav_repeat: held,
            ..actions
        });
        if self.wardrobe.is_some() {
            self.show_model(dt);
        }
    }

    pub(super) fn wardrobe_input(&mut self, actions: MenuActions) {
        let Some(room) = &mut self.wardrobe else {
            return;
        };
        let tab = room.tab;
        let rows = tab.rows_for(&self.settings.look);
        let row = rows[room.row.min(rows.len() - 1)];
        let across = i32::from(actions.right) - i32::from(actions.left);
        let down = i32::from(actions.down) - i32::from(actions.up);
        let count = row.count(tab);
        let to = |by: i32| {
            if let Row::Sculpt(feature) = row {
                let held = actions.nav_repeat;
                return Dress::Set(row, feature.steps(&self.settings.look, by > 0, held));
            }
            let now = row.value(tab, &self.settings.look) as i32;
            let last = count.max(1) as i32;
            let to = if row.is_slider() {
                // Held, by the steps that hold four of these.
                let by = if actions.nav_repeat { 4 * by } else { by };
                (now + by).clamp(0, last - 1)
            } else {
                (now + by).rem_euclid(last)
            };
            if row == Row::Style {
                for step in 0..last {
                    let i = (to + step * by.signum()).rem_euclid(last);
                    if tab
                        .style_choice(i as usize, self.settings.progress)
                        .is_some()
                    {
                        return Dress::Set(row, i as usize);
                    }
                }
                return Dress::Set(row, now as usize);
            }
            Dress::Set(row, to as usize)
        };
        let command = if actions.back {
            self.apply_command(UiCommand::Back);
            return;
        } else if actions.tab_prev != actions.tab_next
            && let Some(section) = tab.section()
        {
            let section = section.step(actions.tab_next);
            Some(Dress::Browse(room.last_in(section)))
        } else if actions.action_g {
            tab.extra_roll().map(|(_, roll)| roll)
        } else if matches!(row, Row::Sculpt(_)) && actions.action_x {
            Some(Dress::ResetFeature)
        } else if actions.action_x {
            Some(Dress::Random)
        } else if actions.action_y {
            Some(Dress::Undo)
        } else if actions.outfit_prev != actions.outfit_next {
            Some(if room.on_face() {
                room.face_page(actions.outfit_next)
            } else if actions.outfit_prev {
                Dress::Previous
            } else {
                Dress::Next
            })
        } else if actions.copy {
            Some(Dress::Copy)
        } else if actions.paste {
            Some(Dress::Paste)
        } else if room.in_palette {
            if actions.confirm {
                room.in_palette = false;
                self.menus.scroll_to_focus = true;
            }
            let by = across + down * PALETTE_COLUMNS as i32;
            (by != 0).then(|| to(by))
        } else if actions.confirm {
            match row {
                Row::SkiType => match self.wardrobe_skis() {
                    SkiChoice::Pick => Some(Dress::Skis(self.next_ski(true))),
                    SkiChoice::RunSetup => Some(Dress::RunSetup),
                    SkiChoice::Fixed => None,
                },
                Row::Dye(_) => {
                    room.in_palette = true;
                    self.menus.scroll_to_focus = true;
                    None
                }
                Row::Piece => Some(Dress::Focus(1)),
                Row::Name => Some(Dress::Name),
                Row::Sculpt(_) => Some(Dress::TurnFace),
                Row::Share => Some(Dress::Tab(Tab::Share)),
                Row::Preset(_) => Some(Dress::Set(row, 0)),
                Row::Copy => Some(Dress::Copy),
                Row::Paste => Some(Dress::Paste),
                _ => Some(to(1)),
            }
        } else if tab == Tab::Looks && (across != 0 || down != 0) {
            Some(Dress::Focus(room.next_look(down, &rows)))
        } else if row == Row::Piece && across != 0 {
            Some(Dress::Browse(tab.next_part(across)))
        } else if row == Row::SkiType && across != 0 {
            (self.wardrobe_skis() == SkiChoice::Pick)
                .then(|| Dress::Skis(self.next_ski(across > 0)))
        } else if row == Row::Name && across != 0 {
            None
        } else if across != 0 && tab.columns() == 1 {
            Some(to(across))
        } else if across != 0 || down != 0 {
            let by = across + down * tab.columns() as i32;
            let next = room.row as i32 + by;
            let last = rows.len() as i32;
            // From the last row to the first and back.
            Some(Dress::Focus(next.rem_euclid(last) as usize))
        } else {
            None
        };
        if let Some(command) = command {
            self.menus.scroll_to_focus = true;
            self.dress(command);
        }
    }

    pub(super) fn dress(&mut self, command: Dress) {
        let skis = self.wardrobe_skis();
        let Some(room) = &mut self.wardrobe else {
            return;
        };
        let before = self.settings.look;
        // Only the run picker can open the pole fitting. Outfit shortcuts
        // must not roll, paste or browse a different skier while it is open.
        if matches!(command, Dress::Tab(Tab::POLES) | Dress::Browse(Tab::POLES))
            || room.tab == Tab::POLES
                && !matches!(
                    command,
                    Dress::Focus(_) | Dress::Set(Row::Style | Row::Dye(_), _) | Dress::Undo
                )
        {
            return;
        }
        match command {
            Dress::Skis(ski) => {
                if skis != SkiChoice::Pick
                    || room.tab != Tab::Part(Part::Skis)
                    || !self.settings.progress.ski(ski)
                {
                    return;
                }
                room.focus(1);
                room.in_palette = false;
                if ski != self.settings.ski {
                    room.model = Model::new(ski);
                    self.apply_command(UiCommand::SelectSki(ski));
                }
            }
            Dress::RunSetup => {
                if skis != SkiChoice::RunSetup || room.tab != Tab::Part(Part::Skis) {
                    return;
                }
                // Restore the live view before the usual Pause transaction
                // captures it. Cancel must also restore the original skis.
                self.set_screen(Screen::Pause);
                self.apply_command(UiCommand::GoOverview);
                if self.screen == Screen::Overview {
                    self.apply_command(UiCommand::SelectOverviewTab(OverviewTab::GearAndLight));
                }
            }
            Dress::Name => {
                self.name_editor = Some(super::name::Editor::new(&self.settings.run.skier_name));
            }
            Dress::Tab(tab) | Dress::Browse(tab) => {
                let browse = matches!(command, Dress::Browse(_));
                if tab != room.tab
                    || (tab.section() != Some(Section::Looks) && browse != (room.row == 0))
                {
                    room.open(tab, browse, &before);
                    self.menus.scroll_to_focus = true;
                    self.play_ui(UiSound::Move);
                }
            }
            Dress::Focus(row) => {
                if row != room.row {
                    room.focus(row);
                    room.in_palette = false;
                    self.play_ui(UiSound::Move);
                }
            }
            Dress::Set(Row::Style, i)
                if room.tab.style_choice(i, self.settings.progress).is_none() => {}
            Dress::Set(row, value) => {
                // A click also moves the focus to what it changes.
                if let Some(at) = room.tab.rows_for(&before).iter().position(|&r| r == row) {
                    room.focus(at);
                    if !matches!(row, Row::Dye(_)) {
                        room.in_palette = false;
                    }
                } else if matches!(row, Row::Sculpt(_)) {
                    return;
                }
                let mut look = before;
                row.set(room.tab, &mut look, value);
                self.change_look(look, Some(row));
            }
            Dress::ResetFeature => {
                if let Some(&row @ Row::Sculpt(_)) = room.tab.rows().get(room.row) {
                    let mut look = before;
                    row.set(room.tab, &mut look, 0);
                    // Reset is one undo step even immediately after a drag.
                    self.change_look(look, None);
                }
            }
            Dress::TurnFace => {
                if room.on_face() {
                    room.goal = Some(if room.side_on() {
                        0.
                    } else {
                        room.cfg.profile.turn
                    });
                    room.zoom = 1.;
                    self.play_ui(UiSound::Move);
                }
            }
            Dress::Random | Dress::RandomPage | Dress::RandomAll => {
                if command != Dress::Random
                    && room
                        .tab
                        .extra_roll()
                        .is_none_or(|(_, roll)| roll != command)
                {
                    return;
                }
                // Not the skier who is there already.
                room.seed = room.seed.wrapping_mul(0x5851_f42d_4c95_7f2d) | 1;
                room.seed = room.seed.rotate_left(17);
                if command == Dress::RandomPage {
                    let look = room
                        .tab
                        .roll_page(before, room.seed, self.settings.progress);
                    self.change_look(look, None);
                    return;
                }
                if room.on_face() {
                    let look = before.random_face(room.seed);
                    // One roll, one undo. No entries in clothing history.
                    self.change_look(look, None);
                    return;
                }
                // What is locked stays as it was, in the history as well.
                let look = self.settings.outfits.roll(
                    room.seed,
                    before,
                    self.settings.progress,
                    command == Dress::RandomAll,
                );
                self.settings.outfits.keep(before);
                self.settings.outfits.keep(look);
                self.change_look(look, None);
            }
            Dress::Previous | Dress::Next => {
                if let Some(look) = self.settings.outfits.browse(before, command == Dress::Next) {
                    self.change_look(on_skier(look, before), None);
                }
            }
            Dress::Undo => match room.past.pop() {
                Some(look) => {
                    room.changed = None;
                    room.fit_focus(&look);
                    self.settings.look = look;
                    self.settings_dirty = true;
                    self.play_ui(UiSound::Back);
                }
                None => self.show_banner("Nothing to undo", 1.6),
            },
            Dress::Copy => {
                let done = crate::clipboard::copy(&before.code());
                let said = if done {
                    "Code copied"
                } else {
                    "No clipboard here"
                };
                self.play_ui(UiSound::Select);
                self.show_banner(said, 2.);
            }
            Dress::Paste => match crate::clipboard::paste() {
                Some(text) => self.wear_code(&text),
                None => self.show_banner("The clipboard is empty", 2.),
            },
        }
    }

    /// Puts on what a text code says, or says what is wrong with it.
    pub(crate) fn wear_code(&mut self, text: &str) {
        match Look::from_code(text) {
            Ok(look) => {
                self.change_look(look, None);
                self.show_banner("Look put on", 2.);
            }
            Err(e) => {
                self.play_ui(UiSound::Back);
                self.show_banner(e.to_string(), 2.6);
            }
        }
    }

    fn change_look(&mut self, look: Look, row: Option<Row>) {
        let before = self.settings.look;
        let look = if self.wardrobe.as_ref().is_some_and(|w| w.tab == Tab::POLES) {
            look
        } else {
            with_poles(look, before)
        };
        let look = self.settings.progress.fit(look, before);
        if look == before {
            return;
        }
        if let Some(room) = &mut self.wardrobe {
            room.remember(before, row);
            room.fit_focus(&look);
        }
        self.settings.look = look;
        self.settings_dirty = true;
        self.play_ui(UiSound::Move);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::character::look::Sculpt;

    const DT: f64 = 1. / 60.;

    fn open() -> GameSession {
        let mut session = GameSession::new_sync(Default::default(), false).unwrap();
        session.screen = Screen::Pause;
        session.apply_command(UiCommand::OpenWardrobe);
        session
    }

    fn press(session: &mut GameSession, set: impl Fn(&mut MenuActions)) {
        let mut actions = MenuActions::default();
        set(&mut actions);
        session.step_frame(DT, InputFrame::default(), DVec2::ZERO, actions);
    }

    #[test]
    fn ski_type_uses_earned_pairs_without_touching_the_outfit() {
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.settings.progress.mode = crate::progression::Mode::Earn;
        game.settings.ski = SkiPreset::AllMountain;
        game.apply_command(UiCommand::OpenWardrobe);
        game.dress(Dress::Tab(Tab::Part(Part::Skis)));
        let look = game.settings.look;
        game.dress(Dress::Skis(SkiPreset::Powder));
        assert_eq!(game.settings.ski, SkiPreset::AllMountain);
        let choices: Vec<_> = SkiPreset::ALL
            .into_iter()
            .filter(|&s| game.settings.progress.ski(s))
            .collect();
        assert!(choices.len() >= 2 && !choices.contains(&SkiPreset::Powder));
        let i = choices
            .iter()
            .position(|s| *s == game.settings.ski)
            .unwrap();
        for n in 1..=choices.len() {
            press(&mut game, |a| a.right = true);
            assert_eq!(game.settings.ski, choices[(i + n) % choices.len()]);
            let model = game.model(Fitting::default()).unwrap();
            assert_eq!(model.skis, game.settings.ski);
            let saved = game.settings.to_ron().unwrap();
            assert_eq!(UserSettings::from_ron_recover(&saved).ski, model.skis);
        }
        press(&mut game, |a| a.left = true);
        assert_eq!(
            game.settings.ski,
            choices[(i + choices.len() - 1) % choices.len()]
        );
        press(&mut game, |a| a.confirm = true);
        assert_eq!(game.settings.ski, SkiPreset::AllMountain);
        assert_eq!(game.settings.look, look);
        assert!(game.wardrobe.as_ref().unwrap().past.is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn ski_type_cannot_change_during_tape_playback() {
        let mut settings = UserSettings::default();
        settings.choose_place(crate::settings::TEST_HILL);
        settings.ski = SkiPreset::AllMountain;
        let mut game = GameSession::new_sync(settings, false).unwrap();
        game.apply_command(UiCommand::DropIn);
        assert_eq!(game.screen, Screen::Skiing);
        game.ride.start_recording(None);
        game.ride.advance(1. / 60., InputFrame::default());
        let mut tape = game.ride.stop_recording().unwrap();
        tape.recording.setup.ski = SkiPreset::Powder;
        game.ride.start_playback(tape).unwrap();
        game.apply_command(UiCommand::Pause);
        assert_eq!(game.screen, Screen::Pause);
        let before = game.settings.clone();
        let tape = game.ride.playback_progress().unwrap();
        game.apply_command(UiCommand::OpenWardrobe);
        game.dress(Dress::Tab(Tab::Part(Part::Skis)));
        assert_eq!(game.fitting_ski(), SkiPreset::Powder);
        assert_eq!(
            game.model(Fitting::default()).unwrap().skis,
            SkiPreset::Powder
        );
        assert_eq!(game.settings.ski, SkiPreset::AllMountain);
        game.dress(Dress::Skis(SkiPreset::Carver));
        game.dress(Dress::RunSetup);
        press(&mut game, |a| a.confirm = true);
        assert!(matches!(game.screen, Screen::Wardrobe { .. }));
        assert_eq!(game.settings, before);
        assert_eq!(game.ride.playback_progress(), Some(tape));
    }

    #[test]
    fn poles_can_stay_in_the_lodge_and_come_back_with_their_colours() {
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.apply_command(UiCommand::PreviewPoles);
        let tab = Tab::POLES;
        let none = Part::Poles
            .styles()
            .iter()
            .position(|style| style.name == "None")
            .unwrap();
        assert!(Row::Style.offered(Part::Poles, none, game.settings.progress));
        let before = game.settings.look;
        assert!(before.has_poles());
        game.dress(Dress::Set(Row::Style, none));
        assert!(!game.settings.look.has_poles());
        assert_eq!(tab.rows_for(&game.settings.look), [Row::Style]);
        game.dress(Dress::Undo);
        assert_eq!(game.settings.look, before);
        assert_eq!(tab.rows_for(&before), tab.rows());

        // The simulation, the game log and a tape must see the same kit.
        game.apply_command(UiCommand::Back);
        assert_eq!(game.screen, Screen::Overview);
        game.screen = Screen::Skiing;
        let go = InputFrame::from_axes(0., 0., 1., 0., Buttons::default());
        for absent in [true, false] {
            game.settings.look = before;
            if absent {
                game.settings.look.part_mut(Part::Poles).style = none as u8;
            }
            game.step_frame(DT, go, DVec2::ZERO, MenuActions::default());
            let (input, _) = game.ride.inputs().last().unwrap();
            assert_eq!(input.buttons.has(Buttons::NO_POLES), absent);
            assert_eq!(input.go(), 1.);
            if absent {
                assert_eq!(game.ride.snapshot().control.stroke, 0.);
            }
        }
    }

    #[test]
    fn trying_on_kits_keeps_the_skier_after_a_face_or_body_edit() {
        for face in [true, false] {
            let mut game = open();
            game.dress(Dress::Random);
            let mut original = game.settings.look;
            if face {
                original.sculpt.0[2] = 6;
                original.sculpt.0[12] = 3;
            } else {
                original.body.height = 15;
                original.body.build = 1;
            }
            game.settings.look = original;
            for dress in [
                Dress::Set(Row::Preset(1), 0),
                Dress::Random,
                Dress::Previous,
                Dress::Next,
            ] {
                game.dress(dress);
                let worn = game.settings.look;
                assert_eq!(worn.body, original.body);
                assert_eq!(worn.sculpt, original.sculpt);
                assert_eq!(worn.skin, original.skin);
                assert_eq!(worn.face, original.face);
                assert_eq!(worn.part(Part::Hair), original.part(Part::Hair));
            }
            let saved = UserSettings::from_ron_recover(&game.settings.to_ron().unwrap());
            assert_eq!(saved.look, game.settings.look);
            game.wear_code(&presets()[2].look.code());
            assert_eq!(game.settings.look.sculpt, presets()[2].look.sculpt);
        }
    }

    #[test]
    fn changing_outfits_keeps_the_poles_chosen_with_the_skis() {
        let mut game = open();
        let mut poles = game.settings.look.part(Part::Poles);
        poles.style = Part::Poles
            .styles()
            .iter()
            .position(|s| s.name == "None")
            .unwrap() as u8;
        poles.dyes.swap(0, 1);
        *game.settings.look.part_mut(Part::Poles) = poles;
        game.dress(Dress::Set(Row::Preset(1), 0));
        assert!(same_outfit(game.settings.look, presets()[1].look));
        assert_eq!(game.settings.look.part(Part::Poles), poles);
        for change in [Dress::Random, Dress::Previous, Dress::Next, Dress::Undo] {
            game.dress(change);
            assert_eq!(game.settings.look.part(Part::Poles), poles);
        }
        let saved = game.settings.to_ron().unwrap();
        assert_eq!(
            UserSettings::from_ron_recover(&saved)
                .look
                .part(Part::Poles),
            poles
        );
    }

    #[test]
    fn arrows_follow_the_buttons_while_the_model_changes() {
        let mut game = open();
        let first = game.settings.look;
        game.wardrobe.as_mut().unwrap().worn = Some(first);
        for tab in Tab::all().filter(|tab| tab.rows().contains(&Row::Style)) {
            game.dress(Dress::Tab(tab));
            if tab == Tab::Part(Part::Skis) {
                assert_eq!(game.wardrobe.as_ref().unwrap().row, 1);
                press(&mut game, |a| a.down = true);
            }
            let offered: Vec<_> = (0..Row::Style.count(tab))
                .filter(|&i| tab.style_choice(i, game.settings.progress).is_some())
                .collect();
            let i = offered
                .iter()
                .position(|&i| i == Row::Style.value(tab, &game.settings.look))
                .unwrap();
            for &next in offered.iter().cycle().skip(i + 1).take(offered.len()) {
                press(&mut game, |a| a.right = true);
                assert_eq!(Row::Style.value(tab, &game.settings.look), next);
            }
        }
        game.apply_command(UiCommand::Back);
        game.apply_command(UiCommand::PreviewPoles);
        game.wardrobe.as_mut().unwrap().worn = Some(first);
        press(&mut game, |a| a.right = true);
        let room = game.wardrobe.as_mut().unwrap();
        assert_eq!(room.worn, Some(first));
        room.clock = room.ordered + 0.49;
        assert!(!room.waiting());
        room.clock += 0.02;
        assert!(room.waiting());
        room.worn = Some(game.settings.look);
        assert!(!room.waiting());
    }

    #[test]
    fn boot_navigation_skips_aliases_but_preserves_them_when_dyeing() {
        let mut game = open();
        let boots = Tab::Part(Part::Boots);
        game.settings.look.part_mut(Part::Boots).style = 1;
        let before = game.settings.look;
        game.dress(Dress::Browse(Tab::Part(Part::Jacket)));
        press(&mut game, |a| a.left = true);
        assert_eq!(game.wardrobe.as_ref().unwrap().tab, boots);
        press(&mut game, |a| a.confirm = true);
        press(&mut game, |a| a.confirm = true);
        assert!(game.wardrobe.as_ref().unwrap().in_palette);
        press(&mut game, |a| a.down = true);
        let mut expected = before;
        let dye = &mut expected.part_mut(Part::Boots).dyes[0];
        dye.0 = ((usize::from(dye.0) + PALETTE_COLUMNS) % DYES.len()) as u8;
        assert_eq!(game.settings.look, expected);
        assert_eq!(Look::from_code(&expected.code()).unwrap(), expected);
        press(&mut game, |a| a.back = true);
        press(&mut game, |a| a.up = true);
        assert_eq!(game.wardrobe.as_ref().unwrap().row, 0);
        press(&mut game, |a| a.action_y = true);
        assert_eq!(game.settings.look, before);
    }

    #[test]
    fn rolls_survive_undo_edits_reopening_and_relaunching() {
        let mut session = open();
        let first = session.settings.look;
        session.wardrobe.as_mut().unwrap().seed = 123;
        press(&mut session, |a| a.action_x = true);
        let second = session.settings.look;
        assert_ne!(second, first);
        press(&mut session, |a| a.action_x = true);
        let third = session.settings.look;
        assert_ne!(third, second);
        press(&mut session, |a| a.outfit_prev = true);
        assert_eq!(session.settings.look, second);
        press(&mut session, |a| a.outfit_prev = true);
        press(&mut session, |a| a.outfit_prev = true);
        assert_eq!(session.settings.look, first);
        press(&mut session, |a| a.outfit_next = true);
        assert_eq!(session.settings.look, second);
        press(&mut session, |a| a.action_x = true);
        let fourth = session.settings.look;
        assert_eq!(session.settings.outfits.position(fourth), (3, 4));
        session.dress(Dress::Undo);
        assert_eq!(session.settings.look, second);
        session.apply_command(UiCommand::Back);
        session.apply_command(UiCommand::OpenWardrobe);
        press(&mut session, |a| a.outfit_next = true);
        assert_eq!(session.settings.look, third);
        let ron = session.settings.to_ron().unwrap();
        let mut session = open();
        session.settings = crate::settings::UserSettings::from_ron_recover(&ron);
        assert_eq!(
            session.settings.outfits.position(session.settings.look),
            (2, 4)
        );
        session.dress(Dress::Next);
        assert_eq!(session.settings.look, fourth);
        session.dress(Dress::Tab(Tab::Part(Part::Face)));
        press(&mut session, |a| a.right = true);
        let edit = session.settings.look;
        assert_ne!(edit, fourth);
        session.dress(Dress::Previous);
        assert_eq!(session.settings.look, fourth);
        session.dress(Dress::Next);
        assert_eq!(session.settings.look, edit);
        session.dress(Dress::Previous);
        session.dress(Dress::Undo);
        assert_eq!(session.settings.look, edit);
        session.dress(Dress::Random);
        session.dress(Dress::Previous);
        assert_eq!(session.settings.look, edit);
    }

    #[test]
    fn held_adjustments_do_not_turn_the_face_and_manual_orbit_recovers() {
        let mut game = open();
        game.settings.ui.reduced_motion = true;
        game.dress(Dress::Tab(Tab::Sculpt(FacePage::Eyes)));
        game.show_model(DT);
        let original = game.wardrobe.as_ref().unwrap().turn;
        for i in 0..96 {
            game.step_wardrobe(
                DT,
                DVec2::X,
                MenuActions {
                    right: i == 0 || i >= 20 && i % 6 == 0,
                    ..Default::default()
                },
            );
        }
        assert_eq!(game.settings.look.sculpt.0[Feature::Spacing as usize], 7);
        assert_eq!(game.wardrobe.as_ref().unwrap().turn, original);
        game.step_wardrobe(DT, DVec2::ZERO, MenuActions::default());
        game.step_wardrobe(DT, DVec2::X, MenuActions::default());
        assert!(game.wardrobe.as_ref().unwrap().turn > original);
    }

    #[test]
    fn random_page_only_changes_its_own_features_and_undo_restores_them() {
        for (page, own) in [
            (
                FacePage::Nose,
                &[
                    Feature::Nose,
                    Feature::Bridge,
                    Feature::NoseLength,
                    Feature::NoseTip,
                ][..],
            ),
            (FacePage::Mouth, &[Feature::Mouth, Feature::Lips]),
            (
                FacePage::Jaw,
                &[
                    Feature::Jaw,
                    Feature::ChinWidth,
                    Feature::Chin,
                    Feature::JawEdge,
                ],
            ),
        ] {
            let mut game = open();
            game.wardrobe.as_mut().unwrap().seed = 123;
            game.dress(Dress::Browse(Tab::Sculpt(page)));
            let before = game.settings.look;
            let history = game.settings.outfits.clone();
            for _ in 0..8 {
                press(&mut game, |a| a.action_g = true);
                let mut after = game.settings.look;
                assert_ne!(after, before);
                for feature in own {
                    feature.set(&mut after, feature.value(&before));
                }
                assert_eq!(after, before);
                assert_eq!(game.settings.outfits, history);
                press(&mut game, |a| a.action_y = true);
                assert_eq!(game.settings.look, before);
            }
        }
    }

    #[test]
    fn successive_rolls_vary_the_outfit_and_random_all_varies_the_skier() {
        let mut game = open();
        for cmd in [Dress::Random, Dress::RandomAll] {
            game.wardrobe.as_mut().unwrap().seed = 123;
            let mut same_palette = 0;
            let mut same_cut = 0;
            let mut same_body = 0;
            for _ in 0..64 {
                let before = game.settings.look;
                game.dress(cmd);
                let after = game.settings.look;
                same_palette += usize::from(
                    before.part(Part::Jacket).dyes[0] == after.part(Part::Jacket).dyes[0],
                );
                same_cut += usize::from(
                    [Part::Headwear, Part::Jacket, Part::Trousers]
                        .iter()
                        .all(|&p| before.part(p).style == after.part(p).style),
                );
                let a = before.body;
                let b = after.body;
                if cmd == Dress::Random {
                    assert_eq!(a, b);
                } else {
                    same_body += usize::from(
                        a.height.abs_diff(b.height) < 3
                            && a.build.abs_diff(b.build) < 3
                            && a.shape.abs_diff(b.shape) < 3,
                    );
                }
                assert_eq!(after.part(Part::Poles), before.part(Part::Poles));
            }
            assert_eq!((same_palette, same_cut, same_body), (0, 0, 0), "{cmd:?}");
        }
    }

    #[test]
    fn random_page_respects_clothing_and_random_all_keeps_poles() {
        let mut game = open();
        game.wardrobe.as_mut().unwrap().seed = 123;
        let before = game.settings.look;
        game.dress(Dress::Tab(Tab::Part(Part::Jacket)));
        press(&mut game, |a| a.action_g = true);
        let mut after = game.settings.look;
        assert_ne!(after, before);
        *after.part_mut(Part::Jacket) = before.part(Part::Jacket);
        assert_eq!(after, before);
        game.dress(Dress::Undo);
        assert_eq!(game.settings.look, before);
        game.dress(Dress::Tab(Tab::Looks));
        press(&mut game, |a| a.action_g = true);
        let all = game.settings.look;
        assert_ne!(all.body, before.body);
        assert_ne!(all.sculpt, before.sculpt);
        assert!(!same_outfit(all, before));
        assert_eq!(all.part(Part::Poles), before.part(Part::Poles));
        game.dress(Dress::Undo);
        assert_eq!(game.settings.look, before);
    }

    #[test]
    fn face_rolls_keep_the_skier_and_each_get_their_own_undo() {
        let mut game = open();
        game.wardrobe.as_mut().unwrap().seed = 123;
        game.dress(Dress::Random);
        let history = game.settings.outfits.clone();
        game.settings.look.sculpt.0[13] = 6;
        let original = game.settings.look;
        for page in FacePage::ALL {
            let tab = Tab::Sculpt(page);
            game.dress(Dress::Browse(tab));
            let mut rolls = vec![original];
            for _ in 0..4 {
                press(&mut game, |a| a.action_x = true);
                let face = game.settings.look;
                let last = rolls.last().unwrap();
                assert_ne!(face.features(), last.features());
                assert_ne!(&face.sculpt.0[..10], &last.sculpt.0[..10]);
                assert_eq!(face.sculpt.0[13], original.sculpt.0[13]);
                assert_eq!(
                    Look {
                        face: face.face,
                        sculpt: face.sculpt,
                        ..original
                    },
                    face
                );
                assert_eq!(Look::from_code(&face.code()).unwrap(), face);
                assert_eq!(game.wardrobe.as_ref().unwrap().row, 0);
                rolls.push(face);
            }
            rolls.pop();
            for previous in rolls.into_iter().rev() {
                press(&mut game, |a| a.action_y = true);
                assert_eq!(game.settings.look, previous);
            }
            assert_eq!(game.settings.outfits, history);
        }
    }

    #[test]
    fn face_shortcuts_change_pages_without_replacing_an_outfit() {
        let mut game = open();
        game.dress(Dress::Random);
        game.dress(Dress::Tab(Tab::Sculpt(FacePage::Shape)));
        game.dress(Dress::Set(Row::Sculpt(Feature::Chin), 6));
        let sculpted = game.settings.look;
        let history = game.settings.outfits.clone();
        press(&mut game, |a| a.outfit_next = true);
        let room = game.wardrobe.as_ref().unwrap();
        assert_eq!(room.tab, Tab::Sculpt(FacePage::Jaw));
        assert_eq!(room.row, 1);
        press(&mut game, |a| a.outfit_prev = true);
        press(&mut game, |a| a.up = true);
        press(&mut game, |a| a.outfit_prev = true);
        assert_eq!(game.wardrobe.as_ref().unwrap().tab, Tab::FacialHair);
        press(&mut game, |a| a.outfit_prev = true);
        let room = game.wardrobe.as_ref().unwrap();
        assert_eq!(room.tab, Tab::Sculpt(FacePage::Skin));
        assert_eq!(room.row, 0);
        assert_eq!(game.settings.look, sculpted);
        assert_eq!(game.settings.outfits, history);
    }

    #[test]
    fn fine_edits_resume_at_the_shared_value_after_paste_and_reload() {
        let mut game = open();
        let mut shared = game.settings.look;
        shared.sculpt.set_level(Feature::Jaw as usize, 2);
        shared.sculpt.set_level(Feature::Lines as usize, 23);
        game.wear_code(&shared.code());
        assert_eq!(game.settings.look, shared);
        game.settings.outfits.keep(shared);
        let restored = UserSettings::from_ron_recover(&game.settings.to_ron().unwrap());
        assert_eq!(restored.look, shared);
        assert_eq!(restored.outfits, game.settings.outfits);
        game.dress(Dress::Tab(Tab::Sculpt(FacePage::Jaw)));
        game.dress(Dress::Focus(1));
        let shown = shared.sculpt.place(Feature::Jaw as usize).unwrap();
        for (right, expected) in [(false, shown - 1), (true, shown + 1)] {
            press(&mut game, |a| {
                a.right = right;
                a.left = !right;
            });
            assert_eq!(
                game.settings.look.sculpt.place(Feature::Jaw as usize),
                Some(expected)
            );
            press(&mut game, |a| a.action_y = true);
            assert_eq!(game.settings.look, shared);
        }
    }

    #[test]
    fn first_nudge_uses_the_inherited_face_instead_of_an_arbitrary_stop() {
        let mut look = Look::default();
        look.body.shape = 15;
        look.set_features(2); // Long
        // Most have 49 places. The balance has 73, with the ends of a face that was never
        // edited at 13 and 61.
        assert_eq!(Feature::Lines.step(&look, false), 48);
        assert_eq!(Feature::Balance.step(&look, true), 14);
        assert_eq!(Feature::Jaw.step(&look, false), 24);
        assert_eq!(Feature::Jaw.step(&look, true), 26);
        look.body.shape = 0;
        assert_eq!(Feature::Balance.step(&look, false), 60);
    }

    #[test]
    fn sculpting_each_feature_keeps_the_skier_and_undoes_one_gesture_at_a_time() {
        let mut game = open();
        let start = game.settings.look;
        let mut covered = [false; 23];
        for page in FacePage::ALL {
            let tab = Tab::Sculpt(page);
            game.dress(Dress::Tab(tab));
            for (i, &row) in page.rows().iter().enumerate() {
                let Row::Sculpt(feature) = row else { continue };
                let slot = feature as usize;
                assert!(!std::mem::replace(&mut covered[slot], true));
                game.dress(Dress::Focus(i));
                for _ in 0..=feature.last() {
                    press(&mut game, |a| a.right = true);
                }
                let mut edited = start;
                if feature == Feature::Iris {
                    edited.sculpt.0[slot] = 7;
                } else {
                    edited.sculpt.set_place(slot, Sculpt::most(slot));
                }
                assert_eq!(game.settings.look, edited, "{feature:?}");
                press(&mut game, |a| a.action_x = true);
                assert_eq!(game.settings.look, start);
                press(&mut game, |a| a.action_y = true);
                assert_eq!(game.settings.look, edited);
                press(&mut game, |a| a.action_y = true);
                assert_eq!(game.settings.look, start);
                press(&mut game, |a| a.left = true);
                let first = if feature == Feature::Iris {
                    7
                } else {
                    feature.position(&start).saturating_sub(1).max(1)
                };
                assert_eq!(row.value(tab, &game.settings.look), first);
                for _ in 0..=feature.last() {
                    press(&mut game, |a| a.left = true);
                }
                assert_eq!(row.value(tab, &game.settings.look), 1);
                game.dress(Dress::Undo);
                assert_eq!(game.settings.look, start);
            }
        }
        assert!(covered.into_iter().all(|v| v));
        assert!(game.settings.look.code().starts_with("F1"));
    }

    #[test]
    fn eye_preview_can_still_zoom_in_to_inspect_the_lids() {
        let mut game = open();
        game.dress(Dress::Tab(Tab::Sculpt(FacePage::Eyes)));
        let room = game.wardrobe.as_mut().unwrap();
        room.zoom_by(0.1);
        assert!((0.36..0.38).contains(&(room.wanted().away * room.zoom)));
        game.dress(Dress::Tab(Tab::Sculpt(FacePage::Skin)));
        assert_eq!(game.wardrobe.as_ref().unwrap().zoom, 1.);
    }

    #[test]
    fn sculpt_preview_keeps_the_edited_part_in_view_on_short_and_tall_skiers() {
        use crate::character::{Bone, skeleton::Skeleton};
        let mut game = open();
        game.settings.ui.reduced_motion = true;
        for height in [0, Body::STEPS - 1] {
            game.settings.look.body.height = height;
            for (page, field, local, profile) in [
                (FacePage::Jaw, Feature::Jaw, [0., -0.035, 0.09], false),
                (FacePage::Jaw, Feature::Chin, [0., -0.035, 0.09], true),
                (FacePage::Eyes, Feature::Spacing, [0., 0.07, 0.09], false),
                (FacePage::Nose, Feature::Bridge, [0., 0.06, 0.11], true),
                (FacePage::Mouth, Feature::Mouth, [0., 0.01, 0.1], false),
                (FacePage::Skin, Feature::Freckles, [0., 0.07, 0.09], false),
            ] {
                game.dress(Dress::Tab(Tab::Sculpt(page)));
                let at = page
                    .rows()
                    .iter()
                    .position(|&r| r == Row::Sculpt(field))
                    .unwrap();
                game.dress(Dress::Focus(at));
                for (stage, aspect) in [(0.49, 4. / 3.), (0.47, 16. / 9.), (0.28, 21. / 9.)] {
                    game.wardrobe.as_mut().unwrap().stage = [stage, aspect];
                    game.show_model(DT);
                    let shown = game.model(Fitting::default()).unwrap();
                    game.show_model(DT);
                    let pose = &shown.pose;
                    let shape = firn_sim::ski::SkiShape::preset(shown.skis);
                    let rig = Skeleton::fitted([shape.tail(), shape.tip()], shown.look.body);
                    let joint = rig.world_bone_position(Bone::Head, pose.origin, &pose.bones);
                    let rotation = rig.world_bone_rotation(Bone::Head, &pose.bones);
                    for x in [-0.055, 0., 0.055] {
                        let p = joint + rotation * (DVec3::from_array(local) + DVec3::X * x);
                        let (u, v) = game.last_view.project_uv(p, aspect).unwrap();
                        assert!(
                            u > stage + 0.015 && u < 0.985 && (0.06..0.83).contains(&v),
                            "{height} {field:?} {aspect} ({u}, {v})"
                        );
                    }
                    if page == FacePage::Eyes {
                        // Keep the whole face visible above the shortcut bar.
                        // The front of the chin and crown bracket the head mesh.
                        for landmark in [DVec3::new(0., -0.043, 0.087), DVec3::new(0., 0.19, 0.015)]
                        {
                            let p = joint + rotation * landmark;
                            let (_, v) = game.last_view.project_uv(p, aspect).unwrap();
                            assert!(
                                (0.035..0.855).contains(&v),
                                "eyes {height} {aspect} {landmark:?} at {v}"
                            );
                        }
                    }
                    let room = game.wardrobe.as_ref().unwrap();
                    assert_eq!(room.side_on(), profile);
                    let turn = room.turn;
                    game.wardrobe
                        .as_mut()
                        .unwrap()
                        .advance(&game.settings.look, 8., false);
                    assert!((game.wardrobe.as_ref().unwrap().turn - turn).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn whoever_chooses_a_face_sees_it() {
        let mut session = open();
        let mut look = Look::default();
        look.part_mut(Part::Face).style = 2;
        session.settings.look = look;
        session.dress(Dress::Tab(Tab::Body));
        let room = session.wardrobe.as_ref().unwrap();
        assert_eq!(room.fitted(&look), look);
        let whole = room.wanted().away;
        session.dress(Dress::Tab(Tab::Sculpt(FacePage::Shape)));
        session.dress(Dress::Set(Row::Face, 1));
        let worn = session.settings.look;
        let room = session.wardrobe.as_ref().unwrap();
        assert!(room.wanted().away < whole);
        let seen = room.fitted(&worn);
        assert_ne!(seen.part(Part::Eyewear), worn.part(Part::Eyewear));
        assert_ne!(seen.part(Part::Face), worn.part(Part::Face));
        assert_eq!(seen.features(), 1);
        // He keeps what he has on, and has it on again after that.
        assert_eq!(worn.part(Part::Face), look.part(Part::Face));
        session.dress(Dress::Tab(Tab::FacialHair));
        let fitted_face = |game: &GameSession| {
            game.wardrobe
                .as_ref()
                .unwrap()
                .fitted(&game.settings.look)
                .part(Part::Face)
                .style
        };
        assert_eq!(fitted_face(&session), 0);
        press(&mut session, |a| a.right = true);
        let mut beard = worn;
        beard.part_mut(Part::Face).style = 1;
        assert_eq!(session.settings.look, beard);
        assert_eq!(fitted_face(&session), 1);
        assert_eq!(Look::from_code(&beard.code()).unwrap(), beard);
        press(&mut session, |a| a.action_y = true);
        session.dress(Dress::Tab(Tab::Body));
        let room = session.wardrobe.as_ref().unwrap();
        assert_eq!(session.settings.look, worn);
        assert_eq!(room.fitted(&worn), worn);
        assert!(room.wanted().away == whole);
    }

    #[test]
    fn hair_preview_lifts_the_helmet_without_changing_the_outfit() {
        let mut game = open();
        let worn = game.settings.look;
        game.dress(Dress::Tab(Tab::Part(Part::Hair)));
        let shown = game.wardrobe.as_ref().unwrap().fitted(&worn);
        assert_ne!(shown.part(Part::Headwear), worn.part(Part::Headwear));
        assert_eq!(shown.part(Part::Hair), worn.part(Part::Hair));
        game.dress(Dress::Tab(Tab::Part(Part::Headwear)));
        assert_eq!(game.wardrobe.as_ref().unwrap().fitted(&worn), worn);
        assert_eq!(game.settings.look, worn);
    }

    #[test]
    fn pole_variants_do_not_trap_outfit_history() {
        // Older saves can contain the same outfit with different poles.
        let first = presets()[0].look;
        let mut variant = first;
        variant.part_mut(Part::Poles).style = 1;
        let next = presets()[1].look;
        assert_ne!(first, variant);
        let codes = vec![first.code(), variant.code(), next.code()];
        let mut history = Outfits::from(codes.clone());
        assert_eq!(history.browse(variant, true), Some(next));
        assert_eq!(history.browse(next, false), Some(first));
        assert_eq!(history.position(variant), (0, 2));
        assert_eq!(history.position(next), (1, 2));
        history.keep(variant);
        assert_eq!(Vec::<String>::from(history), codes);

        let mut fresh = Outfits::default();
        fresh.keep(first);
        fresh.keep(variant);
        assert_eq!(fresh.position(variant), (0, 1));
        assert_eq!(Vec::<String>::from(fresh), [first.code()]);
    }

    #[test]
    fn an_older_build_reads_everybody_and_keeps_a_close_match() {
        let mut fine = Look::random(200);
        fine.sculpt.set_place(0, 33);
        let mut full = Outfits::default();
        for i in 1..Outfits::CAPACITY as u64 {
            full.keep(Look::random(i));
        }
        full.keep(fine);
        let codes: Vec<String> = full.clone().into();
        assert_eq!(Outfits::from(codes.clone()), full);

        // What the builds before F3 do with the list, and write back.
        let read = |code: &&String| code.starts_with("F1") || code.starts_with("F2");
        let last = codes.len().saturating_sub(Outfits::CAPACITY);
        let old: Vec<String> = codes.iter().skip(last).filter(read).cloned().collect();
        assert_eq!(old.len(), Outfits::CAPACITY);
        let back = Outfits::from(old);
        assert_eq!(back.saved.len(), Outfits::CAPACITY);
        assert_eq!(back.saved.last(), Some(&fine.close_match()));
    }

    #[test]
    fn a_damaged_close_match_takes_nobody_along() {
        let mut fine = Look::random(200);
        fine.sculpt.set_place(0, 9);
        let mut full = Outfits::default();
        for look in [Look::random(1), fine, Look::random(2)] {
            full.keep(look);
        }
        let codes: Vec<String> = full.clone().into();
        assert!(codes[0].starts_with("F3"));
        let mut broken = codes.clone();
        let at = codes.iter().position(|c| *c == fine.close_match().code());
        broken[at.unwrap()].pop();
        let cut = codes[..1].to_vec();
        for (list, count) in [(broken, 3), (cut, 1)] {
            let back = Outfits::from(list);
            assert_eq!(back.saved.len(), count);
            assert!(back.saved.contains(&fine));
        }
    }

    #[test]
    fn somebody_and_their_close_match_keep_their_places() {
        let plain = Look::random(1);
        let mut fine = plain;
        fine.sculpt.set_place(0, 9);
        let plain = fine.close_match();
        let mut finer = fine;
        finer.body.set_place(0, fine.body.places()[0] + 1);
        assert_eq!(finer.close_match(), plain);
        let other = Look::random(2);
        for saved in [
            vec![plain, other, fine],
            vec![fine, other, plain],
            vec![fine, plain, finer],
            vec![finer, other, plain, fine],
        ] {
            let mut list = Outfits {
                saved: saved.clone(),
                ..Default::default()
            };
            list.index_choices();
            let codes: Vec<String> = list.clone().into();
            assert_eq!(Outfits::from(codes.clone()), list);
            // Nobody is lost with any single entry, except whose only one it is.
            for i in 0..codes.len() {
                let mut broken = codes.clone();
                broken[i].pop();
                let back = Outfits::from(broken).saved;
                for look in &saved {
                    let only = codes.iter().filter(|c| Look::from_code(c) == Ok(*look));
                    let full = only.clone().any(|c| Look::is_full_code(c));
                    let hit = Look::from_code(&codes[i]) == Ok(*look);
                    assert!(back.contains(look) || hit && (full || only.count() == 1));
                }
            }
        }
    }

    #[test]
    fn the_other_arrow_takes_back_a_step() {
        for tab in [Tab::Body, Tab::Sculpt(FacePage::Shape)] {
            let mut game = open();
            game.dress(Dress::Tab(tab));
            let row = tab
                .rows()
                .iter()
                .position(|r| r.is_slider() || matches!(r, Row::Sculpt(_)));
            game.dress(Dress::Focus(row.unwrap()));
            let mut go = |right: bool| {
                let way = if right { DVec2::X } else { -DVec2::X };
                let actions = MenuActions {
                    right,
                    left: !right,
                    ..Default::default()
                };
                game.step_wardrobe(DT, way, actions);
                game.settings.look
            };
            let first = go(true);
            let second = go(false);
            let third = go(true);
            assert_ne!(first, second, "{tab:?}");
            assert_eq!(first, third, "{tab:?}");
        }
    }

    #[test]
    fn a_rolled_face_keeps_the_exact_balance() {
        let balance = Feature::Balance as usize;
        for place in [-36, 1, 36] {
            let mut look = Look::random(4);
            look.sculpt.set_place(balance, place);
            look.sculpt.set_place(Feature::Jaw as usize, 5);
            look.sculpt.set_place(Feature::Nose as usize, 33);
            for seed in 0..20 {
                let rolled = look.random_face(seed);
                assert_eq!(rolled.sculpt.place(balance), Some(place));
                let mut rest = rolled;
                rest.sculpt.set_level(balance, 0);
                assert!(!rest.has_detail(), "seed {seed}");
            }
        }
    }

    #[test]
    fn a_skier_with_finer_steps_is_edited_on_from_there_after_a_reload() {
        let mut game = open();
        let jaw = Feature::Jaw as usize;
        game.settings.look.sculpt.set_place(jaw, 7);
        game.settings.look.body.set_place(0, 33);
        let text = game.settings.to_ron().unwrap();
        game.settings = UserSettings::from_ron_recover(&text);
        assert_eq!(game.settings.look.body.places()[0], 33);
        game.dress(Dress::Tab(Tab::Sculpt(FacePage::Jaw)));
        game.dress(Dress::Focus(1));
        press(&mut game, |a| a.right = true);
        assert_eq!(game.settings.look.sculpt.place(jaw), Some(8));
    }

    #[test]
    fn outfit_history_is_bounded_and_skips_a_broken_code() {
        let mut history = Outfits::default();
        for i in 1..=125 {
            history.keep(Look::random(i));
        }
        assert_eq!(history.position(Look::random(26)), (0, Outfits::CAPACITY));
        let mut saved: Vec<String> = history.into();
        let mut expected = saved.clone();
        expected.remove(1);
        saved[1] = String::from("?");
        let read = Outfits::from(saved);
        assert_eq!(read.position(Look::random(28)), (1, Outfits::CAPACITY - 1));
        assert_eq!(Vec::<String>::from(read), expected);
    }

    /// A game from before the new skiers saved the two codes. Between them is what a hand or
    /// a broken disk can leave, up to the end of a file that was cut off.
    #[test]
    fn what_is_no_code_costs_no_other_outfit() {
        use crate::settings::UserSettings;
        let first = "F1ZZMhxwAAGFEASijEKLgBFt1ICim4gMJSICGFEXC0gArhhlMoJAYUIew";
        let last = "F1ZYAxzyAYCAFAXDDABRAEAAQZAQUUAKIMAGFCADCvAABhSAQwhAQYMLg";
        for odd in [
            "5",
            "\"F1?\"",
            "(a: 1)",
            "@",
            "",
            "5 6",
            "99999999999999999999999999",
            "\"a\\q\"",
            "\"open",
            "(",
            "]",
        ] {
            for end in ["])", ""] {
                let src = format!("(fov: 71.0, outfits: [\"{first}\", {odd}, \"{last}\"{end}");
                let read = UserSettings::from_ron_recover(&src);
                assert_eq!(read.view.fov, 71., "{src}");
                let kept: Vec<String> = read.outfits.clone().into();
                assert_eq!(kept, [first, last], "{src}");
                let again = UserSettings::from_ron_recover(&read.to_ron().unwrap());
                assert_eq!(again, read);
            }
        }
    }

    #[test]
    fn a_code_dresses_the_skier_and_a_broken_one_changes_nothing() {
        let mut session = open();
        let friend = Look::random(77);
        let dressed = with_poles(friend, session.settings.look);
        session.wear_code(&format!("  {}\n", friend.code()));
        assert_eq!(session.settings.look, dressed);
        let long = "F1".repeat(5000);
        for bad in ["", "F1", "hello", "\u{1F3BF}\u{0}", long.as_str()] {
            session.wear_code(bad);
            assert_eq!(session.settings.look, dressed, "{bad:.20}");
        }
        session.dress(Dress::Undo);
        assert_ne!(session.settings.look, dressed);
    }
}
