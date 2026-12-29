//! A repeatable pass through offline traffic, from the player's camera.
//! --capture locals --mountain nightjar --out DIR for stills at 60 Hz,
//! or add --frames N for the first N frames at 30 Hz and stereo at 48 kHz.
//! BESIDE=1, 2 or 3 follows the learner, cruiser or racer from the side.

use super::{Gpu, Renderer, read_pixels, save};
use crate::{
    audio::{SoundState, Synth},
    game::GameSession,
    net::local::Locals,
    settings::{GraphicsTier, LocalSkiers, UserSettings},
};
use firn_sim::pilot::{Pilot, Plan};
use glam::{DVec2, Vec3Swizzles};
use std::{io::Write, path::Path, sync::Arc};

pub(super) fn run(
    place: &Arc<firn_world::Mountain>,
    drop: usize,
    out: &Path,
    frames: usize,
    tier: Option<GraphicsTier>,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let Some(run) = place.drops.get(drop).filter(|d| d.is_groomed()) else {
        return Err("choose a groomed run, e.g. --mountain nightjar --drop 1".into());
    };
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut settings = UserSettings::default();
    settings.choose_place(&place.id);
    settings.drop_index = drop;
    if let Some(tier) = tier {
        settings.tier = tier;
    }
    settings.local_skiers = LocalSkiers::Mixed;
    let mut game = GameSession::new_sync(settings, true)?;
    game.drop_in_sync()?;
    let mut locals = Locals::default();
    let beside = std::env::var("BESIDE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1));
    let path: Vec<_> = std::iter::once(run.at)
        .chain(place.route(drop))
        .map(DVec2::from)
        .collect();
    let mut at = 0;
    let mut pilot = Pilot::new(Plan::Glide, 2);
    let target = texture.create_view(&Default::default());
    let size = texture.size();
    let stills = [60, 180, 300, 420, 540, 720];
    let (last, hz) = if frames == 0 {
        (stills[5], 60.)
    } else {
        (frames, 30.)
    };
    let mut audio = if frames > 0 {
        let file = std::fs::File::create(out.join("sound.f32le")).map_err(|e| e.to_string())?;
        Some((file, Synth::new(48000., Default::default())))
    } else {
        None
    };
    let mut seen = 0;
    for frame in 1..=last {
        let here = game.last_snapshot.com.xz();
        let distance = |i: usize| here.distance_squared(path[i]);
        at = (at..(at + 60).min(path.len()))
            .min_by(|&i, &j| distance(i).total_cmp(&distance(j)))
            .unwrap_or(at);
        let to = path[(at + 45).min(path.len() - 1)];
        pilot.plan = Plan::Reach {
            x: to.x,
            z: to.y,
            speed: 17.,
        };
        let input = pilot.drive(game.ride.sim().unwrap(), &*game.ride.hill);
        game.step_frame(1. / hz, input, DVec2::ZERO, Default::default());
        renderer.others = locals.frame(&mut game, |i| renderer.skiers.fitting(i));
        seen += renderer.others.iter().filter(|s| s.fade > 0.5).count();
        super::follow_session(&mut renderer.cfg, game.render_cfg);
        if game.take_camera_cut() {
            renderer.camera_cut();
        }
        let (clear, mut spray) = game.take_pending_spray();
        locals.spray(&game, &mut spray);
        renderer.emit_spray(gpu, &*game.ride.hill, clear, &spray);
        renderer.wear(&game.settings.look);
        renderer.model = game.model(renderer.skiers.fitting(0));
        let s = game.last_snapshot.clone();
        let view = beside
            .and_then(|i| locals.nearby().nth(i))
            .filter(|(opacity, _)| *opacity > 0.)
            .map_or_else(
                || game.view(),
                |(_, guest)| super::partner::beside(&game, guest.com, None),
            );
        if let Some((file, synth)) = &mut audio {
            let mut state = SoundState::on_hill(
                &s,
                &game.ride,
                game.audible_sluff(),
                view,
                renderer.cfg.storm,
            );
            state.hear_skiers(&s, locals.nearby());
            let mut samples = [0_f32; 3200];
            super::film::mix(synth, &s, state, &mut samples);
            file.write_all(bytemuck::cast_slice(&samples))
                .map_err(|e| e.to_string())?;
        }
        renderer.draw(
            gpu,
            &target,
            [size.width, size.height],
            &mut game.ride,
            &s,
            view,
        );
        game.take_pending_marks();
        if frames == 0 && !stills.contains(&frame) {
            continue;
        }
        save(
            &out.join(format!("skiers-{frame:04}.png")),
            size,
            &read_pixels(gpu, texture, size),
        )?;
    }
    if seen == 0 && last > 60 {
        return Err("no local skiers in this capture".into());
    }
    Ok(())
}
