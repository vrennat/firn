//! Opt-in gamepad output. The browser owns the chooser and device lifetime.
//! Keep the same complete reports, force scales and handedness as on Windows.
use super::{EDGE, HapticFrame, Output, SONY, STANDARD};
use wasm_bindgen::prelude::*;
use web_sys::Gamepad;

#[wasm_bindgen(module = "/src/haptics/dualsense/browser.js")]
extern "C" {
    fn supported() -> bool;
    fn status() -> String;
    fn toggle(vendor: u16, standard: u16, edge: u16);
    fn route(pad: &JsValue) -> usize;
    #[wasm_bindgen(js_name = canRumble)]
    pub(crate) fn can_rumble(pad: &Gamepad) -> bool;
    pub(crate) fn resetting(promise: &JsValue, index: u32);
    fn submit(report: &[u8], quiet: &[u8]);
    pub(crate) fn release();
}

/// Only a direct interaction in Controls may open the browser's chooser.
pub(crate) fn action() -> Option<String> {
    supported().then(status)
}

pub(crate) fn available() -> bool {
    supported()
}

pub(crate) fn connect() {
    toggle(SONY, STANDARD, EDGE);
}

pub(crate) fn select(pad: Option<&Gamepad>) -> usize {
    route(pad.map_or(&JsValue::UNDEFINED, AsRef::as_ref))
}

pub(crate) fn drive(frame: HapticFrame, size: usize, sequence: &mut u8) -> bool {
    let output = Output::from_frame(frame);
    if output == Output::QUIET || !matches!(size, 48 | 63 | 64 | 78) {
        release();
        return false;
    }
    // Reserve a release packet for a pause, lost focus or a missed frame.
    // The page can send it even if no further game frame arrives.
    let mut report = [0; 78];
    let mut quiet = [0; 78];
    output.write(&mut report[..size], *sequence);
    Output::QUIET.write(&mut quiet[..size], sequence.wrapping_add(1));
    *sequence = sequence.wrapping_add(2);
    submit(&report[..size], &quiet[..size]);
    true
}
