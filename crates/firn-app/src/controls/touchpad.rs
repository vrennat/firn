//! Windows Gaming Input sometimes exposes a Sony pad as a standard Gamepad.
//! That view has no touchpad button. Read just the click from its raw view.
//! https://learn.microsoft.com/windows/uwp/gaming/raw-game-controller

use super::sony_click;
use windows::Gaming::Input::{GameControllerSwitchPosition, RawGameController};

struct Reader {
    device: RawGameController,
    model: u16,
    index: usize,
    buttons: Vec<bool>,
    switches: Vec<GameControllerSwitchPosition>,
    axes: Vec<f64>,
}

impl Reader {
    fn new(device: RawGameController) -> Option<Self> {
        let model = device.HardwareProductId().ok()?;
        let index = sony_click(device.HardwareVendorId().ok(), Some(model))?;
        let buttons = device.ButtonCount().ok()?;
        let switches = device.SwitchCount().ok()?;
        let axes = device.AxisCount().ok()?;
        if !(index as i32 + 1..=128).contains(&buttons)
            || !(0..=16).contains(&switches)
            || !(0..=64).contains(&axes)
        {
            return None;
        }
        Some(Self {
            device,
            model,
            index,
            buttons: vec![false; buttons as usize],
            switches: vec![GameControllerSwitchPosition::Center; switches as usize],
            axes: vec![0.; axes as usize],
        })
    }

    fn click(&mut self) -> bool {
        self.device
            .GetCurrentReading(&mut self.buttons, &mut self.switches, &mut self.axes)
            .is_ok()
            && self.buttons[self.index]
    }
}

#[derive(Default)]
pub(super) struct Pads {
    readers: Option<Vec<Reader>>,
}

impl Pads {
    pub fn reset(&mut self) {
        self.readers = None;
    }

    pub fn click(&mut self, vendor: Option<u16>, model: Option<u16>) -> bool {
        if sony_click(vendor, model).is_none() {
            return false;
        }
        let readers = self.readers.get_or_insert_with(|| {
            let Ok(devices) = RawGameController::RawGameControllers() else {
                return Vec::new();
            };
            (0..devices.Size().unwrap_or(0))
                .filter_map(|i| Reader::new(devices.GetAt(i).ok()?))
                .collect()
        });
        // A gilrs id carries no WGI device path. Keep the ordinary events
        // for identical pairs instead of assigning one skier another's click.
        let mut devices = readers.iter_mut().filter(|r| Some(r.model) == model);
        let Some(first) = devices.next() else {
            return false;
        };
        devices.next().is_none() && first.click()
    }
}
