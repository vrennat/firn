//! A local render from the same inputs as the scored playtest. No file
//! import path here. The only audio is the generated diagnostic signal.
use super::*;
use crate::{
    capture::{read_pixels, save},
    controls::InputDevice,
    render::{Gpu, Renderer, texture},
    rhythm::{Rhythm, hud},
    ui::UiOverlay,
};
use std::path::PathBuf;
use wgpu::{Instance, TextureFormat, TextureUsages};

const W: u32 = 1280;
const H: u32 = 720;

// Offline exercise of the same mixing callback, including its exact
// silent lead. ffmpeg is only needed by the optional local movie test.
pub(super) fn movie(out: &std::path::Path, run: Run) -> std::process::Child {
    use std::process::{Command, Stdio};
    let pcm = crate::rhythm::player::monitor(run.clicks());
    let raw = out.join(format!("{run:?}.s16le"));
    std::fs::write(&raw, bytemuck::cast_slice(&pcm)).unwrap();
    Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
        ])
        .arg(format!("{W}x{H}"))
        .args(["-framerate", "30", "-i", "pipe:0", "-f", "s16le", "-ar"])
        .arg(RATE.to_string())
        .args(["-ac", "2", "-i"])
        .arg(&raw)
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-threads",
            "2",
            "-crf",
            "16",
            "-pix_fmt",
            "yuv420p",
            "-vf",
            "scale=out_color_matrix=bt709",
            "-colorspace",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_primaries",
            "bt709",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-movflags",
            "+faststart",
        ])
        .arg(out.join(format!("{run:?}.mp4")))
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg")
}

#[test]
#[ignore = "needs a GPU and an explicit private output directory"]
fn pictures() {
    let out = PathBuf::from(std::env::var_os("FIRN_RHYTHM_OUT").expect("set FIRN_RHYTHM_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let mut game = session();
    let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
    let fmt = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(&gpu, fmt);
    let mut ui = UiOverlay::new_headless(&gpu, fmt);
    let theme = ui.theme;
    let tex = texture(
        &gpu.device,
        "Playtest",
        W,
        H,
        1,
        fmt,
        1,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
    );
    let view = tex.create_view(&Default::default());
    let mut number = 0;
    let mode = std::env::var("FIRN_RHYTHM_VIEW").unwrap_or_default();
    game.settings.ui.reduced_motion = mode == "reduced";
    let bare = mode == "normal";
    let filming = std::env::var_os("FIRN_RHYTHM_MOVIE").is_some();
    let runs: &[Run] = if std::env::var_os("FIRN_RHYTHM_FLOW").is_some() {
        &[Run::Flow]
    } else {
        &[Run::Carve, Run::Rail, Run::Air]
    };
    for &run in runs {
        let mut recorder = filming.then(|| movie(&out, run));
        let times = match run {
            Run::Carve => [112, 164, 326, 376, 470, 540],
            Run::Rail => [146, 190, 228, 250, 284, 312],
            Run::Air => [132, 173, 194, 223, 248, 314],
            Run::Flow => [450, 498, 950, 1292, 1718, 1788],
        };
        let mut previous = 0;
        ski(&mut game, run, 0., |frame, g, line| {
            let selected = times.contains(&frame);
            let active = (!bare).then_some(line);
            renderer.afterglow.frame(g, active);
            if filming && frame % 2 != 0
                || !filming && !selected && (frame % 30 != 0 || frame - previous < 3)
            {
                return;
            }
            previous = frame;
            renderer.cfg = g.render_cfg;
            if g.take_camera_cut() {
                renderer.camera_cut();
            }
            let (clear, spray) = g.take_pending_spray();
            renderer.emit_spray(&gpu, &*g.ride.hill, clear, &spray);
            renderer.wear(&g.settings.look);
            renderer.model = g.model(renderer.skiers.fitting(0));
            let camera = g.view();
            renderer.draw(&gpu, &view, [W, H], &mut g.ride, &g.last_snapshot, camera);
            if !selected && !filming {
                return;
            }
            ui.draw_headless_with(
                &gpu,
                &view,
                [W, H],
                1.,
                g,
                InputDevice::Gamepad,
                vec![],
                |ctx, game| {
                    if let Some(line) = active {
                        hud::score(ctx, &theme, game, line);
                    }
                },
            );
            let pixels = read_pixels(&gpu, &tex, tex.size());
            if let Some(child) = recorder.as_mut() {
                use std::io::Write;
                child.stdin.as_mut().unwrap().write_all(&pixels).unwrap();
            }
            if !selected {
                return;
            }
            number += 1;
            println!(
                "{number:02} {run:?} {frame}  t={:.3} {:?} score {}",
                line.time + LEAD,
                line.chart.light(line.time),
                line.score
            );
            save(
                &out.join(format!("{number:02}-{run:?}-{frame}.png")),
                tex.size(),
                &pixels,
            )
            .unwrap();
        });
        if let Some(mut child) = recorder {
            assert!(child.wait().unwrap().success());
        }
    }
    game.apply_command(crate::game::UiCommand::QuitToTitle);
    let rhythm = Rhythm::default();
    for _ in 0..3 {
        game.step_frame(
            0.1,
            Default::default(),
            Default::default(),
            Default::default(),
        );
        let camera = game.view();
        renderer.afterglow.frame(&game, None);
        renderer.draw(
            &gpu,
            &view,
            [W, H],
            &mut game.ride,
            &game.last_snapshot,
            camera,
        );
        ui.draw_headless_with(
            &gpu,
            &view,
            [W, H],
            1.,
            &mut game,
            InputDevice::KeyboardMouse,
            vec![],
            |ctx, game| rhythm.paint(ctx, &theme, game),
        );
    }
    save(
        &out.join("title.png"),
        tex.size(),
        &read_pixels(&gpu, &tex, tex.size()),
    )
    .unwrap();
}
