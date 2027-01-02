use super::*;

struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("firn-report-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sessions")).unwrap();
        fs::create_dir_all(root.join("runs")).unwrap();
        Self(root)
    }
    fn log(&self, ms: u64, text: &str) -> Session {
        let session = Session { ms, pid: 7 };
        fs::write(self.0.join("sessions").join(session.name()), text).unwrap();
        session
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const LOG: &str = "\
0 session unix_ms=9 version=0.1.1 commit=62cb3e9d01 os=windows screen=2560x1440 gpu=SECRET path=C:\\Users\\SECRET\n\
1 place id=SECRET\n\
2 change key=screen value=Skiing\n\
3 change key=screen value=SECRET\n\
4 change key=skier_name value=SECRET\n\
5 change key=scale value=0.8 friend=SECRET\n\
6 run file=run-55.csv place=SECRET drop=3\n\
7 hitch total_ms=41.5 cpu_ms=SECRET run=SECRET\n\
8 error source=wgpu_validation text=\"SECRET max_ms=SECRET\"\n\
9 error source=outfit SECRET\n\
10 note unix_ms=1 text=\"SECRET\"\n\
11 panic at=/Users/SECRET/firn.rs\n\
    SECRET stack line\n\
12 lobby invite=SECRET\n\
13 SECRET tick=1\n\
SECRET\n\
14 end reason=SECRET hitches_omitted=2\n\
15 change key=screen value=SEC";

#[test]
fn a_saved_session_keeps_known_facts_and_nothing_private() {
    let profile = Profile::new("private");
    let session = profile.log(9, LOG);
    let saved = save(&profile.0, session, false).unwrap();
    assert!(!saved.tape);
    let text = fs::read_to_string(&saved.path).unwrap();
    assert!(!text.contains("SEC"), "{text}");
    for fact in [
        "0 session version=0.1.1 build=62cb3e9d01 os=windows screen=2560x1440\n",
        "2 change screen=Skiing\n",
        "5 change scale=0.8\n",
        "6 run drop=3\n",
        "7 hitch total_ms=41.5\n",
        "8 error source=wgpu_validation\n",
        "11 panic\n",
        "14 end hitches_omitted=2\n",
    ] {
        assert!(text.contains(fact), "{fact} in {text}");
    }
    // The original is left alone and a second copy gets a folder of its own.
    let source = profile.0.join("sessions").join(session.name());
    assert_eq!(fs::read_to_string(source).unwrap(), LOG);
    assert_ne!(save(&profile.0, session, false).unwrap().path, saved.path);
}

#[test]
fn a_damaged_run_is_left_out_and_a_damaged_log_is_refused() {
    let profile = Profile::new("damaged");
    let session = profile.log(9, LOG);
    for run in ["", "SECRET\n", "# (version:5,name:\"SECRET\")\n1,0.1,1*0\n"] {
        fs::write(profile.0.join("runs/run-55.csv"), run).unwrap();
        let saved = save(&profile.0, session, true).unwrap();
        assert!(!saved.tape && !saved.path.with_file_name("run.csv").exists());
    }
    for text in ["", "5 session version=0.1.1\n", "SECRET\n", "0 session"] {
        assert!(save(&profile.0, profile.log(10, text), false).is_err());
    }
    assert!(save(&profile.0, Session { ms: 11, pid: 7 }, false).is_err());
}

#[test]
fn only_session_logs_are_offered_with_the_newest_first() {
    let profile = Profile::new("list");
    for ms in 100..150 {
        profile.log(ms, LOG);
    }
    let dir = profile.0.join("sessions");
    for other in [
        "running",
        "session-999-1.txt",
        "session-+999-1.log",
        "session-0999-1.log",
        "session-999.log",
    ] {
        fs::write(dir.join(other), LOG).unwrap();
    }
    fs::create_dir(dir.join("session-998-1.log")).unwrap();
    let found = recent(&profile.0).unwrap();
    assert_eq!(found.len(), 40);
    assert!(found.iter().map(|s| s.ms).eq((110..150).rev()));
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_and_copies_are_private() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let profile = Profile::new("links");
    let elsewhere = Profile::new("elsewhere");
    let real = elsewhere.log(20, LOG);
    let dir = profile.0.join("sessions");
    symlink(
        elsewhere.0.join("sessions").join(real.name()),
        dir.join(real.name()),
    )
    .unwrap();
    assert!(recent(&profile.0).unwrap().is_empty());
    assert!(save(&profile.0, real, false).is_err());

    let session = profile.log(9, LOG);
    symlink(&elsewhere.0, profile.0.join("Reports")).unwrap();
    assert!(save(&profile.0, session, false).is_err());
    assert_eq!(fs::read_dir(&elsewhere.0).unwrap().count(), 2);

    fs::remove_file(profile.0.join("Reports")).unwrap();
    let saved = save(&profile.0, session, false).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&saved.path), 0o600);
    assert_eq!(mode(saved.path.parent().unwrap()), 0o700);
}

#[cfg(windows)]
#[test]
fn junctions_are_not_followed() {
    let profile = Profile::new("junction");
    let elsewhere = Profile::new("junction-target");
    // Unlike a symlink, a junction needs no extra rights to make.
    let junction = |from: &Path, to: &Path| {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([from, to])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    };
    let session = profile.log(9, LOG);
    let reports = profile.0.join("Reports");
    junction(&reports, &elsewhere.0);
    assert!(save(&profile.0, session, false).is_err());
    assert_eq!(fs::read_dir(&elsewhere.0).unwrap().count(), 2);
    fs::remove_dir(&reports).unwrap();
    assert!(save(&profile.0, session, false).is_ok());

    elsewhere.log(20, LOG);
    let sessions = profile.0.join("sessions");
    fs::remove_dir_all(&sessions).unwrap();
    junction(&sessions, &elsewhere.0.join("sessions"));
    assert!(recent(&profile.0).is_err());
    assert!(save(&profile.0, Session { ms: 20, pid: 7 }, false).is_err());
    fs::remove_dir(&sessions).unwrap();
}
