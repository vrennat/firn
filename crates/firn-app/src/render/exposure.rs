//! Native exports re-rasterize one prepared scene. Keep the 4x MSAA coverage
//! inside every shaded sample and reuse the same full-size targets throughout.
use super::*;

const SHADER: &str = concat!(include_str!("../post.wgsl"), include_str!("exposure.wgsl"));

// Sixteenths of a pixel. Each axis visits every stratum once, in opposite
// pairs. A fixed pattern avoids adding a new source of shimmer in motion.
const MOVIE: &[[i8; 2]] = &[[2, -6], [-2, 6], [6, 2], [-6, -2]];
const PHOTO: &[[i8; 2]] = &[
    [-1, -3],
    [1, 3],
    [-5, -5],
    [5, 5],
    [-7, 1],
    [7, -1],
    [-3, 7],
    [3, -7],
];

#[derive(Clone)]
pub(super) struct Projection {
    pub aspect: f32,
    offsets: &'static [[i8; 2]],
    grade: RenderPipeline,
}

/// One per shutter press or movie, including the pipelines for stable
/// interpolation on thin triangles. Only the resolved frame leaves the GPU.
pub(crate) struct Export {
    projection: Projection,
    size: [u32; 2],
    sum: TextureView,
    resolve: RenderPipeline,
    inputs: BindGroup,
    still: Option<still::Still>,
    blown: glam::DVec2,
}

impl Export {
    pub(super) fn photo(
        g: &Gpu,
        r: &Renderer,
        format: TextureFormat,
        size: [u32; 2],
        window: [u32; 2],
    ) -> Self {
        Self::new(g, r, format, size, window, PHOTO)
    }

    pub(crate) fn movie(
        g: &Gpu,
        r: &Renderer,
        format: TextureFormat,
        size: [u32; 2],
        window: [u32; 2],
    ) -> Self {
        Self::new(g, r, format, size, window, MOVIE)
    }

    fn new(
        g: &Gpu,
        r: &Renderer,
        format: TextureFormat,
        size: [u32; 2],
        [w, h]: [u32; 2],
        offsets: &'static [[i8; 2]],
    ) -> Self {
        let d = &g.device;
        let module = shader(d, SHADER);
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let mut state = ColorTargetState::from(HDR);
        state.blend = Some(BlendState {
            color: add,
            alpha: add,
        });
        let grade = pipeline(
            d,
            &module,
            None,
            "whole",
            Some(("accumulate", state)),
            &[],
            None,
            1,
        );
        let sum = texture(
            d,
            "Exposure",
            size[0],
            size[1],
            1,
            HDR,
            1,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let resolve = pipeline(
            d,
            &module,
            None,
            "screen",
            Some(("printExposure", format.into())),
            &[],
            None,
            1,
        );
        let inputs = d.create_bind_group(&BindGroupDescriptor {
            label: Some("Exposure"),
            layout: &resolve.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: r.post.params.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(&sum),
                },
            ],
        });
        Self {
            projection: Projection {
                // Chroma alignment may round the output dimensions. Preserve
                // the original frustum, including the wide-lens bend.
                aspect: w.max(1) as f32 / h.max(1) as f32,
                offsets,
                grade,
            },
            size,
            sum,
            resolve,
            inputs,
            still: None,
            blown: r.particles.blown,
        }
    }

    pub(crate) fn render(
        &mut self,
        g: &Gpu,
        r: &mut Renderer,
        target: &TextureView,
        scene: impl FnOnce(&mut Renderer, &TextureView, [u32; 2]),
    ) {
        std::mem::swap(&mut r.particles.blown, &mut self.blown);
        std::mem::swap(&mut r.still, &mut self.still);
        if r.still.is_none() {
            r.freeze(g);
        }
        r.exposure = Some(self.projection.clone());
        r.offscreen(|r| scene(r, &self.sum, self.size));
        r.exposure = None;
        std::mem::swap(&mut r.still, &mut self.still);
        std::mem::swap(&mut r.particles.blown, &mut self.blown);
        let mut enc = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[attachment(target, None, LoadOp::Clear(Color::BLACK))],
                ..Default::default()
            });
            pass.set_pipeline(&self.resolve);
            pass.set_bind_group(0, &self.inputs, &[]);
            pass.draw(0..3, 0..1);
        }
        g.queue.submit([enc.finish()]);
    }
}

fn shifted(mut frame: Frame, [x, y]: [i8; 2]) -> Frame {
    // Move the film plane, never the eye. Move both ends of the shutter
    // together so neither motion blur nor the snow filter sees the jitter.
    let delta = glam::Vec3::new(
        -f32::from(x) * frame.viewport.z / 8.,
        f32::from(y) * frame.viewport.w / 8.,
        0.,
    );
    let shift = Mat4::from_translation(delta);
    let undo = Mat4::from_translation(-delta);
    frame.vp = shift * frame.vp;
    frame.inverse *= undo;
    frame.previous = shift * frame.previous * undo;
    frame
}

impl Renderer {
    pub(super) fn draw_samples(
        &mut self,
        g: &Gpu,
        sum: &TextureView,
        frame: Frame,
        picture: Settings,
        take: Take,
        crystals: bool,
        exposure: &Projection,
    ) {
        let size = self.targets.as_ref().unwrap().size;
        for (i, &offset) in exposure.offsets.iter().enumerate() {
            let ray = shifted(frame, offset);
            g.queue
                .write_buffer(&self.frames[0], 0, bytemuck::bytes_of(&ray));
            let mut enc = g.device.create_command_encoder(&Default::default());
            self.draw_sample(
                g,
                &mut enc,
                sum,
                picture,
                size,
                Take {
                    previous: ray.previous,
                    focus_phase: i as f32 * (std::f32::consts::TAU / PHOTO.len() as f32),
                    ..take
                },
                crystals,
                true,
                Some((&exposure.grade, i != 0)),
            );
            // Queue writes precede the next submission. Each sample needs
            // its own submission or all of them see the last projection.
            g.queue.submit([enc.finish()]);
        }
    }
}

#[cfg(test)]
mod tests;
