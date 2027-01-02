//! Match every lens to the same moment on Blue Amphitheatre, then pause
//! the real run and exercise the settings that change its picture.
use crate::{
    camera::Mode,
    controls::InputDevice::{self, Gamepad, KeyboardMouse},
    game::{GameSession, UiCommand},
    options::{OptionId, OptionsTab, Value},
    pace::{Goal, Report},
    settings::CameraPreset,
    ui::prompts::PadStyle,
};
use firn_sim::input::InputFrame;
use glam::DVec2;

fn select(game: &mut GameSession, id: OptionId, value: Value) {
    game.menus.options_focus = game
        .menus
        .options_tab
        .options()
        .iter()
        .position(|&o| o == id)
        .unwrap();
    let refresh = game.display_refresh();
    if id.set(&mut game.settings, value, refresh) {
        game.apply_command(UiCommand::OptionChanged(id));
    }
}

/// The box that saves a log, over a made-up profile.
fn report(
    game: &mut GameSession,
    draw: &mut impl FnMut(Option<&str>, &mut GameSession, InputDevice) -> Result<(), String>,
) -> Result<(), String> {
    let root = std::env::temp_dir().join(format!("firn-report-shot-{}", std::process::id()));
    let made = std::fs::create_dir_all(root.join("sessions")).and_then(|()| {
        let log = "0 session unix_ms=9 version=0.1.1\n";
        std::fs::write(root.join("sessions/session-20-7.log"), log)
    });
    made.map_err(|e| e.to_string())?;
    let mut runs = crate::runlog::RunLog::new(root.join("runs"));
    let mut settle = |game: &mut GameSession| {
        while let Some(archive) = game.archive.as_mut() {
            archive.poll(&root, 20, &mut runs);
            if !archive.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Interface));
    game.apply_command(UiCommand::OpenReports);
    settle(game);
    draw(Some("19-report"), game, KeyboardMouse)?;
    if let Some(archive) = &mut game.archive {
        archive.choose(1, false);
        archive.choose(2, false);
    }
    settle(game);
    draw(Some("19-report-saved"), game, Gamepad)?;
    game.apply_command(UiCommand::Back);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

pub(crate) fn run(
    game: &mut GameSession,
    mut draw: impl FnMut(Option<&str>, &mut GameSession, InputDevice) -> Result<(), String>,
) -> Result<(), String> {
    game.question = Some(Default::default());
    draw(Some("19-share"), game, KeyboardMouse)?;
    game.question = None;
    game.settings.run.drop_index = 3;
    game.drop_in_sync()?;
    let mut cameras = CameraPreset::ALL.map(|preset| {
        let mut camera = game.camera.clone();
        camera.set_mode(Mode::from_preset(preset));
        camera
    });
    let dt = 1. / 60.;
    for frame in 1..=440 {
        let steer = if frame > 330 { -1. } else { 0. };
        let input = InputFrame::from_axes(steer, 0., 0., 0., Default::default());
        game.step_frame(dt, input, DVec2::ZERO, Default::default());
        let views = cameras.each_mut().map(|camera| {
            camera.update(
                &game.last_snapshot,
                &*game.ride.hill,
                dt,
                input,
                DVec2::ZERO,
            )
        });
        draw(None, game, Gamepad)?;
        let moment = match frame {
            330 => "straight",
            440 => "turn",
            _ => continue,
        };
        let original = game.last_view;
        for (camera, view) in cameras.iter().zip(views) {
            game.last_view = view;
            game.camera_cut_needed = true;
            let name = format!("16-{moment}-{:?}", camera.mode).to_lowercase();
            draw(Some(&name), game, Gamepad)?;
        }
        game.last_view = original;
    }
    game.camera_cut_needed = true;
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::OpenSettings);
    game.transition_t = 1.;
    let tick = game.last_snapshot.tick;
    // Headless surfaces have no monitor. Supply two representative refresh
    // intervals to check how the available frame limits change.
    game.pacing = Some(Report {
        goal: Goal {
            refresh: 1. / 144.,
            sync: true,
            limit: crate::settings::FrameRate::Display,
        },
        frame: 1. / 144.,
        work: [0.; 2],
        waited: 0.,
        room: 1. / 144.,
        size: 1.,
        held_by: None,
    });
    for tab in OptionsTab::ALL {
        game.apply_command(UiCommand::SelectOptionsTab(tab));
        let name = format!("13-settings-{}", tab.label().to_lowercase());
        draw(Some(&name), game, KeyboardMouse)?;
    }
    report(game, &mut draw)?;
    use OptionId::*;
    use UiCommand::{Back, SelectOptionsTab, ToggleSettingsPreview};
    use Value::{Index, Number};
    game.set_controller(Some("DualSense Wireless Controller"), PadStyle::PlayStation);
    game.apply_command(SelectOptionsTab(OptionsTab::Controls));
    draw(Some("17-pad"), game, Gamepad)?;
    game.apply_command(SelectOptionsTab(OptionsTab::Camera));
    for (index, preset) in CameraPreset::ALL.into_iter().enumerate() {
        let label = format!("{:?}", Mode::from_preset(preset)).to_lowercase();
        select(game, Camera, Index(index));
        draw(Some(&format!("17-menu-{label}")), game, Gamepad)?;
        game.apply_command(ToggleSettingsPreview);
        draw(Some(&format!("17-view-{label}")), game, Gamepad)?;
        game.apply_command(Back);
    }
    select(game, Camera, Index(0));
    game.apply_command(ToggleSettingsPreview);
    select(game, FieldOfView, Number(65.));
    draw(Some("17-fov"), game, Gamepad)?;
    game.apply_command(Back);
    select(game, FieldOfView, Number(57.));
    select(game, Camera, Index(3));
    draw(Some("17-extra"), game, KeyboardMouse)?;
    select(game, Camera, Index(0));
    select(game, ReducedMotion, Index(1));
    draw(Some("17-reduced"), game, KeyboardMouse)?;
    select(game, ReducedMotion, Index(0));

    game.apply_command(SelectOptionsTab(OptionsTab::Display));
    select(game, Resolution, Number(0.75));
    draw(Some("17-fixed"), game, KeyboardMouse)?;
    game.apply_command(ToggleSettingsPreview);
    draw(Some("17-preview-fixed"), game, KeyboardMouse)?;
    // Upscaling uses a different sharpening pass. Compare it to the native
    // pair below on this exact frame, with identical camera and lighting.
    game.apply_command(SelectOptionsTab(OptionsTab::Graphics));
    game.apply_command(ToggleSettingsPreview);
    for (name, amount) in [("18-upscale-full", 1.), ("18-upscale-low", 0.)] {
        select(game, Sharpening, Number(amount));
        draw(Some(name), game, KeyboardMouse)?;
    }
    select(game, Sharpening, Number(1.));
    game.apply_command(SelectOptionsTab(OptionsTab::Display));
    game.apply_command(ToggleSettingsPreview);
    select(game, Resolution, Number(1.));
    draw(Some("17-preview-full"), game, KeyboardMouse)?;
    game.apply_command(Back);
    select(game, Resolution, Value::Auto);
    game.render_cfg.scale = 0.812;
    draw(Some("17-auto"), game, KeyboardMouse)?;
    game.fps = 141.;
    select(game, ShowFps, Index(2));
    draw(Some("17-counter"), game, KeyboardMouse)?;
    select(game, ShowFps, Index(0));
    game.render_cfg.scale = 1.;
    game.pacing.as_mut().unwrap().goal.refresh = 1. / 60.;
    select(game, VSync, Index(1));
    draw(Some("17-sync"), game, Gamepad)?;
    select(game, VSync, Index(0));
    select(game, FrameRate, Index(0));
    draw(Some("17-capped"), game, Gamepad)?;

    game.apply_command(SelectOptionsTab(OptionsTab::Graphics));
    select(game, Graphics, Index(0));
    draw(Some("17-low"), game, KeyboardMouse)?;
    select(game, Graphics, Index(2));
    game.apply_command(ToggleSettingsPreview);
    let downhill = game.last_view;
    for (id, off, on, name) in [
        (FarShadows, Index(0), Index(1), "shadows"),
        (Shading, Index(0), Index(1), "shading"),
        (Particles, Number(0.25), Number(1.), "flakes"),
        (Bloom, Index(0), Index(1), "bloom"),
        (Sharpening, Number(0.), Number(1.), "sharpness"),
    ] {
        // Pan towards the actual low sun to put the flare in frame.
        if id == Bloom {
            let sun = crate::render::sun_over(game.render_cfg.sun, game.ride.hill.world());
            game.last_view.direction = (sun.as_dvec3() - glam::DVec3::Y * 0.20).normalize();
            game.camera_cut_needed = true;
        }
        for (side, value) in [("full", on), ("low", off)] {
            select(game, id, value);
            draw(Some(&format!("18-{name}-{side}")), game, KeyboardMouse)?;
        }
        game.last_view = downhill;
        game.camera_cut_needed = true;
        select(game, id, on);
    }
    game.apply_command(Back);
    game.apply_command(SelectOptionsTab(OptionsTab::Audio));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let previous = game.settings.volumes.music;
        select(game, MusicVolume, Number(0.35));
        draw(Some("17-music"), game, Gamepad)?;
        select(game, MusicVolume, Number(0.));
        draw(Some("17-music-muted"), game, KeyboardMouse)?;
        select(game, MusicVolume, Number(previous));
    }
    select(game, MasterVolume, Number(0.));
    draw(Some("17-muted"), game, KeyboardMouse)?;
    assert_eq!(game.last_snapshot.tick, tick);

    // Hold one known amount of lens coverage so the control can be checked
    // independent of the rare combination of powder depth, speed and spray.
    game.apply_command(Back);
    game.apply_command(UiCommand::Resume);
    game.last_view.shot.glass = 0.62;
    for (side, amount) in [("full", 1.), ("low", 0.)] {
        game.settings.view.lens_snow = amount;
        game.apply_command(UiCommand::OptionChanged(LensSnow));
        draw(Some(&format!("18-lens-{side}")), game, Gamepad)?;
    }
    Ok(())
}
