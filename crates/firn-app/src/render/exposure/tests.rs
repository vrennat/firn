use super::*;
use bytemuck::Zeroable;
use firn_sim::test_hill::Lane;

#[test]
fn exposure_shader_uses_the_same_film_as_the_viewfinder() {
    let source = whole(SHADER);
    let module = wgpu::naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap();
}

#[test]
fn rays_cover_the_pixel_without_moving_the_camera_or_shutter() {
    let view = View {
        roll: 0.27,
        ..Default::default()
    };
    let vp = view.matrix(1.6);
    let previous = Mat4::from_rotation_y(0.1) * vp.inverse();
    let frame = Frame {
        vp,
        inverse: vp.inverse(),
        previous,
        viewport: Vec4::new(320., 200., 1. / 320., 1. / 200.),
        ..Frame::zeroed()
    };
    let point = Vec4::new(0.2, 0.3, 1., 1.);
    let centre = vp * point;
    for pattern in [MOVIE, PHOTO] {
        let mut axes = [Vec::new(), Vec::new()];
        for &offset in pattern {
            let ray = shifted(frame, offset);
            let clip = ray.vp * point;
            assert!((ray.inverse * clip).abs_diff_eq(point, 1e-5));
            let delta = clip - centre;
            assert!(
                (ray.previous * clip - delta * (previous * centre).w)
                    .abs_diff_eq(previous * centre, 1e-5)
            );
            axes[0].push((-delta.x * 160. * 16.).round() as i8);
            axes[1].push((delta.y * 100. * 16.).round() as i8);
        }
        for mut axis in axes {
            axis.sort_unstable();
            let half = 8 / pattern.len() as i8;
            assert_eq!(
                axis,
                ((half - 8)..8)
                    .step_by(2 * half as usize)
                    .collect::<Vec<_>>()
            );
        }
    }
}

// Compare with the area of the part of a pixel below a shader edge
// x + slope * y <= t. MSAA coverage alone shades a triangle's interior once.
#[test]
fn subpixel_shading_reduces_edge_error() {
    fn rms(pattern: &[[i8; 2]]) -> f64 {
        let mut error = 0.;
        for m in -16..=16 {
            let slope = f64::from(m) / 16.;
            let b = slope.abs();
            for n in -64..=64 {
                let t = f64::from(n) / 64.;
                let h = t + (1. + b) / 2.;
                let square = |x: f64| x.max(0.).powi(2);
                let area = if b == 0. {
                    h.clamp(0., 1.)
                } else {
                    (square(h) - square(h - b) - square(h - 1.) + square(h - b - 1.)) / (2. * b)
                };
                let hits = pattern
                    .iter()
                    .filter(|&&[x, y]| f64::from(x) + slope * f64::from(y) <= 16. * t)
                    .count();
                error += (hits as f64 / pattern.len() as f64 - area).powi(2);
            }
        }
        (error / (33. * 129.)).sqrt()
    }
    let [one, movie, photo] = [&[[0, 0]][..], MOVIE, PHOTO].map(rms);
    assert!(
        one > 0.2 && movie < 0.08 && photo < 0.05,
        "{one} {movie} {photo}"
    );
}

#[test]
#[ignore = "requires a headless WebGPU adapter"]
fn frozen_test_hill_against_sixteen_rays() {
    const SIZE: [u32; 2] = [192, 108];
    const GRID: [[i8; 2]; 16] = {
        let mut grid = [[0; 2]; 16];
        let mut i = 0;
        while i < 16 {
            grid[i] = [(i % 4) as i8 * 4 - 6, (i / 4) as i8 * 4 - 6];
            i += 1;
        }
        grid
    };
    let g = pollster::block_on(Gpu::new(&Instance::default(), None));
    let format = TextureFormat::Bgra8UnormSrgb;
    let mut r = Renderer::new(&g, format);
    r.in_play();
    crate::settings::GraphicsTier::Low.apply(&mut r.cfg);
    r.cfg.scale = 0.5;
    r.cfg.effects = 0.;
    r.cfg.particles = 0.25;
    r.cfg.meter = 0.;
    let mut ride = Ride::new(Lane::Powder);
    let snapshot = ride.snapshot().clone();
    let view = View {
        eye: DVec3::new(52., ride.hill.height(52., 158.) + 2., 158.),
        direction: DVec3::new(0.45, -0.32, 0.9).normalize(),
        roll: 0.13,
        ..Default::default()
    };
    let image = texture(
        &g.device,
        "Test Hill",
        SIZE[0],
        SIZE[1],
        1,
        format,
        1,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
    );
    let target = image.create_view(&Default::default());
    let mut export = Export::movie(&g, &r, format, SIZE, SIZE);
    let mut shoot = |pattern: &'static [[i8; 2]]| {
        export.projection.offsets = pattern;
        r.camera_cut();
        let wind = r.particles.blown;
        export.render(&g, &mut r, &target, |r, target, size| {
            assert!(!r.cfg.low && !r.cfg.medium && !r.clip.live && !r.trails.budgeted);
            assert_eq!([r.cfg.scale, r.cfg.effects, r.cfg.particles], [1.; 3]);
            r.draw_with_snow(
                &g,
                target,
                size,
                &mut ride,
                &snapshot,
                view,
                Some(vec![]),
                None,
            );
        });
        assert!(r.cfg.low && r.cfg.medium && r.clip.live && r.trails.budgeted);
        assert_eq!(
            [r.cfg.scale, r.cfg.effects, r.cfg.particles],
            [0.5, 0., 0.25]
        );
        assert!(r.still.is_none() && r.exposure.is_none());
        assert_eq!(r.particles.blown, wind);
        assert_eq!(
            r.history,
            Some((view.matrix(16. / 9.), view.eye, snapshot.time))
        );
        crate::capture::read_pixels(&g, &image, image.size())
    };
    // Warm the terrain window before measuring a single frozen instant.
    shoot(&[[0, 0]]);
    let one = shoot(&[[0, 0]]);
    let movie = shoot(MOVIE);
    let photo = shoot(PHOTO);
    let reference = shoot(&GRID);
    let [before, clip, still] = [one, movie, photo].map(|a| {
        let sum: f64 = a
            .iter()
            .zip(&reference)
            .map(|(&p, &q)| f64::from(p.abs_diff(q)).powi(2))
            .sum();
        (sum / (3 * SIZE[0] * SIZE[1]) as f64).sqrt()
    });
    println!("RGB byte RMS against 16 samples: centre {before}, clip {clip}, photo {still}");
    assert!(before > 0. && clip < before && still < before);
    assert_eq!(ride.snapshot(), &snapshot);
}
