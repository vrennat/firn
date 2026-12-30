//! Full-size stills use the displayed pose, snow tiles and GPU spray ring.
//! Draw directly into a private texture. Neither egui nor the build badge
//! ever sees this target.
use super::*;
use std::sync::mpsc;

const PICKER: &str = concat!(include_str!("../light.wgsl"), include_str!("focus.wgsl"));

fn photo_size([w, h]: [u32; 2], limit: u32) -> [u32; 2] {
    // Preserve the framing on ultrawide and portrait displays too. Bound
    // both the longest edge and the multisampled HDR working set.
    let long = f64::from(w.max(h).max(1));
    let pixels = f64::from(w) * f64::from(h);
    #[cfg(target_arch = "wasm32")]
    let edge = long.clamp(2560., 3840.);
    #[cfg(not(target_arch = "wasm32"))]
    let edge = 3840.0_f64;
    let factor = (edge.min(f64::from(limit)) / long).min((3840. * 2160. / pixels.max(1.)).sqrt());
    [w, h].map(|n| ((f64::from(n) * factor).round() as u32).max(1))
}

impl Renderer {
    /// Read just one camera-relative point, only on a fresh focus request.
    /// Keep the original eye even when the camera moves before mapping finishes.
    pub(crate) fn focus_point(
        &mut self,
        gpu: &Gpu,
        eye: DVec3,
        uv: [f32; 2],
    ) -> mpsc::Receiver<Option<DVec3>> {
        let (tx, rx) = mpsc::channel();
        let Some(targets) = &self.targets else {
            return rx;
        };
        let d = &gpu.device;
        let pipe = self.focus_picker.get_or_insert_with(|| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some("Spot focus"),
                layout: None,
                module: &shader(d, PICKER),
                entry_point: Some("focusPoint"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let spot = buffer(d, 16, BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let read = buffer(d, 16, BufferUsages::MAP_READ);
        gpu.queue.write_buffer(&spot, 0, bytemuck::bytes_of(&uv));
        let group = bind(
            d,
            &pipe.get_bind_group_layout(0),
            &[
                self.frames[0].as_entire_binding(),
                BindingResource::TextureView(&targets.depth),
                spot.as_entire_binding(),
            ],
        );
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        enc.copy_buffer_to_buffer(&spot, 0, &read, 0, 16);
        gpu.queue.submit([enc.finish()]);
        read.clone().map_async(MapMode::Read, .., move |result| {
            if result.is_ok()
                && let Ok(bytes) = read.get_mapped_range(..)
            {
                let [x, y, z, depth]: [f32; 4] = bytemuck::pod_read_unaligned(&bytes);
                let point = (depth > 0.).then(|| eye + glam::Vec3::new(x, y, z).as_dvec3());
                let _ = tx.send(point);
            }
        });
        rx
    }

    pub(crate) fn photograph(
        &mut self,
        gpu: &Gpu,
        format: TextureFormat,
        window: [u32; 2],
        ride: &mut Ride,
        snapshot: &Snapshot,
        mut view: View,
        tiles: Option<&mut firn_sim::snow::SnowTiles>,
    ) -> Texture {
        // Both the native accumulation rays and the browser's single frame
        // keep the chosen plane and aperture, never the viewfinder overlay.
        view.shot.focus.peaking = false;
        let size = photo_size(window, gpu.device.limits().max_texture_dimension_2d);
        let image = texture(
            &gpu.device,
            "Photo",
            size[0],
            size[1],
            1,
            format,
            1,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        );
        let target = image.create_view(&Default::default());
        let scene = |r: &mut Renderer, target: &TextureView, size| {
            r.draw_with_snow(
                gpu,
                target,
                size,
                ride,
                snapshot,
                view,
                Some(Vec::new()),
                tiles,
            );
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let history = self.history;
            Export::photo(gpu, self, format, size, window).render(gpu, self, &target, scene);
            self.history = history;
        }
        #[cfg(target_arch = "wasm32")]
        self.offscreen(|r| scene(r, &target, size));
        image
    }

    pub(super) fn offscreen(&mut self, draw: impl FnOnce(&mut Self)) {
        let saved = self.cfg;
        let timing = self.timer.take();
        let live = std::mem::replace(&mut self.clip.live, false);
        let budgeted = std::mem::replace(&mut self.trails.budgeted, false);
        self.cfg.scale = 1.;
        self.cfg.glass = 0.;
        self.cfg.effects = 1.;
        self.cfg.low = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Lift adaptive limits, retaining explicit switches and artistic
            // settings applied by Settings::picture.
            self.cfg.medium = false;
            self.cfg.particles = 1.;
            self.far_map = None;
        }
        draw(self);
        self.trails.budgeted = budgeted;
        self.clip.live = live;
        self.timer = timing;
        self.cfg = saved;
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn photo_focus_picker_validates_with_the_scene_projection() {
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
    let source = whole(PICKER);
    let module = wgpu::naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap();
}

#[test]
fn still_resolution_follows_the_window_without_following_the_frame_budget() {
    if cfg!(target_arch = "wasm32") {
        assert_eq!(photo_size([960, 540], 8192), [2560, 1440]);
        assert_eq!(photo_size([600, 960], 8192), [1600, 2560]);
    } else {
        assert_eq!(photo_size([960, 540], 8192), [3840, 2160]);
        assert_eq!(photo_size([600, 960], 8192), [2277, 3643]);
    }
    assert_eq!(photo_size([5120, 1440], 8192), [3840, 1080]);
    assert_eq!(photo_size([3840, 2160], 2048), [2048, 1152]);
    assert_eq!(photo_size([4096, 4096], 8192), [2880; 2]);
}
