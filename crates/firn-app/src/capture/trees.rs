//! Controlled single-tree drive and orbit pop-in capture (`--capture trees --out DIR`).
//!
//! Renders a single isolated conifer both with normal LOD and with LOD held fixed at 0
//! (plus an empty background pass for exact tree masking), measures per-frame pixel error
//! and frame-to-frame excess pop-in beyond camera motion, writes `metrics.csv`, and saves
//! cropped comparison PNGs of the worst jumps and selected distances.
use super::{Gpu, Renderer, read_pixels, save};
use crate::{camera::View, ride::Ride, settings::TimeOfDay};
use firn_sim::{
    terrain::{Obstacle, ObstacleKind},
    test_hill::Lane,
};
use glam::{DVec3, Vec3};
use std::{fmt::Write, path::Path};

fn env_str(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn env_f64(name: &str, default: f64) -> f64 {
    env_str(name)
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn env_usize(name: &str, default: usize) -> usize {
    env_str(name)
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn daylight(renderer: &mut Renderer, name: &str) -> Result<(), String> {
    let time = TimeOfDay::ALL
        .into_iter()
        .find(|t| t.label().replace(' ', "").eq_ignore_ascii_case(name))
        .ok_or("unknown time of day")?;
    time.apply(&mut renderer.cfg);
    Ok(())
}

#[derive(Clone, Copy)]
struct Box2 {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl Box2 {
    fn w(self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }
    fn h(self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }
}

fn tree_bbox(view: View, tree: &Obstacle, width: u32, height: u32) -> Box2 {
    let aspect = width as f32 / height as f32;
    let vp = view.matrix(aspect);
    let r = (0.65 * tree.height) as f32;
    let h = (1.06 * tree.height) as f32;
    let base = (tree.position - view.eye).as_vec3();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &dy in &[-0.08 * h, h] {
        for &dx in &[-r, r] {
            for &dz in &[-r, r] {
                let p = base + Vec3::new(dx, dy, dz);
                let clip = vp * p.extend(1.0);
                if clip.w > 1e-4 {
                    let ndc_x = clip.x / clip.w;
                    let ndc_y = clip.y / clip.w;
                    let px = (ndc_x * 0.5 + 0.5) * width as f32;
                    let py = (0.5 - ndc_y * 0.5) * height as f32;
                    min_x = min_x.min(px);
                    max_x = max_x.max(px);
                    min_y = min_y.min(py);
                    max_y = max_y.max(py);
                }
            }
        }
    }
    let pad = 8.0;
    let x0 = (min_x - pad)
        .floor()
        .clamp(0.0, width.saturating_sub(1) as f32) as u32;
    let y0 = (min_y - pad)
        .floor()
        .clamp(0.0, height.saturating_sub(1) as f32) as u32;
    let x1 = (max_x + pad).ceil().clamp(x0 as f32 + 1.0, width as f32) as u32;
    let y1 = (max_y + pad).ceil().clamp(y0 as f32 + 1.0, height as f32) as u32;
    Box2 { x0, y0, x1, y1 }
}

fn luma(rgb: [u8; 3]) -> f64 {
    0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])
}

fn pixel(buf: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * width + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2]]
}

fn diff_max(a: [u8; 3], b: [u8; 3]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

struct FrameMetrics {
    frame: usize,
    dist: f64,
    azim_deg: f64,
    elev_deg: f64,
    tree_px: usize,
    err_mae: f64,
    err_rms: f64,
    luma_bias: f64,
    cov_ratio: f64,
    step_norm_rms: f64,
    step_ref_rms: f64,
    excess_step_rms: f64,
    err_diff_rms: f64,
    luma_jump: f64,
    cov_jump: f64,
    bbox: Box2,
}

fn crop_side_by_side(
    norm: &[u8],
    ref0: &[u8],
    width: u32,
    height: u32,
    bbox: Box2,
) -> (wgpu::Extent3d, Vec<u8>) {
    // Pad crop to at least 160x160 centered on bbox so far trees are easy to inspect.
    let cx = (bbox.x0 + bbox.x1) / 2;
    let cy = (bbox.y0 + bbox.y1) / 2;
    let cw = bbox.w().max(160).min(width);
    let ch = bbox.h().max(160).min(height);
    let x0 = cx.saturating_sub(cw / 2).min(width - cw);
    let y0 = cy.saturating_sub(ch / 2).min(height - ch);
    let gap = 4u32;
    let out_w = cw * 2 + gap;
    let out_h = ch;
    let mut out = vec![0u8; (out_w * out_h * 4) as usize];
    for y in 0..ch {
        for x in 0..cw {
            let src = (((y0 + y) * width + (x0 + x)) * 4) as usize;
            let dst_l = ((y * out_w + x) * 4) as usize;
            let dst_r = ((y * out_w + cw + gap + x) * 4) as usize;
            out[dst_l..dst_l + 4].copy_from_slice(&norm[src..src + 4]);
            out[dst_r..dst_r + 4].copy_from_slice(&ref0[src..src + 4]);
        }
        for gx in 0..gap {
            let dst = ((y * out_w + cw + gx) * 4) as usize;
            out[dst..dst + 4].copy_from_slice(&[220, 40, 40, 255]);
        }
    }
    let extent = wgpu::Extent3d {
        width: out_w,
        height: out_h,
        depth_or_array_layers: 1,
    };
    (extent, out)
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let mode = env_str("MODE").unwrap_or_else(|| "approach".into());
    let shape = env_usize("SHAPE", 0);
    let tree_height = env_f64("HEIGHT", 14.0);
    let fov = env_f64("FOV", 60.0);
    let speed = env_f64("SPEED", 30.0);
    let dt = env_f64("DT", 1.0 / 60.0);
    let start_d = env_f64("START", 300.0);
    let end_d = env_f64("END", 5.0);
    let offset_x = env_f64("OFFSET", 0.0);
    let cam_y = env_f64("CAM_Y", 2.5);
    let save_mode = env_str("SAVE").unwrap_or_else(|| "jumps".into());
    let sun_name = env_str("SUN").unwrap_or_else(|| "dawn".into());
    daylight(&mut renderer, &sun_name)?;
    if env_str("SHADE").is_some() {
        renderer.cfg.sun = [0.1, 0.17, -0.98];
    }

    let mut ride = Ride::new(Lane::Groomed);
    let s = ride.advance(0.0, Default::default());

    let tx = 20.0;
    let tz = 420.0;
    let ty = ride.hill.height(tx, tz);
    let tree = Obstacle {
        kind: ObstacleKind::Tree,
        position: DVec3::new(tx, ty, tz),
        radius: 0.25,
        height: tree_height,
        variant: shape as u32,
    };
    let empty_tree = Obstacle {
        height: 0.0,
        ..tree
    };
    let center = tree.position + DVec3::Y * (0.48 * tree_height);

    // Build camera trajectory.
    let mut views: Vec<(f64, f64, f64, View)> = Vec::new();
    match mode.as_str() {
        "orbit" => {
            let dist = env_f64("DIST", 120.0);
            let elev_deg = env_f64("ELEV", 15.0);
            let elev = elev_deg.to_radians();
            let steps = env_usize("STEPS", 180);
            let span_deg = env_f64("SPAN", 90.0);
            for i in 0..=steps {
                let az_deg = span_deg * i as f64 / steps.max(1) as f64;
                let az = az_deg.to_radians();
                let horiz = dist * elev.cos();
                let eye =
                    center + DVec3::new(horiz * az.sin(), dist * elev.sin(), -horiz * az.cos());
                let dir = (center - eye).normalize();
                views.push((
                    dist,
                    az_deg,
                    elev_deg,
                    View {
                        eye,
                        direction: dir,
                        roll: 0.0,
                        fov,
                        ..Default::default()
                    },
                ));
            }
        }
        "strip" => {
            let dists_str = env_str("DISTS")
                .unwrap_or_else(|| "260,180,120,102,95,88,55,49,43,25,22,19,12".into());
            for tok in dists_str.split(',') {
                let d: f64 = tok.trim().parse().map_err(|_| "bad DISTS")?;
                let ez = tz - d;
                let ex = tx + offset_x;
                let ey = ride.hill.height(ex, ez) + cam_y;
                let eye = DVec3::new(ex, ey, ez);
                let delta = center - eye;
                let dist = delta.length();
                let az_deg = (eye.x - center.x).atan2(-(eye.z - center.z)).to_degrees();
                let elev_deg = ((eye.y - center.y) / dist).asin().to_degrees();
                views.push((
                    dist,
                    az_deg,
                    elev_deg,
                    View {
                        eye,
                        direction: delta.normalize(),
                        roll: 0.0,
                        fov,
                        ..Default::default()
                    },
                ));
            }
        }
        _ => {
            // Straight approach from start_d to end_d at constant speed & dt.
            let step_m = speed * dt;
            let count = ((start_d - end_d) / step_m).ceil().max(1.0) as usize;
            for i in 0..=count {
                let z_dist = (start_d - step_m * i as f64).max(end_d);
                let ez = tz - z_dist;
                let ex = tx + offset_x;
                let ey = ride.hill.height(ex, ez) + cam_y;
                let eye = DVec3::new(ex, ey, ez);
                let delta = center - eye;
                let dist = delta.length();
                let az_deg = (eye.x - center.x).atan2(-(eye.z - center.z)).to_degrees();
                let elev_deg = ((eye.y - center.y) / dist).asin().to_degrees();
                views.push((
                    dist,
                    az_deg,
                    elev_deg,
                    View {
                        eye,
                        direction: delta.normalize(),
                        roll: 0.0,
                        fov,
                        ..Default::default()
                    },
                ));
            }
        }
    }

    let extent = texture.size();
    let [width, height] = [extent.width, extent.height];
    let target = texture.create_view(&Default::default());

    // Warm up clipmap / pipelines once.
    renderer.set_single_tree(Some(tree));
    renderer.set_tree_lod(None);
    renderer.camera_cut();
    renderer.draw(gpu, &target, [width, height], &mut ride, &s, views[0].3);

    let mut csv = String::from(
        "frame,dist,azim_deg,elev_deg,tree_px,err_mae,err_rms,luma_bias,cov_ratio,step_norm_rms,step_ref_rms,excess_step_rms,err_diff_rms,luma_jump,cov_jump\n",
    );
    let mut records: Vec<FrameMetrics> = Vec::with_capacity(views.len());
    let mut prev_norm: Option<Vec<u8>> = None;
    let mut prev_ref: Option<Vec<u8>> = None;
    let mut prev_bg: Option<Vec<u8>> = None;
    let mut prev_bbox: Option<Box2> = None;
    let mut prev_luma = 0.0f64;
    let mut prev_cov = 1.0f64;

    // Keep snapshots of top jump frames so we can save before/after crops without re-rendering.
    let mut saved_frames: Vec<(usize, f64, Box2, Vec<u8>, Vec<u8>)> = Vec::new();

    for (idx, &(dist, azim_deg, elev_deg, view)) in views.iter().enumerate() {
        let bbox = tree_bbox(view, &tree, width, height);

        // 1. Background (no tree)
        renderer.set_single_tree(Some(empty_tree));
        renderer.set_tree_lod(None);
        renderer.camera_cut();
        renderer.draw(gpu, &target, [width, height], &mut ride, &s, view);
        let bg = read_pixels(gpu, texture, extent);

        // 2. Normal LOD
        renderer.set_single_tree(Some(tree));
        renderer.set_tree_lod(None);
        renderer.camera_cut();
        renderer.draw(gpu, &target, [width, height], &mut ride, &s, view);
        let norm = read_pixels(gpu, texture, extent);

        // 3. Fixed LOD 0 reference
        renderer.set_single_tree(Some(tree));
        renderer.set_tree_lod(Some(0));
        renderer.camera_cut();
        renderer.draw(gpu, &target, [width, height], &mut ride, &s, view);
        let ref0 = read_pixels(gpu, texture, extent);

        let mut tree_px = 0usize;
        let mut norm_px = 0usize;
        let mut ref_px = 0usize;
        let mut err_abs = 0.0f64;
        let mut err_sq = 0.0f64;
        let mut luma_diff = 0.0f64;

        for y in bbox.y0..bbox.y1 {
            for x in bbox.x0..bbox.x1 {
                let pb = pixel(&bg, width, x, y);
                let pn = pixel(&norm, width, x, y);
                let pr = pixel(&ref0, width, x, y);
                let in_n = diff_max(pn, pb) > 2;
                let in_r = diff_max(pr, pb) > 2;
                if in_n {
                    norm_px += 1;
                }
                if in_r {
                    ref_px += 1;
                }
                if in_n || in_r {
                    tree_px += 1;
                    for c in 0..3 {
                        let d = f64::from(pn[c]) - f64::from(pr[c]);
                        err_abs += d.abs();
                        err_sq += d * d;
                    }
                    luma_diff += luma(pn) - luma(pr);
                }
            }
        }
        let denom = tree_px.max(1) as f64;
        let err_mae = err_abs / (denom * 3.0);
        let err_rms = (err_sq / (denom * 3.0)).sqrt();
        let luma_bias = luma_diff / denom;
        let cov_ratio = norm_px as f64 / ref_px.max(1) as f64;

        let (mut step_norm_rms, mut step_ref_rms, mut excess_step_rms, mut err_diff_rms) =
            (0.0, 0.0, 0.0, 0.0);
        let mut luma_jump = 0.0;
        let mut cov_jump = 0.0;

        if let (Some(pn0), Some(pr0), Some(pb0), Some(bb0)) =
            (&prev_norm, &prev_ref, &prev_bg, prev_bbox)
        {
            let ux0 = bbox.x0.min(bb0.x0);
            let uy0 = bbox.y0.min(bb0.y0);
            let ux1 = bbox.x1.max(bb0.x1);
            let uy1 = bbox.y1.max(bb0.y1);
            let mut union_px = 0usize;
            let mut sn_sq = 0.0f64;
            let mut sr_sq = 0.0f64;
            let mut ed_sq = 0.0f64;
            for y in uy0..uy1 {
                for x in ux0..ux1 {
                    let b1 = pixel(&bg, width, x, y);
                    let n1 = pixel(&norm, width, x, y);
                    let r1 = pixel(&ref0, width, x, y);
                    let b0 = pixel(pb0, width, x, y);
                    let n0 = pixel(pn0, width, x, y);
                    let r0 = pixel(pr0, width, x, y);
                    let active = diff_max(n1, b1) > 2
                        || diff_max(r1, b1) > 2
                        || diff_max(n0, b0) > 2
                        || diff_max(r0, b0) > 2;
                    if active {
                        union_px += 1;
                        for c in 0..3 {
                            let dn = f64::from(n1[c]) - f64::from(n0[c]);
                            let dr = f64::from(r1[c]) - f64::from(r0[c]);
                            let de = (f64::from(n1[c]) - f64::from(r1[c]))
                                - (f64::from(n0[c]) - f64::from(r0[c]));
                            sn_sq += dn * dn;
                            sr_sq += dr * dr;
                            ed_sq += de * de;
                        }
                    }
                }
            }
            let ud = (union_px.max(1) * 3) as f64;
            step_norm_rms = (sn_sq / ud).sqrt();
            step_ref_rms = (sr_sq / ud).sqrt();
            excess_step_rms = (step_norm_rms - step_ref_rms).max(0.0);
            err_diff_rms = (ed_sq / ud).sqrt();
            luma_jump = (luma_bias - prev_luma).abs();
            cov_jump = (cov_ratio - prev_cov).abs();
        }

        writeln!(
            csv,
            "{idx},{dist:.2},{azim_deg:.2},{elev_deg:.2},{tree_px},{err_mae:.3},{err_rms:.3},{luma_bias:.3},{cov_ratio:.4},{step_norm_rms:.3},{step_ref_rms:.3},{excess_step_rms:.3},{err_diff_rms:.3},{luma_jump:.3},{cov_jump:.4}"
        )
        .unwrap();

        if save_mode == "all" || mode == "strip" {
            let (cext, crop) = crop_side_by_side(&norm, &ref0, width, height, bbox);
            save(
                &out.join(format!("{mode}-{idx:04}-d{:.0}.png", dist)),
                cext,
                &crop,
            )?;
        } else if save_mode == "jumps" && idx > 0 {
            // Keep candidate if it's among the largest err_diff_rms jumps so far.
            if saved_frames.len() < 12
                || err_diff_rms
                    > saved_frames
                        .iter()
                        .map(|x| x.1)
                        .fold(f64::INFINITY, f64::min)
            {
                saved_frames.push((idx, err_diff_rms, bbox, norm.clone(), ref0.clone()));
                saved_frames.sort_by(|a, b| b.1.total_cmp(&a.1));
                saved_frames.truncate(12);
            }
        }

        records.push(FrameMetrics {
            frame: idx,
            dist,
            azim_deg,
            elev_deg,
            tree_px,
            err_mae,
            err_rms,
            luma_bias,
            cov_ratio,
            step_norm_rms,
            step_ref_rms,
            excess_step_rms,
            err_diff_rms,
            luma_jump,
            cov_jump,
            bbox,
        });

        prev_norm = Some(norm);
        prev_ref = Some(ref0);
        prev_bg = Some(bg);
        prev_bbox = Some(bbox);
        prev_luma = luma_bias;
        prev_cov = cov_ratio;
    }

    std::fs::write(out.join(format!("{mode}-metrics.csv")), &csv).map_err(|e| e.to_string())?;

    for (rank, (idx, score, bbox, norm, ref0)) in saved_frames.iter().enumerate() {
        let m = &records[*idx];
        let (cext, crop) = crop_side_by_side(norm, ref0, width, height, *bbox);
        save(
            &out.join(format!(
                "{mode}-jump{:02}-f{:04}-d{:.1}-ed{:.1}.png",
                rank + 1,
                idx,
                m.dist,
                score
            )),
            cext,
            &crop,
        )?;
    }

    // Print summary stats and top 15 jumps by err_diff_rms and excess_step_rms.
    let n = records.len().max(1) as f64;
    let mean_mae = records.iter().map(|r| r.err_mae).sum::<f64>() / n;
    let mean_rms = records.iter().map(|r| r.err_rms).sum::<f64>() / n;
    let mean_ed = records.iter().skip(1).map(|r| r.err_diff_rms).sum::<f64>()
        / records.len().saturating_sub(1).max(1) as f64;
    let max_ed = records
        .iter()
        .skip(1)
        .map(|r| r.err_diff_rms)
        .fold(0.0, f64::max);
    let max_ex = records
        .iter()
        .skip(1)
        .map(|r| r.excess_step_rms)
        .fold(0.0, f64::max);
    let max_luma_j = records
        .iter()
        .skip(1)
        .map(|r| r.luma_jump)
        .fold(0.0, f64::max);
    let max_cov_j = records
        .iter()
        .skip(1)
        .map(|r| r.cov_jump)
        .fold(0.0, f64::max);
    eprintln!(
        "=== TREES {mode} (shape={shape}, h={tree_height:.1}m, n={}, {}x{}) ===",
        records.len(),
        width,
        height
    );
    eprintln!(
        "  mean_err_mae={mean_mae:.2}  mean_err_rms={mean_rms:.2}  mean_err_diff_rms={mean_ed:.2}  max_err_diff_rms={max_ed:.2}  max_excess_step_rms={max_ex:.2}  max_luma_jump={max_luma_j:.2}  max_cov_jump={max_cov_j:.3}"
    );
    let mut ranked: Vec<&FrameMetrics> = records.iter().skip(1).collect();
    ranked.sort_by(|a, b| b.err_diff_rms.total_cmp(&a.err_diff_rms));
    eprintln!("  Top 15 jumps by err_diff_rms:");
    eprintln!(
        "  {:>5} {:>6} {:>6} {:>6} {:>6} {:>7} {:>7} {:>7} {:>7} {:>6} {:>6}",
        "frame",
        "dist",
        "azim",
        "elev",
        "px",
        "err_df",
        "excess",
        "s_norm",
        "s_ref",
        "lumaB",
        "covR"
    );
    for r in ranked.iter().take(15) {
        eprintln!(
            "  {:>5} {:>6.1} {:>6.1} {:>6.1} {:>6} {:>7.2} {:>7.2} {:>7.2} {:>7.2} {:>+6.1} {:>6.3}  (box {}x{})",
            r.frame,
            r.dist,
            r.azim_deg,
            r.elev_deg,
            r.tree_px,
            r.err_diff_rms,
            r.excess_step_rms,
            r.step_norm_rms,
            r.step_ref_rms,
            r.luma_bias,
            r.cov_ratio,
            r.bbox.w(),
            r.bbox.h()
        );
    }
    Ok(())
}
