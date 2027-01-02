use super::*;
use crate::{
    controls::InputDevice,
    rhythm::{Chart, Stage, decode::Song},
    settings::{UiSize, UserSettings},
    ui::screens,
};
use egui::{Pos2, Shape, Vec2};
use firn_sim::skier::{Grab, Trick};

fn fixture() -> (GameSession, Stage, Line) {
    let mut settings = UserSettings::default();
    settings.choose_place(crate::settings::TEST_HILL);
    let mut game = GameSession::new_sync(settings, false).unwrap();
    game.begin_drop_in();
    assert_eq!(game.screen, Screen::Skiing);
    let (stage, line) = Stage::course(
        Chart::read(&Song {
            rate: 8000,
            frames: vec![[0; 2]; 32000],
        }),
        4.,
    );
    (game, stage, line)
}

fn labels(
    game: &mut GameSession,
    stage: Option<&Stage>,
    line: &Line,
    size: Vec2,
) -> Vec<(String, Rect)> {
    let ctx = Context::default();
    let theme = UiTheme::load_embedded();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    };
    let mut out = ctx.run_pass(input, |ctx| {
        if let Some(stage) = stage {
            arcade(ctx, &theme, game, line, stage, Some(900));
        } else {
            let scale = UiTheme::scale_for(ctx.content_rect(), game.settings.ui.ui_size);
            screens::draw_screen(ctx, &theme, game, InputDevice::Gamepad, scale);
            score(ctx, &theme, game, line);
        }
    });
    out.textures_delta.clear();
    out.shapes
        .iter()
        .filter_map(|item| {
            let Shape::Text(t) = &item.shape else {
                return None;
            };
            let bounds = Rect::from_min_size(t.pos, t.galley.size());
            assert!(
                item.clip_rect.expand(1.).contains_rect(bounds),
                "clipped {}",
                t.galley.text()
            );
            Some((t.galley.text().to_owned(), bounds))
        })
        .collect()
}

fn link(action: Move, points: usize) -> Link {
    Link {
        action,
        points,
        at: 0.,
        offset: 0.,
        rail_spin: None,
        transfer: 0.,
        point: glam::DVec2::ZERO,
    }
}

#[test]
fn the_ridge_labels_a_grind_without_prompting_the_next_move() {
    let (mut game, mut stage, line) = fixture();
    let size = vec2(800., 450.);
    let free = labels(&mut game, Some(&stage), &line, size);
    assert!(free.iter().all(|(s, _)| !s.contains("Carve")));
    stage.snap.grind.on = true;
    let riding = labels(&mut game, Some(&stage), &line, size);
    assert!(riding.iter().any(|(s, _)| s == "Grind"), "{riding:?}");
    assert!(riding.iter().all(|(s, _)| !s.contains("Pop off")));
}

#[test]
fn first_turn_shows_one_total_and_the_multiplier_waits_for_a_bonus() {
    let (mut game, stage, mut line) = fixture();
    let mut text = |line: &Line| {
        labels(&mut game, Some(&stage), line, vec2(1280., 720.))
            .into_iter()
            .map(|l| l.0)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let idle = text(&line);
    assert!(
        !idle.contains("000000") && !idle.contains("linked") && !idle.contains("×1"),
        "{idle}"
    );
    line.time = 0.;
    line.last = Some(link(Move::Carve { right: true }, 200));
    line.score = 200;
    line.hits = 1;
    line.chain = 1;
    let first = text(&line);
    assert!(
        first.contains("Carve") && first.matches("200").count() == 1 && !first.contains("×1"),
        "{first}"
    );
    line.last = Some(link(Move::Gate, 600));
    line.hits = 4;
    line.chain = 4;
    line.score = 1300;
    let group = text(&line);
    for expected in ["Gate", "+600", "1300", "4 linked", "×2"] {
        assert!(group.contains(expected), "{group}");
    }
}

#[test]
fn music_and_mountain_scores_leave_room_for_the_full_trick_and_points() {
    let (mut game, stage, mut line) = fixture();
    game.segment.score.pending = 330;
    game.segment.score.links = 1;
    game.segment.score.last = Some(("180 tail".into(), 330));
    line.time = 0.;
    line.last_landing = Some(link(
        Move::Trick(Trick {
            flips: 2,
            spins: -5,
            grab: Some(Grab::TruckDriver),
        }),
        10200,
    ));
    line.score = 1234567;
    line.chain = 123;
    line.hits = 234;
    for size in [
        vec2(800., 450.),
        vec2(1280., 720.),
        vec2(1920., 1080.),
        vec2(3840., 2160.),
    ] {
        for ui in [UiSize::Small, UiSize::Normal, UiSize::Large] {
            game.settings.ui.ui_size = ui;
            for ridge in [None, Some(&stage)] {
                game.settings.ui.reduced_motion = false;
                let run = labels(&mut game, ridge, &line, size);
                game.settings.ui.reduced_motion = true;
                assert_eq!(run, labels(&mut game, ridge, &line, size));
                for wanted in [
                    "Double Frontflip + 900° + Truck Driver",
                    "+10200",
                    "1234567",
                    "123 linked",
                    "×6",
                ] {
                    assert!(run.iter().any(|(s, _)| s.contains(wanted)), "{run:?}");
                }
                if ridge.is_none() {
                    assert!(run.iter().any(|(s, _)| s == "180 tail"), "{run:?}");
                }
                for (s, r) in run
                    .iter()
                    .filter(|(s, _)| s.contains("10200") || s.contains("1234567"))
                {
                    for (t, other) in &run {
                        assert!(
                            s == t || !r.intersects(*other),
                            "{s} at {r:?} over {t} at {other:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn the_ridge_shows_the_score_to_beat_and_the_time_left() {
    let (mut game, stage, mut line) = fixture();
    let mut shows = |line: &Line, wanted: &str| {
        labels(&mut game, Some(&stage), line, vec2(800., 450.))
            .iter()
            .any(|(s, _)| s == wanted)
    };
    assert!(shows(&line, "0:04") && shows(&line, "Best 900"));
    line.time = 2.5;
    line.hits = 1;
    line.score = 900;
    assert!(shows(&line, "0:02") && shows(&line, "Best 900"));
    line.time = 9.;
    line.score = 901;
    assert!(shows(&line, "0:00") && shows(&line, "New best"));
}

#[test]
fn a_first_ride_on_a_song_shows_no_best() {
    let (game, stage, mut line) = fixture();
    (line.hits, line.score) = (1, 900);
    let ctx = Context::default();
    let theme = UiTheme::load_embedded();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 720.))),
        ..Default::default()
    };
    let mut out = ctx.run_pass(input, |ctx| arcade(ctx, &theme, &game, &line, &stage, None));
    out.textures_delta.clear();
    let best = |s: &egui::epaint::ClippedShape| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("best") || t.galley.text().contains("Best"));
    assert!(!out.shapes.iter().any(best));
}
