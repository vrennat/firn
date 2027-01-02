use super::*;
use std::sync::Mutex;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const YES: &str = "11111111111111111111111111111111";
const AGAIN: &str = "22222222222222222222222222222222";
const BUILD: &str = "fab12345";

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("firn-outbox-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = (fs::read_dir(self.0.join("outbox")).into_iter().flatten())
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
    /// Says yes under this token, or no, as the reporter does it.
    fn choose(&self, token: Option<&str>) -> Option<String> {
        let choice = token.map_or(Choice::No, |t| Choice::Yes(t.into()));
        choice::write(&self.0, &choice).unwrap();
        token.map(str::to_owned)
    }
    fn open(&self, token: Option<&str>, post: Post) -> Outbox {
        Outbox::start(self.0.clone(), BUILD, self.choose(token), post)
    }
}

fn kept(token: &str, receipt: &str) -> String {
    format!("{token}.{receipt}.firn")
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type Sent = Arc<Mutex<Vec<Vec<u8>>>>;

fn replies(with: Reply) -> (Sent, Post) {
    let sent = Sent::default();
    let seen = sent.clone();
    let post = move |body: Vec<u8>, _: &dyn Fn() -> bool| {
        seen.lock().unwrap().push(body);
        with
    };
    (sent, Box::new(post))
}

fn report(receipt: &str) -> Vec<u8> {
    packet::pack(BUILD, receipt, "0 fault 1 2\n", None).unwrap()
}

fn until(what: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !what() {
        assert!(Instant::now() < end, "never happened");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_report_is_sent_once_and_then_gone() {
    for reply in [Reply::Stored, Reply::Refused] {
        let folder = Folder::new("sent");
        let (sent, post) = replies(reply);
        let mut outbox = folder.open(Some(YES), post);
        outbox.put(report(A));
        until(|| !sent.lock().unwrap().is_empty() && folder.files().is_empty());
        outbox.close();
        assert_eq!(*sent.lock().unwrap(), [report(A)]);
    }
}

#[test]
fn what_could_not_be_sent_waits_for_the_next_launch() {
    let folder = Folder::new("later");
    let (sent, post) = replies(Reply::Later);
    let mut outbox = folder.open(Some(YES), post);
    outbox.put(report(A));
    until(|| sent.lock().unwrap().len() == 1);
    outbox.close();
    assert_eq!(folder.files(), [kept(YES, A)]);
    let (sent, post) = replies(Reply::Stored);
    let mut outbox = folder.open(Some(YES), post);
    until(|| !sent.lock().unwrap().is_empty() && folder.files().is_empty());
    outbox.close();
    assert_eq!(*sent.lock().unwrap(), [report(A)]);
}

#[test]
fn a_no_deletes_what_waits_and_nothing_follows() {
    let folder = Folder::new("no");
    let (_, post) = replies(Reply::Later);
    let mut outbox = folder.open(Some(YES), post);
    outbox.put(report(A));
    outbox.keep_open(B.into(), "0 fault 1 2\n".into());
    until(|| folder.files().len() == 2);
    outbox.allow(folder.choose(None));
    until(|| folder.files().is_empty());
    outbox.put(report(B));
    outbox.keep_open(B.into(), "0 fault 1 2\n".into());
    outbox.close();
    assert!(folder.files().is_empty());

    // Changing one's mind at once does not bring back what came before.
    let (_, post) = replies(Reply::Later);
    let mut outbox = folder.open(Some(YES), post);
    outbox.put(report(A));
    outbox.allow(None);
    outbox.allow(folder.choose(Some(AGAIN)));
    outbox.put(report(B));
    outbox.close();
    assert_eq!(folder.files(), [kept(AGAIN, B)]);

    // Left behind by a no that could not delete it.
    for token in [None, Some(YES)] {
        fs::write(folder.0.join("outbox/left.firn"), report(A)).unwrap();
        fs::write(folder.0.join("outbox").join(kept(AGAIN, A)), report(A)).unwrap();
        let (sent, post) = replies(Reply::Stored);
        let mut outbox = folder.open(token, post);
        until(|| folder.files().is_empty());
        outbox.close();
        assert!(sent.lock().unwrap().is_empty());
    }
}

#[test]
fn a_no_in_another_copy_of_the_game_stops_this_one() {
    let folder = Folder::new("two");
    let started = Arc::new(AtomicBool::new(false));
    let seen = started.clone();
    let post: Post = Box::new(move |_, stop| {
        seen.store(true, SeqCst);
        until(stop);
        Reply::Later
    });
    let mut outbox = folder.open(Some(YES), post);
    outbox.put(report(A));
    until(|| started.load(SeqCst));
    // Only the file changes, and even another yes is not this one.
    folder.choose(None);
    until(|| outbox.revoked());
    folder.choose(Some(AGAIN));
    outbox.put(report(B));
    outbox.close();
    assert!(folder.files().is_empty());
}

#[test]
fn a_report_that_keeps_failing_does_not_hold_back_the_next() {
    let folder = Folder::new("slow");
    let dir = folder.0.join("outbox");
    fs::create_dir(&dir).unwrap();
    for (receipt, age) in [(A, 100), (B, 50)] {
        let path = dir.join(kept(YES, receipt));
        fs::write(&path, report(receipt)).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }
    let sent = Sent::default();
    let seen = sent.clone();
    let post: Post = Box::new(move |body, _| {
        let slow = packet::receipt(&body) == Some(A);
        seen.lock().unwrap().push(body);
        if slow { Reply::Later } else { Reply::Stored }
    });
    let mut outbox = folder.open(Some(YES), post);
    until(|| sent.lock().unwrap().len() == 2 && folder.files().len() == 1);
    outbox.close();
    assert_eq!(folder.files(), [kept(YES, A)]);
    assert_eq!(*sent.lock().unwrap(), [report(A), report(B)]);
}

#[test]
fn a_no_or_closing_hangs_up_a_transfer() {
    for close in [false, true] {
        let folder = Folder::new("hang-up");
        let started = Arc::new(AtomicBool::new(false));
        let seen = started.clone();
        let post: Post = Box::new(move |_, stop| {
            seen.store(true, SeqCst);
            until(stop);
            Reply::Later
        });
        let mut outbox = folder.open(Some(YES), post);
        outbox.put(report(A));
        until(|| started.load(SeqCst));
        if !close {
            outbox.allow(folder.choose(None));
        }
        outbox.close();
        assert_eq!(folder.files().len(), usize::from(close));
    }
}

#[test]
fn a_session_that_never_closed_is_reported_by_the_next() {
    let folder = Folder::new("crash");
    let (_, post) = replies(Reply::Later);
    let mut outbox = folder.open(Some(YES), post);
    outbox.keep_open(A.into(), "0 fault 1 2\n70 fault 3 4\n".into());
    outbox.close();
    assert_eq!(folder.files(), [open_file(YES)]);
    let (sent, post) = replies(Reply::Stored);
    let mut outbox = folder.open(Some(YES), post);
    until(|| !sent.lock().unwrap().is_empty() && folder.files().is_empty());
    outbox.close();
    let sent = sent.lock().unwrap();
    assert_eq!(packet::receipt(&sent[0]), Some(A));
    assert!(sent[0].ends_with(b"70 fault 3 4\n70 fault 9 0\n"));
    drop(sent);
    // One of another build has nothing to say about this one.
    fs::write(
        folder.0.join("outbox").join(open_file(YES)),
        format!("00000000 {A}\n0 fault 1 2\n"),
    )
    .unwrap();
    let (sent, post) = replies(Reply::Stored);
    folder.open(Some(YES), post).close();
    assert!(folder.files().is_empty() && sent.lock().unwrap().is_empty());
}

#[test]
fn old_reports_and_the_oldest_of_too_many_are_dropped() {
    let folder = Folder::new("old");
    let dir = folder.0.join("outbox");
    fs::create_dir(&dir).unwrap();
    let hour = Duration::from_secs(3600);
    for i in 0..50 {
        let file = fs::File::create(dir.join(format!("{YES}.{i:02}.firn"))).unwrap();
        let age = if i < 5 { 25 * hour } else { hour };
        let written = SystemTime::now() - age + Duration::from_secs(i);
        file.set_modified(written).unwrap();
    }
    assert_eq!(waiting(&dir, YES).len(), MOST);
    assert_eq!(folder.files()[0], format!("{YES}.10.firn"));
    let dated = |name: &str, at: SystemTime| {
        let file = fs::File::options().write(true).open(dir.join(name));
        file.unwrap().set_modified(at).unwrap();
    };
    dated(&format!("{YES}.10.firn"), SystemTime::now() - 25 * hour);
    assert_eq!(waiting(&dir, YES).len(), MOST - 1);
    // A clock set back does not keep one for longer.
    dated(&format!("{YES}.11.firn"), SystemTime::now() + 25 * hour);
    assert_eq!(waiting(&dir, YES).len(), MOST - 2);
}
