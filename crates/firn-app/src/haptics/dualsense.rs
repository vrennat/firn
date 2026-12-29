//! Controller output shared by DualSense and DualSense Edge. The game already
//! owns input through gilrs. These are output reports only, with no changes to
//! pairing, audio routing, microphone, lights or player number.
//!
//! Common report layout and transport lengths:
//! https://github.com/Lelisvaldo/godot-dualsense-native/blob/main/docs/PROTOCOL.md
//! https://github.com/torvalds/linux/blob/master/drivers/hid/hid-playstation.c
//! Adaptive trigger zone format: https://gist.github.com/Nielk1/6d54cc2c00d2201ccb8c2720ad7538db

use super::{mix::HapticFrame, triggers::TriggerFeel};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(super) use windows::Pad;

const SONY: u16 = 0x054c;
const STANDARD: u16 = 0x0ce6;
const EDGE: u16 = 0x0df2;

pub(super) fn product(vendor: Option<u16>, model: Option<u16>) -> Option<u16> {
    model.filter(|p| vendor == Some(SONY) && matches!(*p, STANDARD | EDGE))
}

const OFF: [u8; 11] = [5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// Zones have a separate enable mask. The smallest nonzero force has
/// magnitude bits 000, so encoding a zero force as enabled would still pull.
fn effect(feel: TriggerFeel) -> [u8; 11] {
    let (mode, start, end, hz) = match feel {
        TriggerFeel::Firm([a, b]) if a.is_finite() && b.is_finite() => (0x21, a, b, 0),
        TriggerFeel::Shake(a, f) if a.is_finite() && f.is_finite() && f >= 1. => {
            (0x26, a, a, f.round().min(255.) as u8)
        }
        _ => return OFF,
    };
    let (start, end) = (start.clamp(0., 1.), end.clamp(0., 1.));
    let mut mask = 0u16;
    let mut powers = 0u32;
    // Leave the trigger loose at rest, including the bite point for a vibration.
    for zone in 1..=9 {
        let strength = start + (end - start) * ((zone - 1) as f32 / 8.);
        let step = (8. * strength).round() as u32;
        if step > 0 {
            mask |= 1 << zone;
            powers |= (step.min(8) - 1) << (3 * zone);
        }
    }
    if mask == 0 {
        return OFF;
    }
    let mut bytes = [0; 11];
    bytes[0] = mode;
    bytes[1..3].copy_from_slice(&mask.to_le_bytes());
    bytes[3..7].copy_from_slice(&powers.to_le_bytes());
    bytes[9] = hz;
    bytes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Output {
    fast: u8,
    slow: u8,
    triggers: [[u8; 11]; 2],
}
impl Output {
    const QUIET: Self = Self {
        fast: 0,
        slow: 0,
        triggers: [OFF; 2],
    };

    fn from_frame(frame: HapticFrame) -> Self {
        let band = |a: f32, b: f32| {
            let level = (a + b) * 0.5;
            if !level.is_finite() || level < 0.01 {
                0
            } else {
                (level.min(1.) * 255.).round() as u8
            }
        };
        Self {
            fast: band(frame.left.high, frame.right.high),
            slow: band(frame.left.low, frame.right.low),
            triggers: frame.triggers.map(effect),
        }
    }

    /// The classic compatible vibration flags work on early and recent firmware.
    /// The wire layout is right before left, opposite the simulation.
    fn write(self, bytes: &mut [u8], sequence: u8) -> bool {
        bytes.fill(0);
        let offset = match bytes.len() {
            48 | 63 | 64 => {
                bytes[0] = 0x02;
                1
            }
            78 | 547 => {
                bytes[..3].copy_from_slice(&[0x31, (sequence & 15) << 4, 0x10]);
                3
            }
            _ => return false,
        };
        let common = &mut bytes[offset..][..47];
        common[0] = 0x0f;
        common[2] = self.fast;
        common[3] = self.slow;
        common[10..21].copy_from_slice(&self.triggers[1]);
        common[21..32].copy_from_slice(&self.triggers[0]);
        if offset == 3 {
            // Windows sizes the buffer to the longest report on this interface.
            // Only the first 78 bytes belong to Bluetooth report 0x31.
            let mut crc = crc32fast::Hasher::new();
            crc.update(&[0xa2]);
            crc.update(&bytes[..74]);
            bytes[74..78].copy_from_slice(&crc.finalize().to_le_bytes());
        }
        true
    }
}

// If an animation frame stalls or the player pauses, never replay a queue of old
// effects. The HID writer owns the device and sends a release without waiting
// for the next game frame.
use std::time::{Duration, Instant};

const EXPIRE: Duration = Duration::from_millis(120);

#[derive(Default)]
struct Mailbox {
    latest: Option<(Instant, Output)>,
    closing: bool,
}
impl Mailbox {
    fn submit(&mut self, now: Instant, next: Output) {
        self.latest = (next != Output::QUIET).then_some((now, next));
    }
    fn current(&self, now: Instant) -> Output {
        match self.latest {
            Some((at, value)) if !self.closing && now.saturating_duration_since(at) < EXPIRE => {
                value
            }
            _ => Output::QUIET,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::mix::SideRumble;
    use super::*;
    #[test]
    fn only_sony_dualsense_gamepads_qualify() {
        for p in [STANDARD, EDGE] {
            assert_eq!(product(Some(SONY), Some(p)), Some(p));
            assert_eq!(product(Some(0x045e), Some(p)), None);
        }
        for p in [None, Some(0x05c4), Some(0x09cc)] {
            assert_eq!(product(Some(SONY), p), None);
        }
        assert_eq!(product(None, Some(STANDARD)), None);
    }

    #[test]
    fn transfer_reaches_the_first_active_trigger_zone_in_both_directions() {
        use crate::haptics::{HapticsConfig, mix::HapticMix};
        use firn_sim::snapshot::{SkiSnap, SkierMode, Snapshot};

        let first_zone = |bytes: [u8; 11]| {
            assert_eq!(bytes[0], 0x21);
            if bytes[1] & 2 == 0 {
                0
            } else {
                1 + ((bytes[3] >> 3) & 7)
            }
        };
        let cfg = HapticsConfig::default();
        for hz in [30, 60, 120, 240] {
            let mut mix = HapticMix::new();
            mix.set_triggers(true, 1.);
            let mut s = Snapshot {
                mode: SkierMode::Skiing,
                skis: [SkiSnap {
                    attached: true,
                    side_force: 120.,
                    hardness: 0.52,
                    ..Default::default()
                }; 2],
                ..Default::default()
            };
            for outside in [0, 1, 0] {
                s.skis[outside].load = 500.;
                s.skis[1 - outside].load = 240.;
                // After 100 ms, compare the device's eight force steps,
                // including the inactive-zone mask.
                let mut frame = HapticFrame::ZERO;
                for _ in 0..hz / 10 {
                    frame = mix.step(&s, 1. / hz as f32, &cfg, Some(0.85));
                }
                let force = Output::from_frame(frame).triggers.map(first_zone);
                assert!(force[outside] > force[1 - outside], "{hz} Hz: {force:?}");
            }
        }
    }

    fn played() -> Output {
        Output::from_frame(HapticFrame {
            left: SideRumble { low: 1., high: 0. },
            right: SideRumble { low: 0., high: 0.5 },
            triggers: [
                TriggerFeel::Firm([0.125, 1.]),
                TriggerFeel::Shake(0.50, 52.),
            ],
        })
    }

    #[test]
    fn usb_distinguishes_left_ski_load_from_right_ski_chatter() {
        let mut bytes = [255; 63];
        assert!(played().write(&mut bytes, 0));
        assert_eq!(bytes[..5], [2, 15, 0, 64, 128]);
        assert_eq!(bytes[11..14], [0x26, 254, 3]);
        assert_eq!(bytes[20], 52);
        assert_eq!(bytes[22..25], [0x21, 254, 3]);
        let powers = u32::from_le_bytes(bytes[25..29].try_into().unwrap());
        let force = |i: u32| (powers >> (3 * i)) & 7u32;
        assert_eq!((force(1), force(9)), (0, 7));
        assert!((1..9).all(|i| force(i) <= force(i + 1)));
        assert_eq!(&bytes[5..11], &[0; 6]);
        assert!(bytes[33..].iter().all(|&b| b == 0));
    }

    #[test]
    fn bluetooth_crc_covers_the_selected_report_and_skips_hid_padding() {
        let mut short = [0; 78];
        let mut full = [255; 547];
        assert!(Output::QUIET.write(&mut short, 17));
        assert!(Output::QUIET.write(&mut full, 1));
        assert_eq!(&full[..78], &short);
        assert!(full[78..].iter().all(|&v| v == 0));
        assert_eq!(&short[..7], &[0x31, 0x10, 0x10, 15, 0, 0, 0]);
        assert_eq!(&short[13..24], &OFF);
        assert_eq!(&short[24..35], &OFF);
        // Fixed reference generated independently with zlib.
        assert_eq!(&short[74..], &[54, 4, 131, 251]);
        assert!(played().write(&mut full, 1));
        assert_ne!(&full[74..78], &short[74..]);
        assert_eq!(full[13], 0x26);
        assert_eq!(full[24], 0x21);
    }

    #[test]
    fn output_expires_on_stalls_and_cannot_replay_after_release() {
        let now = Instant::now();
        let mut slot = Mailbox::default();
        assert_eq!(slot.current(now), Output::QUIET);
        slot.submit(now, played());
        assert_eq!(slot.current(now + EXPIRE / 2), played());
        assert_eq!(slot.current(now + EXPIRE), Output::QUIET);
        slot.submit(now, played());
        slot.submit(now, Output::QUIET);
        assert_eq!(slot.current(now), Output::QUIET);
        slot.submit(now, played());
        slot.closing = true;
        assert_eq!(slot.current(now), Output::QUIET);
    }

    #[test]
    fn release_clears_both_triggers_and_motors_even_after_a_strong_effect() {
        assert_eq!(Output::from_frame(HapticFrame::ZERO), Output::QUIET);
        for n in [48, 63, 64, 78, 547] {
            let mut buf = vec![255; n];
            assert!(played().write(&mut buf, 2));
            assert!(Output::QUIET.write(&mut buf, 3));
            let start = if n < 78 { 1 } else { 3 };
            let mut expected = [0; 47];
            expected[0] = 15;
            expected[10] = 5;
            expected[21] = 5;
            assert_eq!(&buf[start..start + 47], &expected);
        }
        for n in [0, 8, 47, 77, 79, 548] {
            assert!(!played().write(&mut vec![0; n], 4));
        }
        for value in [0., -0.5, f32::NAN, f32::INFINITY] {
            assert_eq!(effect(TriggerFeel::Firm([value, value])), OFF);
            assert_eq!(effect(TriggerFeel::Shake(value, 72.)), OFF);
            assert_eq!(effect(TriggerFeel::Shake(1., value)), OFF);
        }
    }
}
