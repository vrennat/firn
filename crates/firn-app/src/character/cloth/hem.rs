//! Fit the rings that swing in the wind beside the jacket mesh. The wardrobe
//! and the run each have an animator. Both can use the same fit.

use super::{COLUMNS, Look, Part, ROWS, people};
use crate::character::look::Body;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Cut(Body, u8, u8);

impl Cut {
    pub fn of(look: &Look) -> Self {
        Self(
            look.body,
            look.part(Part::Jacket).style,
            look.part(Part::Pack).style,
        )
    }
}

/// The same layout in both browser instances. A tucked jacket has no rings.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Point {
    pub p: Vec3,
    pub out: Vec3,
    pub hold: people::Hold,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct Hem {
    pub(super) rings: [[Point; COLUMNS]; ROWS + 1],
    pub(super) span: [f32; 2],
}

impl Hem {
    pub fn make(look: &Look) -> Option<Self> {
        let (rings, span) = people::skirt::<COLUMNS, { ROWS + 1 }>(look)?;
        let rings = rings.map(|r| {
            r.map(|h| Point {
                p: h.p,
                out: h.out,
                hold: h.hold,
            })
        });
        Some(Self { rings, span })
    }
}

type Fits = Vec<(Cut, Option<Arc<Hem>>)>;
thread_local! {
    // Still pictures and tests have no worker. They fit the rings at once.
    static FITS: RefCell<Option<Fits>> = const { RefCell::new(None) };
}

pub fn live() {
    FITS.set(Some(Vec::new()));
}

pub fn deliver(look: &Look, hem: Option<Hem>) {
    FITS.with_borrow_mut(|fits| {
        let Some(fits) = fits else { return };
        let cut = Cut::of(look);
        fits.retain(|entry| entry.0 != cut);
        if fits.len() == 16 {
            fits.remove(0);
        }
        fits.push((cut, hem.map(Arc::new)));
    });
}

/// An absent entry is still being made. An entry without rings is tucked in.
pub(super) fn ready(cut: Cut) -> Option<Option<Arc<Hem>>> {
    FITS.with_borrow(|fits| {
        fits.as_ref()?
            .iter()
            .rev()
            .find(|e| e.0 == cut)
            .map(|e| e.1.clone())
    })
}

pub(super) fn fitting(look: &Look) -> (Option<Cut>, Option<Arc<Hem>>) {
    if FITS.with_borrow(Option::is_none) {
        return (None, Hem::make(look).map(Arc::new));
    }
    let cut = Cut::of(look);
    match ready(cut) {
        Some(hem) => (None, hem),
        None => (Some(cut), None),
    }
}
