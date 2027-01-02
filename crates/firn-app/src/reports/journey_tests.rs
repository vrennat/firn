//! Whole launches of the game on a throwaway profile, with a real receiver on
//! this computer. Every connection is counted, also one that sends nothing.
use super::*;
use crate::settings::UserSettings;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
        mpsc,
    },
    time::Duration,
};

struct Receiver {
    port: u16,
    calls: Arc<AtomicUsize>,
    bodies: mpsc::Receiver<Vec<u8>>,
}

impl Receiver {
    fn open() -> Self {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(AtomicUsize::new(0));
        let (tx, bodies) = mpsc::channel();
        let count = calls.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                while let Ok((stream, _)) = listener.accept().await {
                    count.fetch_add(1, SeqCst);
                    let _ = tokio::time::timeout(Duration::from_secs(10), take(stream, &tx)).await;
                }
            });
        });
        Self {
            port,
            calls,
            bodies,
        }
    }

    fn post(&self) -> outbox::Post {
        let port = self.port;
        Box::new(move |body, _| send::post_here(port, body))
    }

    /// Waits for this many reports.
    fn take(&self, count: usize) -> Vec<Vec<u8>> {
        (0..count)
            .map(|_| self.bodies.recv_timeout(Duration::from_secs(20)).unwrap())
            .collect()
    }

    fn calls(&self) -> usize {
        self.calls.load(SeqCst)
    }
}

/// Takes one report and names its receipt, as the real receiver does.
async fn take(stream: tokio::net::TcpStream, tx: &mpsc::Sender<Vec<u8>>) {
    let mut server = h2::server::handshake(stream).await.unwrap();
    let (post, mut reply) = server.accept().await.unwrap().unwrap();
    let tx = tx.clone();
    let answer = tokio::spawn(async move {
        let mut stream = post.into_body();
        let mut body = Vec::new();
        while let Some(Ok(chunk)) = stream.data().await {
            body.extend_from_slice(&chunk);
            let _ = stream.flow_control().release_capacity(chunk.len());
        }
        let response = http::Response::builder()
            .status(204)
            .header("Firn-Receipt", packet::receipt(&body).unwrap())
            .body(())
            .unwrap();
        reply.send_response(response, true).unwrap();
        let _ = tx.send(body);
    });
    while server.accept().await.is_some() {}
    answer.await.unwrap();
}

struct Player {
    root: PathBuf,
    game: GameSession,
}

impl Player {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("firn-journey-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.settings.run.skier_name = "Marlowe".into();
        Self { root, game }
    }

    fn start(&mut self, post: outbox::Post) -> Reporter {
        let new = Reporter::with(&self.root, Device::default(), Some(("fab12345", post)));
        self.game.settings.reports = new.prefs();
        new
    }

    fn play(&self, reporter: &mut Reporter, noted: Vec<Noted>) {
        for _ in 0..5 {
            reporter.frame(0.016, &self.game, [false; 2], None, vec![]);
        }
        reporter.frame(0.016, &self.game, [false; 2], None, noted);
    }

    /// One launch with two notes, one in play and one while quitting. The
    /// answer comes after the first frames, as from the question on the title.
    fn launch(&mut self, post: outbox::Post, answer: Option<bool>) {
        let mut reporter = self.start(post);
        self.play(&mut reporter, vec![]);
        if answer.is_some() {
            self.game.settings.reports.share_reports = answer;
            self.play(&mut reporter, vec![]);
        }
        let shared = reporter.sharing();
        self.play(&mut reporter, vec![note("in play", shared)]);
        reporter.close(&self.game, vec![note("at quit", shared)]);
    }

    fn waiting(&self) -> usize {
        std::fs::read_dir(self.root.join("outbox")).map_or(0, Iterator::count)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn note(text: &str, shared: bool) -> Noted {
    Noted {
        text: format!("{text}, says Marlowe"),
        mark: [5, 10, 1, 2, -1, -1, -1],
        shared,
        alone: true,
        run: None,
        picture: None,
    }
}

/// Long enough for a report to arrive, had one been sent.
fn quiet(receiver: &Receiver) {
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(receiver.calls(), 0);
}

#[test]
fn a_clean_install_sends_nothing_until_the_answer_is_yes() {
    let receiver = Receiver::open();
    let mut player = Player::new("clean");
    assert!(!player.root.exists());
    for _ in 0..2 {
        // Not answered, so it is asked again at the next launch.
        player.launch(receiver.post(), None);
        assert_eq!(player.game.settings.reports.share_reports, None);
        assert_eq!(player.waiting(), 0);
    }
    quiet(&receiver);

    player.launch(receiver.post(), Some(true));
    let _next = player.start(receiver.post());
    assert!(player.game.settings.reports.sharing());
    // Two notes and the session.
    let bodies = receiver.take(3);
    let notes = bodies.iter().filter(|b| b.starts_with(b"FIRN1 note "));
    let notes: Vec<_> = notes.map(|b| String::from_utf8_lossy(b)).collect();
    assert_eq!(notes.len(), 2);
    for text in ["in play", "at quit"] {
        assert!(notes.iter().any(|note| note.contains(text)), "{text}");
    }
    assert!(!notes.iter().any(|note| note.contains("Marlowe")));
}

#[test]
fn an_upgrade_asks_and_leaves_what_was_there_alone() {
    let receiver = Receiver::open();
    let mut player = Player::new("upgrade");
    let old = [
        ("settings.ron", "(share_reports:Some(true), fov:72.0)"),
        ("notes.log", "5 note text=\"from before\"\n"),
        ("runs/run-7.csv", "tick\n1\n"),
        ("marks/mark-1-5.png", "picture"),
        ("sessions/session-1.log", "0 start\n"),
    ];
    for (file, text) in old {
        let path = player.root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    player.launch(receiver.post(), None);
    assert_eq!(player.game.settings.reports.share_reports, None);
    quiet(&receiver);

    player.launch(receiver.post(), Some(true));
    let _next = player.start(receiver.post());
    for body in receiver.take(3) {
        assert!(!String::from_utf8_lossy(&body).contains("from before"));
    }
    for (file, text) in old {
        assert_eq!(
            std::fs::read_to_string(player.root.join(file)).unwrap(),
            text
        );
    }
}

#[test]
fn a_no_sends_nothing_now_or_later() {
    let receiver = Receiver::open();
    let mut player = Player::new("no");
    player.launch(receiver.post(), Some(false));
    for _ in 0..2 {
        player.launch(receiver.post(), None);
        assert_eq!(player.game.settings.reports.share_reports, Some(false));
        assert_eq!(player.waiting(), 0);
    }
    quiet(&receiver);
}

#[test]
fn a_yes_taken_back_deletes_what_still_waits() {
    let receiver = Receiver::open();
    let mut player = Player::new("revoked");
    // No line on the day of the yes.
    player.launch(Box::new(|_, _| send::Reply::Later), Some(true));
    assert_eq!(player.waiting(), 3);
    let mut reporter = player.start(Box::new(|_, _| send::Reply::Later));
    player.play(&mut reporter, vec![]);
    player.game.settings.reports.share_reports = Some(false);
    player.play(&mut reporter, vec![note("too late", true)]);
    reporter.close(&player.game, vec![note("too late", true)]);
    drop(reporter);
    assert_eq!(player.waiting(), 0);
    for _ in 0..2 {
        player.launch(receiver.post(), None);
        assert_eq!(player.game.settings.reports.share_reports, Some(false));
    }
    quiet(&receiver);
}
