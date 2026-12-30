//! One drawing and one measurement per physical control. Combinations use
//! the same parts in the guide, in clickable rows and over the snow.
use super::{InputDevice, PadStyle, PromptGlyph, UiTheme};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Directions {
    All,
    Across,
    Vertical,
    Left,
    Right,
    Down,
    Up,
    Flick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaceButton {
    South,
    East,
    West,
    North,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Key(&'static str),
    Arrows(Directions),
    Wasd,
    RightDrag,
    Dpad(Directions),
    Touchpad,
    Stick(&'static str, Directions),
    StickClick(&'static str),
    Shoulder(&'static str),
    Trigger(&'static str),
    Menu,
    #[cfg(not(target_arch = "wasm32"))]
    View,
    Face(FaceButton),
    Unbound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Binding {
    One(Button),
    Pair(Button, Button),
    Chord(Button, Button),
}

impl PromptGlyph {
    fn binding(self, device: InputDevice, pad: PadStyle) -> Binding {
        use Binding::*;
        use Button::*;
        use Directions::*;
        if device == InputDevice::KeyboardMouse {
            return match self {
                Self::Confirm => One(Key("Enter")),
                Self::Back | Self::Pause => One(Key("Esc")),
                Self::ActionX => One(Key("X")),
                Self::HoldRestart | Self::TapRestart => One(Key("R")),
                Self::ActionY => One(Key("Y")),
                Self::SetPin => One(Key("P")),
                Self::Tabs => Pair(Key("Q"), Key("E")),
                Self::PrevShot => One(Key("Q")),
                Self::NextShot => One(Key("E")),
                Self::PrevOutfit => One(Key("[")),
                Self::NextOutfit => One(Key("]")),
                Self::Navigate | Self::Orbit | Self::Grab => One(Arrows(All)),
                Self::Horizontal | Self::Scrub | Self::MapTurn => One(Arrows(Across)),
                Self::Vertical => One(Arrows(Vertical)),
                Self::SettingUp => One(Arrows(Up)),
                Self::SettingDown => One(Arrows(Down)),
                Self::Fullscreen => One(Key("F11")),
                Self::Volume => Pair(Key("-"), Key("=")),
                Self::Fly => One(Wasd),
                Self::Zoom => Pair(Key("Space"), Key("Shift")),
                Self::Camera | Self::ReplayView => One(Key("C")),
                Self::ReplayStep => Pair(Key(","), Key(".")),
                Self::PhotoGrid | Self::MapStart => One(Key("G")),
                Self::PhotoFine => One(Key("Z")),
                Self::PhotoReset => One(Key("R")),
                Self::PhotoTools => One(Key("H")),
                Self::PhotoFov => Pair(Key("["), Key("]")),
                Self::SlowMo => One(Key("T")),
                Self::FreeOrbit => One(Key("O")),
                #[cfg(not(target_arch = "wasm32"))]
                Self::Feedback => One(Key("F")),
                Self::Go | Self::Tuck => One(Key("W")),
                Self::Slow => Pair(Key("S"), Key("Shift")),
                Self::Switch | Self::PhotoMode => One(Key("V")),
                Self::Turn | Self::Spin => Pair(Key("A"), Key("D")),
                Self::Flip => Pair(Key("S"), Key("W")),
                Self::Pop => One(Key("Space")),
                Self::Shift
                | Self::BothTurn
                | Self::BothPop
                | Self::BothStand
                | Self::LeftPivot
                | Self::LeftGrab
                | Self::RightSpin
                | Self::RightFlip
                | Self::SkiLead
                | Self::Pressure => One(Unbound),
                Self::MountainMap => One(Key("M")),
                Self::MapRuns => One(Arrows(Vertical)),
                Self::MapSkier => One(Key("N")),
                Self::Gondola => One(Key("L")),
                Self::Stand => One(Key("E")),
                Self::Look => Pair(Arrows(All), RightDrag),
                Self::LookBehind => One(Key("B")),
            };
        }
        let [lb, rb, lt, rt] = match pad {
            PadStyle::Xbox => ["LB", "RB", "LT", "RT"],
            PadStyle::PlayStation => ["L1", "R1", "L2", "R2"],
        };
        match self {
            Self::Confirm => One(Face(FaceButton::South)),
            Self::Back => One(Face(FaceButton::East)),
            Self::ActionX
            | Self::HoldRestart
            | Self::TapRestart
            | Self::SlowMo
            | Self::PhotoTools => One(Face(FaceButton::West)),
            Self::ActionY | Self::SetPin | Self::FreeOrbit => One(Face(FaceButton::North)),
            Self::Pause | Self::PhotoReset => One(Menu),
            Self::MapSkier => One(StickClick(match pad {
                PadStyle::Xbox => "LS",
                PadStyle::PlayStation => "L3",
            })),
            Self::MapStart | Self::LookBehind => One(StickClick(match pad {
                PadStyle::Xbox => "RS",
                PadStyle::PlayStation => "R3",
            })),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Feedback => One(View),
            Self::Tabs => Pair(Shoulder(lb), Shoulder(rb)),
            Self::PrevShot => One(Shoulder(lb)),
            Self::NextShot | Self::Camera => One(Shoulder(rb)),
            Self::PrevOutfit | Self::Slow => One(Trigger(lt)),
            Self::NextOutfit | Self::Go => One(Trigger(rt)),
            Self::Zoom | Self::Pressure => Pair(Trigger(lt), Trigger(rt)),
            Self::BothTurn => Chord(Stick("L", Across), Stick("R", Across)),
            Self::BothPop => Chord(Stick("L", Flick), Stick("R", Flick)),
            Self::BothStand => Chord(Stick("L", Up), Stick("R", Up)),
            Self::Tuck => One(Stick("R", Down)),
            Self::LeftGrab => One(Stick("L", All)),
            Self::RightFlip => One(Stick("R", Vertical)),
            Self::SkiLead => Chord(Stick("L", Up), Stick("R", Down)),
            Self::MountainMap if pad == PadStyle::PlayStation => One(Touchpad),
            Self::MountainMap => One(Dpad(Left)),
            Self::MapRuns => One(Dpad(Vertical)),
            Self::MapTurn => One(Stick("R", Across)),
            Self::Gondola => One(Dpad(Right)),
            Self::Navigate => One(Dpad(All)),
            Self::Horizontal | Self::ReplayStep | Self::PhotoFov => One(Dpad(Across)),
            Self::Vertical => One(Dpad(Vertical)),
            Self::ReplayView | Self::SettingUp | Self::PhotoGrid => One(Dpad(Up)),
            Self::Switch | Self::SettingDown | Self::PhotoMode | Self::PhotoFine => One(Dpad(Down)),
            Self::Fullscreen | Self::Volume => One(Unbound),
            Self::Orbit | Self::Grab => One(Stick("R", All)),
            Self::Fly => One(Stick("L", All)),
            Self::Scrub | Self::Turn | Self::Spin | Self::LeftPivot => One(Stick("L", Across)),
            Self::Flip => One(Stick("L", Vertical)),
            Self::Pop => One(Stick("R", Flick)),
            Self::Shift | Self::RightSpin => One(Stick("R", Across)),
            Self::Stand => One(Stick("R", Up)),
            Self::Look => Chord(Shoulder(lb), Stick("R", All)),
        }
    }

    pub(crate) fn width(self, device: InputDevice, pad: PadStyle, scale: f32) -> f32 {
        self.binding(device, pad).width() * scale
    }
}

impl Binding {
    fn width(self) -> f32 {
        match self {
            Self::One(a) => a.width(),
            Self::Pair(a, b) | Self::Chord(a, b) => a.width() + 15. + b.width(),
        }
    }
}

impl Button {
    fn width(self) -> f32 {
        match self {
            Self::Key("Space") => 52.,
            Self::Key("Enter") => 46.,
            Self::Key("Shift") => 41.,
            Self::Key("Esc" | "F11") => 34.,
            Self::Wasd => 49.,
            Self::Arrows(Directions::All) => 43.,
            Self::Arrows(Directions::Up | Directions::Down) => 21.,
            Self::Arrows(_) => 45.,
            Self::Stick(_, Directions::Across) => 42.,
            Self::Stick(_, Directions::Flick) => 56.,
            Self::Stick(_, Directions::All) => 30.,
            Self::Stick(..) => 36.,
            Self::Shoulder(_) => 32.,
            Self::Trigger(_) | Self::Dpad(_) => 26.,
            Self::RightDrag => 34.,
            Self::Touchpad => 39.,
            _ => 23.,
        }
    }
}

pub fn paint_badge(
    painter: &Painter,
    theme: &UiTheme,
    left: Pos2,
    glyph: PromptGlyph,
    device: InputDevice,
    pad: PadStyle,
    scale: f32,
) -> f32 {
    let binding = glyph.binding(device, pad);
    let draw = |button: Button, offset: f32| {
        let center = left + vec2((offset + button.width() / 2.) * scale, 0.);
        Icon {
            painter,
            theme,
            center,
            scale,
        }
        .draw(button, pad);
    };
    match binding {
        Binding::One(a) => draw(a, 0.),
        Binding::Pair(a, b) | Binding::Chord(a, b) => {
            draw(a, 0.);
            draw(b, a.width() + 15.);
            let join = left + vec2((a.width() + 7.5) * scale, 0.);
            let line = |x, y| {
                let d = vec2(x, y) * scale;
                painter.line_segment(
                    [join - d, join + d],
                    Stroke::new(1.35 * scale, theme.text_muted()),
                );
            };
            if matches!(binding, Binding::Chord(..)) {
                line(4., 0.);
                line(0., 4.);
            } else {
                line(1.7, -4.5);
            }
        }
    }
    binding.width() * scale
}

struct Icon<'a> {
    painter: &'a Painter,
    theme: &'a UiTheme,
    center: Pos2,
    scale: f32,
}

impl Icon<'_> {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        self.center + vec2(x, y) * self.scale
    }

    fn stroke(&self, weight: f32, color: Color32) -> Stroke {
        Stroke::new(weight * self.scale, color)
    }

    fn label(&self, at: Pos2, text: &str, size: f32, color: Color32) {
        self.painter.text(
            at,
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(size * self.scale),
            color,
        );
    }

    fn arrow(&self, at: Pos2, direction: egui::Vec2, radius: f32, ink: Color32) {
        let d = direction * radius * self.scale;
        let tip = at + d;
        let back = tip - d * 0.85;
        let side = d.rot90() * 0.7;
        let stroke = self.stroke(1.55, ink);
        self.painter.line_segment([at - d, tip], stroke);
        self.painter
            .add(Shape::line(vec![back - side, tip, back + side], stroke));
    }

    fn key(&self, at: Pos2, w: f32, h: f32) {
        let rect = Rect::from_center_size(at, vec2(w, h) * self.scale);
        let radius = (h * 0.19 * self.scale).round();
        self.painter
            .rect_filled(rect, radius, self.theme.text_muted());
        let mut face = rect;
        face.max.y -= (h * 0.10 * self.scale).max(1.);
        self.painter
            .rect_filled(face, radius, self.theme.text_primary());
    }

    fn draw(&self, button: Button, pad: PadStyle) {
        use Button::*;
        use Directions::*;
        let light = self.theme.text_primary();
        let dark = self.theme.text_dark();
        let p = self.painter;
        let s = self.scale;
        match button {
            Key(name) => {
                self.key(self.center, button.width(), 22.);
                self.label(
                    self.pt(0., -1.),
                    name,
                    if name.len() == 1 { 14. } else { 12.5 },
                    dark,
                );
            }
            Wasd | Arrows(All) => {
                let w = (button.width() - 3.) / 3.;
                for (i, (x, y)) in [(0., -1.), (-1., 0.), (0., 1.), (1., 0.)]
                    .into_iter()
                    .enumerate()
                {
                    let at = self.pt(x * (w + 1.5), if i == 0 { -6.5 } else { 6.5 });
                    self.key(at, w, 12.);
                    let mark = at - vec2(0., 0.5 * s);
                    if button == Wasd {
                        self.label(mark, ["W", "A", "S", "D"][i], 10.5, dark);
                    } else {
                        self.arrow(mark, vec2(x, y), 3.6, dark);
                    }
                }
            }
            Arrows(axis @ (Up | Down)) => {
                self.key(self.center, 21., 21.);
                self.arrow(
                    self.pt(0., -1.),
                    vec2(0., if axis == Up { -1. } else { 1. }),
                    5.4,
                    dark,
                );
            }
            Arrows(axis) => {
                for side in [-1., 1.] {
                    let at = self.pt(12. * side, 0.);
                    self.key(at, 21., 21.);
                    let d = if axis == Across {
                        vec2(side, 0.)
                    } else {
                        vec2(0., side)
                    };
                    self.arrow(at - vec2(0., s), d, 5.4, dark);
                }
            }
            RightDrag => {
                let r = Rect::from_center_size(self.pt(-8., 0.), vec2(15., 22.) * s);
                p.rect(r, 7. * s, dark, self.stroke(1.5, light), StrokeKind::Middle);
                p.rect_filled(
                    Rect::from_min_max(self.pt(-7., -9.), self.pt(-2., -2.)),
                    egui::CornerRadius {
                        ne: (5. * s) as u8,
                        ..Default::default()
                    },
                    light,
                );
                self.arrow(self.pt(10., 0.), vec2(1., 0.), 6., light);
            }
            Face(name) => self.face(name, pad),
            Dpad(axis) => self.dpad(axis),
            Touchpad => {
                let r = Rect::from_center_size(self.center, vec2(36., 19.) * s);
                p.rect(
                    r,
                    4. * s,
                    self.theme.panel_solid(),
                    self.stroke(1.5, light),
                    StrokeKind::Middle,
                );
                for y in [-4., 0., 4.] {
                    for x in -3..=3 {
                        p.circle_filled(self.pt(4. * x as f32, y), 0.8 * s, light);
                    }
                }
            }
            Stick(name, direction) => self.stick(name, direction),
            StickClick(name) => {
                p.circle_filled(self.center, 11. * s, light);
                self.label(self.center, name, 11., dark);
            }
            Shoulder(name) | Trigger(name) => {
                let side = if name.starts_with('L') { 1. } else { -1. };
                let (profile, y): (&[(f32, f32)], _) = if matches!(button, Shoulder(_)) {
                    (
                        &[
                            (-16., 4.),
                            (-15., -1.),
                            (-12., -5.),
                            (-6., -8.),
                            (3., -9.),
                            (13., -9.),
                            (16., -6.),
                            (16., 6.),
                            (14., 9.),
                            (-13., 9.),
                        ],
                        0.,
                    )
                } else {
                    (
                        &[
                            (-12., 9.),
                            (-10., -2.),
                            (-7., -8.),
                            (-3., -11.),
                            (7., -12.),
                            (11., -10.),
                            (12., -6.),
                            (12., 9.),
                            (10., 12.),
                            (-10., 12.),
                        ],
                        2.,
                    )
                };
                p.add(Shape::convex_polygon(
                    profile.iter().map(|&(x, y)| self.pt(x * side, y)).collect(),
                    light,
                    Stroke::NONE,
                ));
                self.label(self.pt(1.3 * side, y), name, 12.5, dark);
            }
            Menu => {
                if pad == PadStyle::Xbox {
                    p.circle_stroke(self.center, 10.5 * s, self.stroke(1.4, light));
                } else {
                    p.rect_filled(
                        Rect::from_center_size(self.pt(0., 5.), vec2(6., 12.) * s),
                        3. * s,
                        light,
                    );
                }
                for i in [-1., 0., 1.] {
                    let y = 3.4 * i - if pad == PadStyle::Xbox { 0. } else { 7. };
                    p.line_segment(
                        [self.pt(-5.2, y), self.pt(5.2, y)],
                        self.stroke(1.55, light),
                    );
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            View if pad == PadStyle::PlayStation => {
                p.rect_filled(
                    Rect::from_center_size(self.pt(0., 5.), vec2(6., 12.) * s),
                    3. * s,
                    light,
                );
                for i in [-1., 0., 1.] {
                    p.line_segment(
                        [self.pt(4. * i, -4.), self.pt(8. * i, -11. + i.abs() * 2.)],
                        self.stroke(1.75, light),
                    );
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            View => {
                for i in [-1., 1.] {
                    let r = Rect::from_center_size(self.pt(3.4 * i, 2.8 * i), vec2(14., 11.) * s);
                    p.rect(
                        r,
                        1. * s,
                        dark,
                        self.stroke(1.65, light),
                        StrokeKind::Middle,
                    );
                }
            }
            Unbound => {
                p.line_segment(
                    [self.pt(-6., 0.), self.pt(6., 0.)],
                    self.stroke(1.3, self.theme.text_muted()),
                );
            }
        }
    }

    fn face(&self, button: FaceButton, pad: PadStyle) {
        use FaceButton::*;
        let p = self.painter;
        let s = self.scale;
        let ink = Color32::from_rgb;
        let (letter, xbox, ps) = match button {
            South => ("A", ink(128, 225, 160), ink(147, 201, 255)),
            East => ("B", ink(255, 134, 129), ink(255, 141, 145)),
            West => ("X", ink(113, 190, 255), ink(248, 166, 226)),
            North => ("Y", ink(255, 211, 110), ink(123, 234, 196)),
        };
        let color = if pad == PadStyle::Xbox { xbox } else { ps };
        p.circle(
            self.center,
            10.6 * s,
            self.theme.panel_solid(),
            self.stroke(1.2, color),
        );
        let line = self.stroke(1.85, color);
        if pad == PadStyle::Xbox {
            return self.label(self.center, letter, 15., color);
        }
        match button {
            South => {
                for d in [-4., 4.] {
                    p.line_segment([self.pt(-4., d), self.pt(4., -d)], line);
                }
            }
            East => {
                p.circle_stroke(self.center, 5.4 * s, line);
            }
            West => {
                p.rect_stroke(
                    Rect::from_center_size(self.center, vec2(9., 9.) * s),
                    0.,
                    line,
                    StrokeKind::Middle,
                );
            }
            North => {
                p.add(Shape::closed_line(
                    vec![self.pt(0., -5.7), self.pt(5.6, 4.1), self.pt(-5.6, 4.1)],
                    line,
                ));
            }
        }
    }

    fn dpad(&self, axis: Directions) {
        use Directions::*;
        for (x, y) in [(0., -1.), (1., 0.), (0., 1.), (-1., 0.)] {
            let active = match axis {
                All => true,
                Across => x != 0.,
                Vertical => y != 0.,
                Left => x < 0.,
                Right => x > 0.,
                Down => y > 0.,
                Up => y < 0.,
                Flick => unreachable!(),
            };
            let ink = if active {
                self.theme.text_primary()
            } else {
                self.theme.text_muted().gamma_multiply(0.46)
            };
            let arm = vec2(x, y) * self.scale;
            let point = |a, b| self.center + arm * a + arm.rot90() * b;
            self.painter.add(Shape::convex_polygon(
                vec![
                    point(1., 0.),
                    point(5., -4.),
                    point(11.5, -4.),
                    point(12.5, -3.),
                    point(12.5, 3.),
                    point(11.5, 4.),
                    point(5., 4.),
                ],
                ink,
                Stroke::NONE,
            ));
            if active {
                self.painter.add(Shape::convex_polygon(
                    vec![point(10.8, 0.), point(7., -2.6), point(7., 2.6)],
                    self.theme.text_dark(),
                    Stroke::NONE,
                ));
            }
        }
    }

    fn stick(&self, side: &str, axis: Directions) {
        use Directions::*;
        let p = self.painter;
        let s = self.scale;
        let light = self.theme.text_primary();
        let dim = self.theme.text_muted();
        let x = match axis {
            All | Across => 0.,
            Flick => -16.,
            _ => -7.,
        };
        let c = self.pt(x, 0.);
        p.circle(c, 10. * s, self.theme.panel_solid(), self.stroke(1.3, dim));
        p.circle_filled(c, 7.9 * s, light);
        self.label(c, side, 12.5, self.theme.text_dark());
        match axis {
            Across => {
                for d in [-1., 1.] {
                    self.arrow(self.pt(16.5 * d, 0.), vec2(d, 0.), 4., light);
                }
            }
            All => {
                for d in [vec2(-1., 0.), vec2(1., 0.), vec2(0., 1.), vec2(0., -1.)] {
                    let at = c + d * (11.8 * s);
                    let perp = d.rot90() * (3. * s);
                    p.add(Shape::convex_polygon(
                        vec![at - perp, at + d * (3. * s), at + perp],
                        light,
                        Stroke::NONE,
                    ));
                }
            }
            Vertical | Up => {
                self.arrow(self.pt(11., 0.), vec2(0., -1.), 7.5, light);
                if axis == Vertical {
                    p.add(Shape::line(
                        vec![self.pt(6., 2.), self.pt(11., 7.5), self.pt(16., 2.)],
                        self.stroke(1.55, light),
                    ));
                }
            }
            Flick => {
                self.arrow(self.pt(1., 0.), vec2(0., 1.), 6.5, light);
                p.add(Shape::line(
                    vec![self.pt(10., -3.5), self.pt(13., 0.), self.pt(10., 3.5)],
                    self.stroke(1.5, dim),
                ));
                self.arrow(self.pt(22., 0.), vec2(0., -1.), 8., light);
            }
            Down => self.arrow(self.pt(11., 0.), vec2(0., 1.), 7.5, light),
            Left | Right => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use InputDevice::*;
    use PadStyle::*;
    use PromptGlyph::*;

    #[test]
    fn prompts_follow_the_actual_role_of_each_trigger() {
        use crate::settings::SkiControls::*;
        use Binding::*;
        use Button::*;
        for (pad, l, r) in [(Xbox, "LT", "RT"), (PlayStation, "L2", "R2")] {
            let binding =
                |glyph: PromptGlyph, layout| glyph.skiing(layout, Gamepad).binding(Gamepad, pad);
            for layout in [Classic, TwoFeet] {
                assert_eq!(binding(Slow, layout), One(Trigger(l)));
                assert_eq!(binding(Go, layout), One(Trigger(r)));
            }
            assert_eq!(binding(Turn, TriggerTurns), Pair(Trigger(l), Trigger(r)));
            assert_eq!(binding(Go, TriggerTurns), Confirm.binding(Gamepad, pad));
            assert_eq!(binding(Slow, TriggerTurns), NextShot.binding(Gamepad, pad));
            for (glyph, side, direction) in [
                (Shift, "L", Directions::Across),
                (Tuck, "R", Directions::Down),
                (Pop, "R", Directions::Flick),
                (Stand, "R", Directions::Up),
                (Spin, "R", Directions::Across),
                (Flip, "R", Directions::Vertical),
                (Grab, "L", Directions::All),
            ] {
                assert_eq!(binding(glyph, TriggerTurns), One(Stick(side, direction)));
            }
            assert_eq!(binding(Look, TriggerTurns), Look.binding(Gamepad, pad));
            assert_eq!(
                binding(Pressure, TriggerTurns),
                Pair(Trigger(l), Trigger(r))
            );
            assert_eq!(binding(Pop, TwoFeet), BothPop.binding(Gamepad, pad));
            assert_eq!(binding(Turn, TwoFeet), BothTurn.binding(Gamepad, pad));
            assert_eq!(binding(Pressure, Carve), One(Trigger(l)));
            assert_eq!(binding(Slow, Carve), NextShot.binding(Gamepad, pad));
            assert_eq!(binding(Camera, Carve), ReplayView.binding(Gamepad, pad));
            for glyph in [Go, Turn, Pop, Grab, Spin, Flip, Look] {
                assert_eq!(binding(glyph, Carve), binding(glyph, Classic));
            }
            for layout in [TwoFeet, TriggerTurns, Carve] {
                for glyph in [Slow, Go, Turn, Pop, Camera, Grab, Spin] {
                    assert_eq!(glyph.skiing(layout, KeyboardMouse), glyph);
                }
            }
        }
    }

    #[test]
    fn switch_and_replay_use_opposite_directions_and_look_is_a_chord() {
        use Binding::*;
        use Button::*;
        for (pad, shoulder) in [(Xbox, "LB"), (PlayStation, "L1")] {
            assert_eq!(LookBehind.binding(KeyboardMouse, pad), One(Key("B")));
            assert_eq!(
                LookBehind.binding(Gamepad, pad),
                MapStart.binding(Gamepad, pad)
            );
            assert_eq!(Switch.binding(KeyboardMouse, pad), One(Key("V")));
            assert_eq!(Switch.binding(Gamepad, pad), One(Dpad(Directions::Down)));
            assert_eq!(ReplayView.binding(Gamepad, pad), One(Dpad(Directions::Up)));
            assert_eq!(
                Pop.binding(Gamepad, pad),
                One(Stick("R", Directions::Flick))
            );
            assert_eq!(
                Look.binding(Gamepad, pad),
                Chord(Shoulder(shoulder), Stick("R", Directions::All))
            );
            assert_eq!(Go.binding(Gamepad, pad), NextOutfit.binding(Gamepad, pad));
            assert_eq!(
                HoldRestart.binding(Gamepad, pad),
                One(Face(FaceButton::West))
            );
        }
    }

    #[test]
    fn every_binding_draws_within_its_measured_slot() {
        let ctx = egui::Context::default();
        let theme = UiTheme::default();
        let left = egui::pos2(32., 65.);
        for (device, pad) in [
            (KeyboardMouse, Xbox),
            (Gamepad, Xbox),
            (Gamepad, PlayStation),
        ] {
            for scale in [0.9, 1., 2.5] {
                for glyph in [
                    Confirm,
                    Back,
                    ActionX,
                    ActionY,
                    HoldRestart,
                    TapRestart,
                    SetPin,
                    Pause,
                    Tabs,
                    Navigate,
                    Horizontal,
                    Vertical,
                    SettingUp,
                    SettingDown,
                    Fullscreen,
                    Volume,
                    PrevOutfit,
                    NextOutfit,
                    Camera,
                    ReplayView,
                    PrevShot,
                    NextShot,
                    Orbit,
                    Fly,
                    Zoom,
                    Scrub,
                    SlowMo,
                    FreeOrbit,
                    #[cfg(not(target_arch = "wasm32"))]
                    Feedback,
                    Turn,
                    Switch,
                    BothTurn,
                    BothPop,
                    BothStand,
                    LeftPivot,
                    LeftGrab,
                    RightSpin,
                    RightFlip,
                    Tuck,
                    SkiLead,
                    Pressure,
                    MountainMap,
                    MapRuns,
                    MapSkier,
                    MapStart,
                    MapTurn,
                    Gondola,
                    Spin,
                    Flip,
                    Grab,
                    Pop,
                    Shift,
                    Go,
                    Slow,
                    Stand,
                    Look,
                    LookBehind,
                ] {
                    let width = glyph.width(device, pad, scale);
                    let mut output = ctx.run_pass(Default::default(), |ctx| {
                        let p = ctx.layer_painter(egui::LayerId::background());
                        assert_eq!(
                            paint_badge(&p, &theme, left, glyph, device, pad, scale),
                            width
                        );
                    });
                    output.textures_delta.clear();
                    let bounds = output.shapes.iter().fold(Rect::NOTHING, |r, s| {
                        r.union(s.shape.visual_bounding_rect())
                    });
                    let slot = Rect::from_center_size(
                        left + vec2(width * 0.5, 0.),
                        vec2(width, 30. * scale),
                    );
                    assert!(
                        bounds.is_positive() && slot.expand(1.5).contains_rect(bounds),
                        "{glyph:?} {device:?} {pad:?} at {scale} drew {bounds:?} in {slot:?}"
                    );
                }
            }
        }
    }
}
