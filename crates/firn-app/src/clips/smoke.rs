//! Opt-in packaged-app check. Save a second of the shell's actual replay to
//! the explicit scenario output folder and verify the transport was restored.
use super::*;
use crate::game::UiCommand;
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(crate) fn save(
    gpu: &Gpu,
    renderer: &mut Renderer,
    game: &mut GameSession,
    format: TextureFormat,
    folder: &Path,
) -> Result<(), String> {
    let pose = |g: &GameSession| {
        (
            g.replay
                .player
                .as_ref()
                .map(|p| (p.replay_time(), p.is_paused())),
            g.last_snapshot.time,
            g.last_view.eye,
            g.ride.snapshot().time,
        )
    };
    let before = pose(game);
    let size = [640, 360];
    let preview = texture(
        &gpu.device,
        "clip display",
        size[0],
        size[1],
        1,
        format,
        1,
        TextureUsages::RENDER_ATTACHMENT,
    );
    let target = preview.create_view(&Default::default());
    let mut clips = Clips::default();
    game.apply_command(UiCommand::ReplaySaveClip);
    if game.replay.playback.clip != ClipState::Requested {
        return Err("No replay for clip".into());
    }
    // The CLI accepts a relative --out, while the native movie encoders
    // require a local absolute path. Keep the ordinary Windows drive prefix.
    let folder = std::path::absolute(folder).map_err(|err| err.to_string())?;
    // The smoke test takes exactly one second, including both trim marks.
    let tape = game
        .replay
        .player
        .as_ref()
        .ok_or("No replay for clip")?
        .clip();
    let start = tape.start_time();
    let end = start + f64::from(FPS - 1) / f64::from(FPS);
    if end > tape.end_time() {
        return Err("Need one second of replay for the export check".into());
    }
    let previous = game.replay.playback.trim;
    game.replay.playback.trim = crate::game::playback::Trim::Selected { start, end };
    let result = clips.start(gpu, game, format, size, folder);
    game.replay.playback.trim = previous;
    result?;
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut frames = 0;
    while let Some(job) = &clips.job {
        if Instant::now() >= deadline {
            return Err("Clip check timed out".into());
        }
        if job.pending.is_some() {
            if game.take_camera_cut() {
                renderer.camera_cut();
            }
            let (distance, aperture) = game.focus();
            renderer.set_dof(distance, aperture);
            let view = game.view();
            let marks = game.take_pending_marks();
            let (clear, spray) = game.take_pending_spray();
            renderer.emit_spray(gpu, &*game.ride.hill, clear, &spray);
            clips.draw(gpu, renderer, &target, size, |r, image, size| {
                r.draw_with_snow(
                    gpu,
                    image,
                    size,
                    &mut game.ride,
                    &game.last_snapshot,
                    view,
                    Some(marks),
                    game.replay.tiles.as_mut(),
                );
            });
            frames += 1;
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
        gpu.device
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        clips.advance(gpu, game, format, size);
    }
    if pose(game) != before {
        return Err("Clip changed the replay position".into());
    }
    if let ClipState::Failed(error) = &game.replay.playback.clip {
        return Err(error.clone());
    }
    if frames != FPS || clips.latest.is_none_or(|path| !path.is_file()) {
        return Err(format!("Incomplete replay clip with {frames} frames"));
    }
    println!("Saved {frames} replay frames and restored the camera");
    Ok(())
}
