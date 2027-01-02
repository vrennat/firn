//! What the rest of the game sees of Afterglow in a browser, where there is none. No ridge
//! ever begins, so a `Stage` or a `Slope` cannot exist and every answer is the ordinary one.
use crate::{
    camera::View,
    controls::{InputDevice, MenuActions},
    game::GameSession,
    haptics::{
        HapticsConfig,
        mix::{HapticFrame, HapticMix},
    },
    post::Targets,
    render::{Gpu, Renderer},
    ride::Ride,
    settings::Storage,
    ui::theme::UiTheme,
};
use firn_sim::{
    input::InputFrame,
    sim::Sim,
    snapshot::Snapshot,
    snow::{ContactProfile, SurfaceDesc},
    terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
};
use glam::{Vec3, Vec4};
use std::path::PathBuf;
use winit::keyboard::KeyCode;

pub(crate) struct Rhythm;

impl Rhythm {
    pub(crate) fn windowed() -> Self {
        Self
    }

    pub fn start(&mut self, _: &mut GameSession, _: PathBuf) {}

    pub fn starting(&self) -> bool {
        false
    }

    pub fn suspend(&self) {}

    pub fn key(&mut self, _: &mut GameSession, _: KeyCode) {}

    pub(crate) fn soundtrack_input(&mut self, _: &GameSession, _: MenuActions) {}

    pub(crate) fn picker_input(&mut self, _: &mut GameSession, _: MenuActions) {}

    pub fn drive(&mut self, _: &mut GameSession, _: InputFrame, _: bool, _: f64) -> bool {
        false
    }

    pub fn turn(
        &mut self,
        _: &mut GameSession,
        _: &dyn Storage,
        _: &mut Show,
        _visible: bool,
        _offline: bool,
    ) {
    }

    pub fn stage<'a>(&'a self, _: &'a GameSession) -> Option<&'a Stage> {
        None
    }

    pub fn draw(
        &mut self,
        _: &mut GameSession,
        _: &mut Renderer,
        _: &Gpu,
        _: &wgpu::TextureView,
        _: [u32; 2],
    ) -> bool {
        false
    }

    pub(crate) fn paint_windowed(
        &mut self,
        _: &egui::Context,
        _: &UiTheme,
        _: &mut GameSession,
        _: InputDevice,
        _visible: bool,
        _offline: bool,
    ) {
    }

    pub(crate) fn sync_soundtrack(&mut self, _: &mut GameSession, _: bool) {}
}

pub(crate) enum Stage {}

impl Stage {
    pub fn controls(&self) -> (bool, bool, bool) {
        match *self {}
    }

    pub fn scene(&self) -> (&Snapshot, &Ride, View) {
        match *self {}
    }

    pub(crate) fn pad_feedback(
        &self,
        _: &mut HapticMix,
        _: &HapticsConfig,
        _: f32,
        _: f32,
    ) -> HapticFrame {
        match *self {}
    }
}

impl GameSession {
    pub(crate) fn begin_ridge_capture(&mut self) {}

    pub(crate) fn end_ridge_capture(&mut self) {}
}

#[derive(Default)]
pub(crate) struct Show;

impl Show {
    pub(crate) fn moonlit(&self) -> bool {
        false
    }

    pub(crate) fn fit_replay(&mut self, hill: &Slope, _: &Snapshot, _: [[Vec3; 2]; 2]) {
        match *hill {}
    }

    pub fn resolve<'a>(
        &'a mut self,
        _: &Gpu,
        t: &'a Targets,
        _: &wgpu::Buffer,
    ) -> &'a wgpu::TextureView {
        &t.hdr
    }

    pub fn draw(&self, _: &mut wgpu::CommandEncoder, _: &Targets) {}
}

pub(crate) enum Slope {}

impl Slope {
    pub fn seek(&self, _: f64) {
        match *self {}
    }

    pub fn wave(&self) -> Vec4 {
        match *self {}
    }

    pub fn bed(&self, _: f64, _: f64) -> SurfacePoint {
        match *self {}
    }

    pub fn drive(&self, _: &mut Sim, _: InputFrame) -> InputFrame {
        match *self {}
    }
}

impl Terrain for Slope {
    fn surface(&self, _: f64, _: f64) -> SurfacePoint {
        match *self {}
    }

    fn profile(&self, _: f64, _: f64, _: &mut ContactProfile) {
        match *self {}
    }

    fn appearance(&self, _: f64, _: f64) -> SurfaceDesc {
        match *self {}
    }

    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {
        match *self {}
    }

    fn bounds(&self) -> Bounds {
        match *self {}
    }
}
