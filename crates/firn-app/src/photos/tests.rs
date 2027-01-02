//! A real mountain, Metal/Vulkan, the scene renderer, egui and the PNG writer.
//! Set FIRN_PHOTO_EVIDENCE to keep the frames in a fresh directory.
use super::*;
use crate::{
    capture,
    character::skeleton::Bone,
    controls::{InputDevice, MenuActions},
    game::{Screen, UiCommand, photo::Command::*},
    render::texture,
    settings::{UiSize, UserSettings},
    ui::{UiOverlay, prompts::PadStyle},
};
use firn_sim::input::InputFrame;
use glam::DVec2;
use std::{fs, io::BufReader, path::PathBuf};
use wgpu::TextureUsages;

const FORMAT: TextureFormat = TextureFormat::Bgra8UnormSrgb;
const DT: f64 = 1. / 60.;

fn pixels(gpu: &Gpu, image: &Texture) -> Vec<u8> {
    let mut data = capture::read_pixels(gpu, image, image.size());
    rgba(image, &mut data);
    data
}

fn changed(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| p != q)
        .count()
}

#[test]
#[ignore = "requires a graphics device and mountain cache"]
fn frozen_photographs() {
    use UiCommand::Photo;
    let keep = std::env::var_os("FIRN_PHOTO_EVIDENCE").map(PathBuf::from);
    let out = keep.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("firn-stills-{}", std::process::id()))
    });
    fs::create_dir(&out).unwrap();
    let settings = UserSettings {
        run: crate::game::Prefs {
            weather_index: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.drop_in_sync().unwrap();
    let gpu = pollster::block_on(Gpu::new(&wgpu::Instance::default(), None));
    let mut renderer = Renderer::new(&gpu, FORMAT);
    renderer.wear(&game.settings.look);
    let mut ui = UiOverlay::new_headless(&gpu, FORMAT);
    let mut preview =
        |name: &str, game: &mut GameSession, r: &mut Renderer, device: InputDevice| {
            let size = match device {
                InputDevice::KeyboardMouse => [1280, 720],
                InputDevice::Gamepad => [960, 540],
            };
            let scene = texture(
                &gpu.device,
                "preview",
                size[0],
                size[1],
                1,
                FORMAT,
                1,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            );
            let target = scene.create_view(&Default::default());
            if game.take_camera_cut() {
                r.camera_cut();
            }
            r.cfg = game.render_cfg;
            let (d, a) = game.focus();
            r.set_dof(d, a);
            let (clear, spray) = game.take_pending_spray();
            r.emit_spray(&gpu, &*game.ride.hill, clear, &spray);
            let marks = (game.screen == Screen::Replay || game.photo.is_some())
                .then(|| game.take_pending_marks());
            let view = game.view();
            if game.photo.is_some() {
                r.cfg.glass = 0.;
            }
            r.draw_with_snow(
                &gpu,
                &target,
                size,
                &mut game.ride,
                &game.last_snapshot,
                view,
                marks,
                game.replay.tiles.as_mut(),
            );
            ui.draw_headless(&gpu, &target, size, 1., game, device);
            capture::save(
                &out.join(format!("{name}.png")),
                scene.size(),
                &pixels(&gpu, &scene),
            )
            .unwrap();
        };
    let keyboard = InputDevice::KeyboardMouse;
    let pad = InputDevice::Gamepad;
    preview("start", &mut game, &mut renderer, keyboard);
    for i in 0..340 {
        let steer = if i < 300 { 0. } else { 0.72 };
        let input = InputFrame::from_axes(steer, 0.1, 0.9, 0., Default::default());
        game.step_frame(DT, input, DVec2::ZERO, MenuActions::default());
        let marks = game.ride.marks();
        game.record_live_marks(&marks);
        game.ride.take_replay_marks();
        renderer.animate(&game.last_snapshot, &*game.ride.hill);
        let (clear, spray) = game.take_pending_spray();
        renderer.emit_spray(&gpu, &*game.ride.hill, clear, &spray);
    }
    game.apply_command(UiCommand::Pause);
    assert!(game.ride.weather(game.last_snapshot.time).snow > 0.);
    assert!(game.replay_buffer.spray_count() > 0);
    println!(
        "t={:.3}s, {} recorded spray events",
        game.last_snapshot.time,
        game.replay_buffer.spray_count()
    );
    preview("pause", &mut game, &mut renderer, keyboard);
    let frozen = game.last_snapshot.clone();
    let wind = renderer.particles.blown;
    let pose = |r: &Renderer| [Bone::Head, Bone::HandL, Bone::Pelvis].map(|b| r.part(b));
    let before = pose(&renderer);
    game.apply_command(Photo(Open));
    preview("live", &mut game, &mut renderer, keyboard);
    game.apply_command(Photo(Orbit));
    for _ in 0..74 {
        game.step_frame(
            DT,
            InputFrame::default(),
            DVec2::new(1., -0.27),
            Default::default(),
        );
    }
    game.apply_command(Photo(Fov(39.)));
    game.apply_command(Photo(Roll(-0.075)));
    game.apply_command(Photo(Grid));
    game.set_controller(Some("Gamepad"), PadStyle::PlayStation);
    game.settings.ui.ui_size = UiSize::Large;
    preview("orbit", &mut game, &mut renderer, pad);
    // Read the centre through the banked lens. Compare prints below with
    // peaking visible in the first viewfinder and hidden in the second.
    game.apply_command(Photo(Spot([0.5; 2])));
    let mut photos = Photos::default();
    photos.update(&gpu, &mut renderer, &mut game, FORMAT, [960, 540]);
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    photos.update(&gpu, &mut renderer, &mut game, FORMAT, [960, 540]);
    let photo = game.photo.as_ref().unwrap();
    let crate::game::photo::Plane::Spot(Some(point)) = photo.focus.plane else {
        panic!("missed the centre of the skier");
    };
    let (u, v) = game.view().project_uv(point, 16. / 9.).unwrap();
    assert!((u - 0.5).abs().max((v - 0.5).abs()) < 0.003);
    assert!(game.view().shot.focus.peaking);
    preview("focus", &mut game, &mut renderer, pad);
    let take = |g: &mut GameSession, r: &mut Renderer| {
        let view = g.view();
        r.photograph(
            &gpu,
            FORMAT,
            [1280, 720],
            &mut g.ride,
            &g.last_snapshot,
            view,
            g.replay.tiles.as_mut(),
        )
    };
    let a = take(&mut game, &mut renderer);
    let clean = pixels(&gpu, &a);
    // Quitting immediately after a shutter press must finish the file too.
    let dir = out.join("photos");
    drop(Job::start_in(&gpu, a, dir.clone()).unwrap());
    let file = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let mut decoder = png::Decoder::new(BufReader::new(fs::File::open(file).unwrap()))
        .read_info()
        .unwrap();
    let mut disk = vec![0; clean.len()];
    let info = decoder.next_frame(&mut disk).unwrap();
    assert_eq!([info.width, info.height], [3840, 2160]);
    assert_eq!(changed(&clean, &disk), 0);
    game.apply_command(Photo(Hide));
    assert!(!game.view().shot.focus.peaking);
    for _ in 0..180 {
        game.step_frame(DT, InputFrame::default(), DVec2::ZERO, Default::default());
    }
    preview("hidden", &mut game, &mut renderer, keyboard);
    let b = take(&mut game, &mut renderer);
    let repeat = pixels(&gpu, &b);
    let diff = changed(&clean, &repeat);
    println!(
        "Still comparison: {diff} of {} pixels changed",
        clean.len() / 4
    );
    assert_eq!(game.last_snapshot, frozen);
    assert_eq!(pose(&renderer), before);
    assert_eq!(renderer.particles.blown, wind);
    // Stamp the identical target after export. With tools hidden all the
    // changed pixels must be inside the build badge in the top right.
    game.status_banner = None;
    let view = b.create_view(&Default::default());
    let mut ui = UiOverlay::new_headless(&gpu, FORMAT);
    let [w, h] = [b.width(), b.height()];
    ui.draw_headless(&gpu, &view, [w, h], 1., &mut game, keyboard);
    let stamped = pixels(&gpu, &b);
    capture::save(&out.join("stamped.png"), b.size(), &stamped).unwrap();
    let badge = changed(&repeat, &stamped);
    println!("Badge comparison: {badge} pixels changed");
    assert!(badge > 100);
    // Same top-right portion of the image at each export resolution.
    // The preview channel and full build ID make this badge wider than dev.
    let (w, h) = (w as usize, h as usize);
    assert!(
        repeat
            .as_chunks::<4>()
            .0
            .iter()
            .zip(stamped.as_chunks::<4>().0)
            .enumerate()
            .all(|(i, (p, q))| p == q || (i / w < h / 18 && i % w > w * 2100 / 2560))
    );
    game.apply_command(UiCommand::Back);
    game.enter_replay();
    let end = game.replay.player.as_ref().unwrap().clip().end_time();
    game.apply_command(UiCommand::ReplayScrub(end - 0.15));
    preview("timeline", &mut game, &mut renderer, keyboard);
    game.apply_command(Photo(Open));
    game.set_controller(Some("Gamepad"), PadStyle::Xbox);
    preview("replay", &mut game, &mut renderer, pad);
    let replay = take(&mut game, &mut renderer);
    let data = pixels(&gpu, &replay);
    capture::save(&out.join("replay-clean.png"), replay.size(), &data).unwrap();
    let control = changed(&data, &clean);
    println!("Different pose comparison: {control} pixels changed");
    assert!(control > clean.len() / 8);
    assert_eq!(diff, 0);
    let at = game.last_snapshot.clone();
    for _ in 0..180 {
        game.step_frame(DT, InputFrame::default(), DVec2::ZERO, Default::default());
    }
    let same = pixels(&gpu, &take(&mut game, &mut renderer));
    let diff = changed(&data, &same);
    println!(
        "Replay comparison: {diff} of {} pixels changed",
        data.len() / 4
    );
    assert_eq!(at, game.last_snapshot);
    assert_eq!(diff, 0);
    // Prove the captured scene really included the GPU spray ring.
    renderer.particles.clear();
    let dry = pixels(&gpu, &take(&mut game, &mut renderer));
    let spray = changed(&same, &dry);
    println!("Removing spray changed {spray} pixels");
    assert!(spray > 0);
    if keep.is_none() {
        fs::remove_dir_all(out).unwrap();
    }
}
