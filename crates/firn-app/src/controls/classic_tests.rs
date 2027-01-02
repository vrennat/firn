use super::{tests::test_controls, *};

/// Everything the game reads from a pad and the keyboard, in one number.
fn fingerprint(layout: SkiControls) -> u64 {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut c = test_controls(HashSet::new());
    let mut pad = PadSnapshot::default();
    let mut options = InputOptions::default();
    for frame in 0..20_000 {
        // Hold most things for a few frames, as a hand does.
        let mut axis = |now: f64, low: f64| match next() % 12 {
            0 => 0.,
            1 => 1.,
            2 => low,
            3 | 4 => low + (1. - low) * (next() % 1000) as f64 / 999.,
            _ => now,
        };
        for x in [&mut pad.lx, &mut pad.ly, &mut pad.rx, &mut pad.ry] {
            *x = axis(*x, -1.);
        }
        for x in [&mut pad.lt, &mut pad.rt] {
            *x = axis(*x, 0.);
        }
        let bits = next() & next() & next();
        for (i, button) in [
            &mut pad.south,
            &mut pad.west,
            &mut pad.north,
            &mut pad.east,
            &mut pad.lb,
            &mut pad.rb,
            &mut pad.right_click,
            &mut pad.dpad_up,
            &mut pad.dpad_down,
            &mut pad.dpad_left,
            &mut pad.dpad_right,
        ]
        .into_iter()
        .enumerate()
        {
            *button = bits >> i & 1 != 0;
        }
        if frame % 7 == 0 {
            let bits = next();
            options = InputOptions {
                layout,
                riding: bits & 7 != 0,
                aloft: bits & 24 == 0,
                soaring: bits & 56 == 0,
                backwards: bits & 64 != 0,
                framing: bits & 896 == 0,
                ski_edge: (bits >> 10 & 255) as f64 / 128. - 1.,
                ..Default::default()
            };
            let keys = [KeyW, KeyA, KeyS, KeyD, KeyE, Space, ShiftLeft, ArrowLeft];
            let key = keys[(bits >> 20 & 7) as usize];
            c.key_event(key, bits >> 24 & 3 == 0);
        }
        c.last_device = InputDevice::Gamepad;
        let out = c.frame_with_pad(pad, 1. / 60., options);
        for byte in format!("{out:?}").bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

/// Classic is what most players learned. A change here is a change to their hands.
#[test]
fn classic_sends_exactly_the_same_inputs() {
    assert_eq!(fingerprint(SkiControls::Classic), 4_744_347_907_203_442_785);
    // The same hands on the other layout do read differently.
    assert_ne!(
        fingerprint(SkiControls::Advanced),
        fingerprint(SkiControls::Classic)
    );
}

#[test]
fn a_firm_diagonal_throws_a_spin_and_a_flip_in_both_layouts() {
    for layout in [SkiControls::Classic, SkiControls::Advanced] {
        for (x, y) in [(0.59, 0.80), (-0.70, 0.70), (0.80, -0.59)] {
            let mut c = test_controls(HashSet::new());
            let pad = PadSnapshot {
                lx: x,
                ly: y,
                ..Default::default()
            };
            let air = InputOptions {
                layout,
                riding: true,
                aloft: true,
                ..Default::default()
            };
            let a = c.frame_with_pad(pad, 1. / 60., air).0;
            let [spin, flip] = [a.steer() * x.signum(), a.stance() * y.signum()];
            let small = spin.min(flip);
            assert!(small > 0.6 && small > 0.8 * spin.max(flip), "{layout:?}");
        }
    }
}
