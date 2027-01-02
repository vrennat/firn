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

/// Every file below a folder.
fn files(root: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(root).unwrap().map(|e| e.unwrap().path());
    entries
        .flat_map(|p| if p.is_dir() { files(&p) } else { vec![p] })
        .collect()
}

/// The moments around a song at which a note can be written.
#[derive(Clone, Copy, Debug)]
enum Moment {
    Paused,
    JustOver,
    CountingDown,
    Results,
    Unreadable,
}

/// A real note at that moment, with songs of these names, from the key to the
/// report at the receiver. Returns the screen as the player sees it, the
/// picture that arrived and everything in words that was kept or sent.
fn note_at(moment: Moment, [song, artist, next]: [&str; 3]) -> (Vec<u8>, Vec<u8>, String) {
    use crate::{controls::InputDevice, rhythm::song_at_its_end, ui::UiOverlay};
    let receiver = Receiver::open();
    let mut player = Player::new(&format!("titles-{moment:?}"));
    let mut reporter = player.start(receiver.post());
    let (game, mut rhythm) = song_at_its_end(&[&format!("music/{next}.mp3")]);
    rhythm.plays(song, artist);
    player.game = game;
    player.game.settings.reports.share_reports = Some(true);
    player.play(&mut reporter, vec![]);
    let mut book = crate::logbook::Logbook::open(player.root.clone(), &player.game, String::new());
    book.sends = reporter.sharing();
    assert!(book.sends);

    let game = &mut player.game;
    match moment {
        Moment::Paused => game.focus_lost(),
        Moment::Unreadable => {
            game.focus_lost();
            rhythm.file(game, format!("music/{song}.mp3").into());
            let until = Instant::now() + Duration::from_secs(5);
            while game.status_banner.is_none() {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(1));
                rhythm.frame(game, true, true);
            }
        }
        _ => {
            rhythm.frame(game, true, true);
            let results = game.results.as_mut().unwrap();
            assert!(results.title == song && results.next.as_deref() == Some(next));
            assert!(artist.is_empty() || results.artist == artist);
            // Just over, they are only half faded in.
            let half = matches!(moment, Moment::JustOver);
            while results.shown() < if half { 0.5 } else { 1. } {
                results.wait -= 0.01;
            }
            if !half {
                results.wait = 0.;
            }
            if matches!(moment, Moment::Results) {
                results.countdown = None;
            }
            game.transition_t = 1.;
        }
    }
    let mut words = format!("{:?}\n", game.status_banner);

    let gpu = pollster::block_on(crate::render::Gpu::new(&wgpu::Instance::default(), None));
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let size = [1280, 720];
    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: size[0],
        height: size[1],
        present_mode: wgpu::PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::Auto,
        view_formats: vec![],
        color_space: Default::default(),
    };
    let keyboard = InputDevice::KeyboardMouse;
    let mut ui = UiOverlay::new_headless(&gpu, format);
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let seen = crate::render::texture(&gpu.device, "seen", size[0], size[1], 1, format, 1, usage);
    let view = seen.create_view(&Default::default());
    ui.draw_headless(&gpu, &view, size, 1., game, keyboard);
    let seen = crate::capture::read_pixels(&gpu, &seen, seen.size());

    book.begin_note(game, size, None);
    let view = book.target(&gpu, &config).unwrap();
    ui.draw_headless(&gpu, &view, size, 1., game, keyboard);
    let ctx = egui::Context::default();
    for events in [
        vec![],
        vec![egui::Event::Text("here".into())],
        vec![enter()],
    ] {
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        let theme = crate::ui::theme::UiTheme::default();
        let mut out = ctx.run_pass(raw, |ctx| {
            book.show(ctx, &theme, game, keyboard, Default::default(), None);
        });
        out.textures_delta.clear();
    }
    assert!(!game.note_open);
    let controls = crate::controls::test_controls(Default::default());
    let until = Instant::now() + Duration::from_secs(5);
    while book.noted.is_empty() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(1));
        book.input(game, &controls, &mut Default::default(), size, None);
    }
    // The picture is ready when the next frames are drawn.
    while !(files(&player.root.join("marks")).iter())
        .any(|f| f.extension().is_some_and(|e| e == "png"))
    {
        assert!(Instant::now() < until);
        gpu.device.poll(wgpu::PollType::Poll).unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    let noted = std::mem::take(&mut book.noted);
    words += &format!("{:?}\n", game.status_banner);
    player.play(&mut reporter, noted);
    let body = receiver.take(1).remove(0);
    reporter.close(&player.game, vec![]);
    book.shutdown();

    for file in files(&player.root) {
        words += &format!("{}\n", file.display());
        if file.extension().is_none_or(|e| e != "png") {
            words += &String::from_utf8_lossy(&std::fs::read(&file).unwrap());
        }
    }
    let (head, parts) = body.split_at(body.iter().position(|&b| b == b'\n').unwrap() + 1);
    let head = String::from_utf8(head.to_vec()).unwrap();
    let lengths = head.split_whitespace().skip(6);
    let lengths: Vec<usize> = lengths.map(|n| n.parse().unwrap()).collect();
    let (text, picture) = parts.split_at(parts.len() - lengths[4]);
    words += &(head + &String::from_utf8_lossy(text));
    assert!(words.contains("FIRN1 note ") && lengths[3] == 0, "{words}");
    assert!(!picture.is_empty(), "{words}");
    assert!(words.contains("here"));
    if let Some(out) = std::env::var_os("FIRN_NOTE_OUT") {
        std::fs::write(
            Path::new(&out).join(format!("{moment:?}-{song}-{artist}-{next}.png")),
            picture,
        )
        .unwrap();
    }
    (seen, picture.to_vec(), words)
}

fn pixels(png: &[u8]) -> Vec<u8> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder.read_info().unwrap();
    let mut out = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut out).unwrap();
    out
}

/// The most that one colour of one pixel differs, of 255.
fn furthest(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    (a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max()).unwrap_or(0)
}

fn enter() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }
}

#[test]
fn the_names_of_songs_stay_out_of_a_note_and_its_report() {
    use Moment::*;
    let (title, artist, next) = ("ZEBRA-TITLE", "ZEBRA-ARTIST", "ZEBRA-NEXT");
    for (moment, artist) in [
        (Paused, ""),
        (Paused, artist),
        (JustOver, ""),
        (JustOver, artist),
        (CountingDown, artist),
        (Results, artist),
        (Unreadable, ""),
    ] {
        let (seen, picture, words) = note_at(moment, [title, artist, next]);
        assert!(!words.contains("ZEBRA"), "{moment:?}: {words}");
        // Other names have to give the same picture but for some rounding,
        // far too little to read. On the screen itself the results do name
        // the song, and there they stand out.
        let mut others = vec![["QUAIL", artist, next], [title, artist, "QUAIL"]];
        if !artist.is_empty() {
            others.push([title, "QUAIL", next]);
        }
        for names in others {
            let (other, sent, _) = note_at(moment, names);
            let strays = furthest(&pixels(&picture), &pixels(&sent));
            assert!(strays <= 2, "{moment:?} {names:?}: {strays}");
            let named = !matches!(moment, Paused | Unreadable);
            let strays = furthest(&seen, &other);
            let fits = if named { strays > 40 } else { strays <= 2 };
            assert!(fits, "{moment:?} {names:?}: {strays} on screen");
        }
    }
}
