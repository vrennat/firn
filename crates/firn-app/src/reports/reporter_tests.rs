use super::*;
use crate::reports::send::Reply;
use crate::settings::UserSettings;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("firn-reporter-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn reporter(root: &Path) -> Reporter {
    let post = Box::new(|_: Vec<u8>, _: &dyn Fn() -> bool| Reply::Later);
    Reporter::with(root, Device::default(), Some(("fab12345", post)))
}

fn left(root: &Path) -> usize {
    std::fs::read_dir(root.join("outbox")).map_or(0, Iterator::count)
}

#[test]
fn only_a_session_that_was_shared_leaves_a_report() {
    for (answers, reports) in [
        // The answer in each frame, and what is left at the end.
        (vec![None, None], 0),
        (vec![Some(false), Some(false)], 0),
        (vec![None, Some(true)], 1),
        (vec![Some(true), Some(false)], 0),
        (vec![Some(true), Some(false), Some(true)], 1),
    ] {
        let root = folder("answers");
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let mut reporter = reporter(&root);
        for &answer in &answers {
            game.settings.reports.share_reports = answer;
            reporter.frame(0.016, &game, [false; 2], None, vec![]);
            assert_eq!(reporter.session.is_some(), answer == Some(true));
        }
        reporter.close(&game, vec![]);
        assert_eq!(left(&root), reports, "{answers:?}");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn a_build_without_an_address_keeps_nothing() {
    let root = folder("no-address");
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.settings.reports.share_reports = Some(true);
    let mut reporter = Reporter::start(&root, Device::default());
    reporter.frame(0.016, &game, [false; 2], None, vec![]);
    assert!(reporter.session.is_none());
    reporter.close(&game, vec![]);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_no_holds_whatever_other_copies_of_the_game_do() {
    let root = folder("copies");
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let frame = |reporter: &mut Reporter, game: &GameSession| {
        reporter.frame(0.016, game, [false; 2], None, vec![]);
    };
    let mut first = reporter(&root);
    assert_eq!(first.prefs().share_reports, None);
    game.settings.reports.share_reports = Some(true);
    frame(&mut first, &game);
    let mut second = reporter(&root);
    let mut other = GameSession::new_sync(UserSettings::default(), false).unwrap();
    other.settings.reports = second.prefs();
    assert!(second.prefs().sharing() && second.outbox.is_none());
    frame(&mut second, &other);
    assert!(second.session.is_none(), "two copies count at once");
    other.settings.reports.share_reports = Some(false);
    frame(&mut second, &other);
    // The first copy saves its settings, plays on and quits.
    assert!(!game.settings.to_ron().unwrap().contains("share_reports"));
    frame(&mut first, &game);
    first.close(&game, vec![]);
    second.close(&other, vec![]);
    assert_eq!(left(&root), 0);
    drop((first, second));
    assert_eq!(reporter(&root).prefs().share_reports, Some(false));

    // A second copy takes over once the first is gone.
    let first = reporter(&root);
    let mut second = reporter(&root);
    drop(first);
    game.settings.reports = second.prefs();
    second.waiting.as_mut().unwrap().1 -= std::time::Duration::from_secs(6);
    frame(&mut second, &game);
    game.settings.reports.share_reports = Some(true);
    frame(&mut second, &game);
    assert!(second.sharing());
    drop(second);

    // A first launch, before anything has made the profile.
    let _ = std::fs::remove_dir_all(&root);
    let mut first = reporter(&root);
    game.settings.reports = first.prefs();
    game.settings.reports.share_reports = Some(true);
    frame(&mut first, &game);
    assert!(first.sharing());
    drop(first);
    let _ = std::fs::remove_dir_all(root);
}

const FRIEND: &str = "Juniper";

#[derive(Clone, Copy, Debug, PartialEq)]
enum With {
    Nobody,
    Friend,
    /// The run was under way at the yes.
    Earlier,
    /// The note was opened before the yes.
    Before,
}

#[test]
fn a_note_leaves_out_other_players_and_what_came_before_the_yes() {
    use With::*;
    // Saved during play, or just before the game closes.
    for (with, quits) in [Nobody, Friend, Earlier, Before]
        .map(|w| [(w, false), (w, true)])
        .concat()
    {
        let root = folder("note");
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.settings.run.skier_name = "Marlowe".into();
        game.settings.reports.share_reports = Some(true);
        game.apply_command(crate::game::UiCommand::DropTestHill);
        let mut reporter = reporter(&root);
        let mut log = crate::runlog::RunLog::new(root.join("runs"));
        let frame = |reporter: &mut Reporter, game: &GameSession, run, noted| {
            reporter.frame(0.016, game, [false; 2], run, noted);
        };
        if with != Earlier {
            frame(&mut reporter, &game, None, vec![]);
        }
        // The log stays open, as in play.
        for _ in 0..30 {
            game.step_frame(
                0.016,
                Default::default(),
                glam::DVec2::ZERO,
                Default::default(),
            );
            log.frame(&game, |_| glam::DVec3::ZERO);
        }
        let run = log.current();
        assert!(run.is_some());
        frame(&mut reporter, &game, run, vec![]);
        if with == Friend {
            game.company = Some(crate::net::Company {
                line: "SECRET".into(),
                at: None,
            });
            game.lobby.friend = Some(crate::game::lobby::Friend {
                name: FRIEND.into(),
                landing: None,
            });
            frame(&mut reporter, &game, run, vec![]);
            game.company = None;
        }
        std::fs::create_dir_all(root.join("marks")).unwrap();
        let picture = std::fs::File::create(root.join("marks/one.png")).unwrap();
        let mut encoder = png::Encoder::new(picture, 4, 4);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[90; 64]).unwrap();
        drop(writer);
        let tick = game.last_snapshot.tick as i32;
        let note = Noted {
            text: format!("Too steep for {FRIEND} and marlowe"),
            mark: [5, 10, 1, 2, tick, -1, -1],
            shared: with != Before,
            alone: with != Friend,
            run,
            picture: Some("marks/one.png".into()),
        };
        log.flush();
        if quits {
            reporter.close(&game, vec![note]);
        } else {
            frame(&mut reporter, &game, run, vec![note]);
            reporter.close(&game, vec![]);
        }
        let notes: Vec<_> = std::fs::read_dir(root.join("outbox"))
            .unwrap()
            .map(|file| std::fs::read(file.unwrap().path()).unwrap())
            .filter(|body| body.starts_with(b"FIRN1 note "))
            .collect();
        assert_eq!(notes.len(), usize::from(with != Before), "{with:?}");
        if let Some(body) = notes.first() {
            let end = body.iter().position(|&b| b == b'\n').unwrap();
            let head = String::from_utf8(body[..end].to_vec()).unwrap();
            let sizes: Vec<usize> = (head.split(' ').skip(6))
                .map(|n| n.parse().unwrap())
                .collect();
            assert_eq!(sizes[3] > 0, with == Nobody, "{with:?} {head}");
            assert_eq!(sizes[4] > 0, with != Friend, "{with:?} {head}");
            let text = String::from_utf8_lossy(body);
            for word in ["SECRET", FRIEND, "marlowe"] {
                assert!(with != Friend || !text.contains(word), "{word}");
            }
            assert!(!text.contains("marlowe"));
            if with == Nobody {
                // The recording reaches the moment of the note.
                let at = end + 1 + sizes[..3].iter().sum::<usize>();
                let mut tape = String::new();
                let mut unpacked = flate2::read::GzDecoder::new(&body[at..at + sizes[3]]);
                std::io::Read::read_to_string(&mut unpacked, &mut tape).unwrap();
                let last = tape.lines().last().unwrap().split(',').next().unwrap();
                assert_eq!(last, tick.to_string());
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn a_note_saved_while_quitting_goes_out_at_the_next_start_only_under_the_same_yes() {
    for (said, now, sent) in [
        (Some(true), None, 1),
        (Some(true), Some(Choice::No), 0),
        (Some(true), Some(Choice::Open), 0),
        (Some(true), Some(Choice::Yes("ab".repeat(16))), 0),
        (Some(false), None, 0),
        (None, None, 0),
    ] {
        let root = folder("quit");
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.settings.reports.share_reports = said;
        let mut first = reporter(&root);
        first.frame(0.016, &game, [false; 2], None, vec![]);
        let note = Noted {
            text: "Too steep".into(),
            mark: [5, 10, 1, 2, -1, -1, -1],
            shared: true,
            alone: true,
            run: None,
            picture: None,
        };
        first.close(&game, vec![note]);
        drop(first);
        if let Some(now) = &now {
            choice::write(&root, now).unwrap();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let post = Box::new(move |body: Vec<u8>, _: &dyn Fn() -> bool| {
            let _ = tx.send(body);
            Reply::Stored
        });
        let mut next = Reporter::with(&root, Device::default(), Some(("fab12345", post)));
        // The note and the session it was saved in.
        let wait = std::time::Duration::from_secs(if sent > 0 { 10 } else { 1 });
        let bodies: Vec<_> = (0..2).map_while(|_| rx.recv_timeout(wait).ok()).collect();
        let notes = (bodies.iter())
            .filter(|b| b.starts_with(b"FIRN1 note "))
            .count();
        assert_eq!(notes, sent, "{said:?} {now:?}");
        assert_eq!(bodies.len(), 2 * sent, "{said:?} {now:?}");
        game.settings.reports = next.prefs();
        next.close(&game, vec![]);
        drop(next);
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn a_no_that_cannot_be_saved_is_shown_until_it_is() {
    let root = folder("unsaved");
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let mut reporter = reporter(&root);
    let frame = |reporter: &mut Reporter, game: &mut GameSession| {
        reporter.frame(0.016, game, [false; 2], None, vec![]);
        game.sharing_unsaved(reporter.unsaved());
    };
    game.settings.reports.share_reports = Some(true);
    frame(&mut reporter, &mut game);
    assert!(reporter.sharing() && !game.no_unsaved);
    // Something is in the way that cannot be replaced.
    let file = root.join("sharing.txt");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    game.settings.reports.share_reports = Some(false);
    frame(&mut reporter, &mut game);
    assert!(!reporter.sharing() && game.no_unsaved);
    assert!(
        game.status_banner
            .take()
            .unwrap()
            .0
            .contains("could not be saved")
    );
    // It is said once, and the next try is a second away.
    reporter.unsaved = Instant::now().checked_sub(std::time::Duration::from_secs(2));
    frame(&mut reporter, &mut game);
    assert!(game.no_unsaved && game.status_banner.is_none());
    std::fs::remove_dir(&file).unwrap();
    // Quitting is the last try.
    reporter.close(&game, vec![]);
    assert!(!reporter.unsaved());
    assert_eq!(choice::read(&root), Choice::No);
    frame(&mut reporter, &mut game);
    assert!(!game.no_unsaved);
    drop(reporter);
    let _ = std::fs::remove_dir_all(root);
}
