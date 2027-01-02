use super::*;

#[test]
fn volume_change_and_two_seconds_at_16_7_ms() {
    use hitch::{Frame, Tracker};
    let mut tracker = Tracker::default();
    let mut log = String::from("0 session refresh_hz=120 commit=test\n");
    let mut csv = String::from("# (picture:Some((screen_hz:120.0)))\ntick,frame_ms\n");
    let run = "run-1.csv";
    for i in 1..=1080 {
        let (ms, real, wait) = match i {
            1..=480 => (i * 1000 / 120, 8.33, 0.2),
            481..=600 => (4000 + (i - 480) * 1000 / 60, 16.7, 9.4),
            _ => (6000 + (i - 600) * 1000 / 120, 8.33, 0.2),
        };
        if i == 481 {
            log.push_str("4000 volume key=level value=0.56 prev=0.50\n");
        }
        if i == 553 {
            log.push_str("5200 volume key=level value=0.62 prev=0.56\n");
        }
        tracker.record(
            Frame {
                ms,
                real,
                wait,
                refresh: 8.333,
                work: [2.4, 6.9],
                ..Default::default()
            },
            run,
            &mut log,
        );
        writeln!(csv, "{ms},{real}").unwrap();
    }
    assert!(tracker.before(10000).contains("slow:120/1080"));
    tracker.flush(&mut log);
    // Discontinuous input must not turn an isolated upload into a 1.5 s stretch.
    let mut gap = String::new();
    for (ms, real) in [(10025, 24.5), (11542, 16.7)] {
        tracker.record(
            Frame {
                ms,
                real,
                work: [19.2, 0.],
                ..Default::default()
            },
            run,
            &mut gap,
        );
    }
    assert!(
        gap.contains("hitch") && !gap.contains("slow_stretch"),
        "{gap}"
    );
    let dir = std::env::temp_dir().join(format!("firn-volume-{}", std::process::id()));
    fs::create_dir_all(dir.join("sessions")).unwrap();
    fs::create_dir_all(dir.join("runs")).unwrap();
    fs::write(dir.join("sessions/session-1.log"), log).unwrap();
    fs::write(dir.join("runs").join(run), csv).unwrap();
    let out = report(&dir).unwrap();
    fs::remove_dir_all(dir).unwrap();
    for expected in [
        "slow stretch 2.00 s at 16.70 ms",
        "drawable wait 9.40 ms",
        "system volume level 0.50 -> 0.56",
        "3s before 8.33 ms",
        "during (2.00s) 16.70 ms",
        "3s after  8.33 ms",
        "run-1.csv 108.0 fps",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    // The second press falls into the same stretch, and before it all was well.
    let second = out.split("0.56 -> 0.62").nth(1).unwrap();
    for expected in ["3s before 8.33 ms", "during (2.00s) 16.70 ms"] {
        assert!(second.contains(expected), "{out}");
    }
}

#[test]
fn volume_after_loading_and_a_change_of_pace() {
    use hitch::{Frame, Tracker};
    let dir = std::env::temp_dir().join(format!("firn-load-{}", std::process::id()));
    fs::create_dir_all(dir.join("sessions")).unwrap();
    for (id, loading, ski) in [(1, 1.5, 8.33), (2, 8.33, 13.33)] {
        let mut log = String::from("0 session refresh_hz=120 present=Immediate\n");
        let mut tracker = Tracker::default();
        let mut time = 0.0_f64;
        let run = "run-1.csv";
        for (stage, count, real) in [
            ("load", 500, loading),
            ("title", 120, if id == 1 { 5. } else { loading }),
            ("ski", 600, ski),
            ("slow", 74, 19.79),
            ("after", 600, ski),
            ("hitch", 2, 50.),
            ("calm", 5, ski),
            ("late", 44, 18.5),
        ] {
            if stage == "ski" {
                tracker.start_run("none", &mut log);
                writeln!(log, "{} run file={run}", time.round() as u64).unwrap();
            }
            if stage == "slow" {
                writeln!(
                    log,
                    "{} volume key=level value=0.56 prev=0.50",
                    time.round() as u64 + 180
                )
                .unwrap();
            }
            for _ in 0..count {
                time += f64::from(real);
                tracker.record(
                    Frame {
                        ms: time.round() as u64,
                        real,
                        refresh: 8.333,
                        ..Default::default()
                    },
                    run,
                    &mut log,
                );
            }
        }
        tracker.close(run, &mut log);
        tracker.flush(&mut log);
        fs::write(dir.join(format!("sessions/session-{id}.log")), log).unwrap();
    }
    let out = report(&dir).unwrap();
    fs::remove_dir_all(dir).unwrap();
    for expected in [
        "3s before 8.33 ms",
        "3s before 13.33 ms",
        "3s after  8.33 ms",
        "3s after  13.33 ms",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    assert_eq!(out.matches("during (1.46s) 19.79 ms").count(), 2);
    assert_eq!(out.matches("volume poll level=0.56").count(), 2);
    assert_eq!(out.matches("slow stretch 0.81 s at 18.50 ms").count(), 2);
}

#[test]
fn note_sources_distinguish_missing_and_retained_files_in_old_and_new_logs() {
    let root = std::env::temp_dir().join(format!("firn-note-links-{}", std::process::id()));
    fs::create_dir_all(root.join("sessions")).unwrap();
    fs::create_dir_all(root.join("marks/runs")).unwrap();
    fs::write(root.join("marks/runs/run-7.csv"), "tick,frame_ms\n2,8\n").unwrap();
    fs::write(
        root.join("sessions/session-1.log"),
        "0 session commit=face1234\n\
         5 note session=session-1.log session_ms=5 run=run-7.csv tick=2 text=\"commit=bad\"\n",
    )
    .unwrap();
    fs::write(
        root.join("notes.log"),
        "6 note session=session-2.log session_ms=6 run=run-8.csv tick=3 commit=beef1234 ski_controls=Advanced text=\"run=run-7.csv\"\n\
         7 note session=session-2.log session_ms=7 run=none tick=none text=\"commit=bad\"\n",
    ).unwrap();
    let text = report(&root).unwrap();
    fs::remove_dir_all(root).unwrap();
    for expected in [
        "run=run-7.csv tick=2 run_status=available commit=face1234 ski_controls=unknown",
        "run=run-8.csv tick=3 run_status=missing commit=beef1234 ski_controls=Advanced",
        "run=none tick=none run_status=unavailable commit=unknown ski_controls=unknown",
    ] {
        assert!(text.contains(expected), "{text}");
    }
}
