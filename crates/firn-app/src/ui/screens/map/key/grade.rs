//! Trail signs on the route index. Keep a written grade beside the profile.
use super::*;
use crate::game::DropInfo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::screens::map) enum Grade {
    Green,
    Blue,
    Black,
    Double,
}

impl Grade {
    pub(in crate::ui::screens::map) fn of(info: &DropInfo, kind: LineKind) -> Option<Self> {
        if info.is_test_hill {
            return None;
        }
        if info.tagline.starts_with("Double black") || info.tagline.starts_with("Double-black") {
            return Some(Self::Double);
        }
        let profile = info.profile.as_ref()?;
        // A shallow run-in gives no indication of the skill needed
        // to ride a jump line or get through slalom gates.
        if matches!(kind, LineKind::Park | LineKind::Race) {
            return None;
        }
        let pitch = steepest(profile)?.degrees;
        Some(if pitch < 17. {
            Self::Green
        } else if pitch < 30. {
            Self::Blue
        } else if pitch < 43. {
            Self::Black
        } else {
            Self::Double
        })
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Black => "Black",
            Self::Double => "Double black",
        }
    }

    pub(super) fn draw(self, p: &Painter, centre: Pos2, radius: f32) {
        let rim = Stroke::new(radius * 0.17, Color32::from_gray(228));
        match self {
            Self::Green => {
                p.circle(centre, radius, Color32::from_rgb(37, 178, 100), rim);
            }
            Self::Blue => {
                p.rect(
                    Rect::from_center_size(centre, vec2(1.8, 1.8) * radius),
                    0.,
                    Color32::from_rgb(40, 135, 235),
                    rim,
                    egui::StrokeKind::Middle,
                );
            }
            Self::Black | Self::Double => {
                let diamond = |offset| {
                    let c = centre + vec2(offset, 0.) * radius;
                    p.add(egui::Shape::convex_polygon(
                        [
                            vec2(0., -1.1),
                            vec2(0.83, 0.),
                            vec2(0., 1.1),
                            vec2(-0.83, 0.),
                        ]
                        .map(|d| c + d * radius)
                        .to_vec(),
                        Color32::BLACK,
                        rim,
                    ));
                };
                if self == Self::Double {
                    diamond(-0.98);
                    diamond(0.98);
                } else {
                    diamond(0.);
                }
            }
        }
    }
}
