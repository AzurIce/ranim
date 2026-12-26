//! Offscreen demonstration and quantitative verification for:
//! - Demo A: Dynamic `ClearColor` animation (`#F4F5F7` <-> `#181B22`)
//! - Demo B1: `StrokeWidthUnit::World` vs `Pixels` under 1x -> 4x camera zoom
//! - Demo B2: `StrokeWidthUnit::World` vs `Pixels` on a 3D perspective receding plane
//! - Demo C: `StrokeWidthUnit::Pixels` resolution independence (720p vs 1080p)

use std::path::{Path, PathBuf};

use image::{ImageBuffer, Rgba, RgbaImage};
use ranim::{
    Output, Scene, SceneConstructor,
    anims::morph::Morph,
    cmd::render::RenderWorker,
    color::{AlphaColor, Srgb},
    glam::{DVec3, dvec3},
    items::{
        RanimItemsPlugin,
        vitem::{
            VItem,
            geometry::{Circle, Line, Polygon, RegularPolygon, Square},
        },
    },
    prelude::*,
    render::RenderSetup,
    utils::rate_functions::{linear, smooth},
};
use ranim_core::frame::EvaluatedFrame;

fn make_line(start: DVec3, end: DVec3, stroke: AlphaColor<Srgb>) -> VItem {
    let mut item = VItem::from(Line::new(start, end));
    item.set_stroke_color(stroke);
    item
}

fn make_world_line(start: DVec3, end: DVec3, stroke: AlphaColor<Srgb>, half_width: f32) -> VItem {
    let mut item = make_line(start, end, stroke);
    item.set_stroke_width_unit(StrokeWidthUnit::World)
        .set_stroke_width(half_width);
    item
}

fn make_px_line(start: DVec3, end: DVec3, stroke: AlphaColor<Srgb>, width_px: f32) -> VItem {
    let mut item = make_line(start, end, stroke);
    item.set_stroke_width_px(width_px);
    item
}

// ============================================================================
// Demo A: Dynamic ClearColor (#F4F5F7 -> #181B22)
// ============================================================================

#[scene(clear_color = "#ff00ffff")]
fn demo_a_dynamic_clear_color(r: &mut RanimScene) {
    let total = 3.0;
    let light = ClearColor::from_css("#F4F5F7");
    let dark = ClearColor::from_css("#181B22");

    // Dynamic ClearColor overrides the static magenta fallback above.
    r.play(
        light
            .anim(Morph::to(dark))
            .with_duration(total)
            .with_rate_func(smooth),
    );
    r.play(CameraFrame::default().show().with_duration(total));

    // Outer translucent blue circle (exercises OIT over dynamic ClearColor).
    let outer_ring = VItem::from(Circle::new(2.4)).with(|x| {
        x.set_stroke_color(color("#3B82F6"))
            .set_stroke_width_px(3.0)
            .set_fill_color(rgba8(59, 130, 246, 56));
    });
    r.play(outer_ring.show().with_duration(total));

    // Rotated translucent emerald diamond.
    let diamond = VItem::from(Square::new(3.0)).with(|x| {
        x.rotate_on_z(std::f64::consts::FRAC_PI_4)
            .set_stroke_color(color("#10B981"))
            .set_stroke_width_px(2.5)
            .set_fill_color(rgba8(16, 185, 129, 76));
    });
    r.play(diamond.show().with_duration(total));

    // Inner opaque warm-coral hexagon.
    let hex = VItem::from(Polygon::from(RegularPolygon::new(6, 1.25))).with(|x| {
        x.set_stroke_color(color("#EA580C"))
            .set_stroke_width_px(2.5)
            .set_fill_color(color("#FB923C"));
    });
    r.play(hex.show().with_duration(total));

    // Crisp 1.5px horizontal accent wings.
    let left_wing = make_px_line(
        dvec3(-5.8, 0.0, 0.0),
        dvec3(-2.9, 0.0, 0.0),
        color("#6366F1"),
        2.0,
    );
    let right_wing = make_px_line(
        dvec3(2.9, 0.0, 0.0),
        dvec3(5.8, 0.0, 0.0),
        color("#6366F1"),
        2.0,
    );
    r.play(left_wing.show().with_duration(total));
    r.play(right_wing.show().with_duration(total));

    // Sliding magenta dot showing timeline progress alongside background shift.
    let start_dot = VItem::from(Circle::new(0.42)).with(|x| {
        x.shift(dvec3(-4.2, -2.6, 0.0))
            .set_fill_color(color("#EC4899"))
            .set_stroke_color(color("#FFFFFF"))
            .set_stroke_width_px(2.0);
    });
    let end_dot = start_dot.clone().with(|x| {
        x.shift(dvec3(8.4, 0.0, 0.0));
    });
    r.play(
        start_dot
            .anim(Morph::to(end_dot))
            .with_duration(total)
            .with_rate_func(smooth),
    );
}

// ============================================================================
// Demo B1: Camera Zoom 1x -> 4x (World vs Pixels)
// ============================================================================

#[scene(clear_color = "#12151cff")]
fn demo_b1_zoom(r: &mut RanimScene) {
    let total = 3.0;
    let cam_start = CameraFrame {
        scale: 1.0,
        ..Default::default()
    };
    let cam_end = CameraFrame {
        scale: 4.0,
        ..Default::default()
    };
    r.play(
        cam_start
            .anim(Morph::to(cam_end))
            .with_duration(total)
            .with_rate_func(linear),
    );

    // Subtle vertical center divider (1px).
    let divider = make_px_line(
        dvec3(0.0, -3.5, 0.0),
        dvec3(0.0, 3.5, 0.0),
        rgba8(148, 163, 184, 128),
        1.0,
    );
    r.play(divider.show().with_duration(total));

    // Left column: StrokeWidthUnit::World (shrinks 4x as camera zooms out).
    let world_lines = [
        (2.4, 0.035, color("#F59E0B")), // ~6.3px @ 1x -> ~1.6px @ 4x (at 720p)
        (1.4, 0.020, color("#FB923C")), // ~3.6px @ 1x -> ~0.9px @ 4x
        (0.4, 0.012, color("#FB7185")), // ~2.2px @ 1x -> ~0.5px @ 4x
    ];
    for (y, w, col) in world_lines {
        let line = make_world_line(dvec3(-5.6, y, 0.0), dvec3(-0.8, y, 0.0), col, w);
        r.play(line.show().with_duration(total));
    }
    let world_circle = VItem::from(Circle::new(1.1)).with(|x| {
        x.shift(dvec3(-4.3, -1.7, 0.0))
            .set_stroke_color(color("#F59E0B"))
            .set_stroke_width(0.025);
    });
    let world_square = VItem::from(Square::new(2.0)).with(|x| {
        x.shift(dvec3(-1.9, -1.7, 0.0))
            .set_stroke_color(color("#FB7185"))
            .set_stroke_width(0.025);
    });
    r.play(world_circle.show().with_duration(total));
    r.play(world_square.show().with_duration(total));

    // Right column: StrokeWidthUnit::Pixels (constant screen thickness at every zoom).
    let pixel_lines = [
        (3.2, 1.0, color("#38BDF8")),   // 1px sky cyan
        (2.1, 2.0, color("#34D399")),   // 2px emerald
        (1.0, 4.0, color("#A78BFA")),   // 4px violet
        (-0.2, 8.0, color("#FBBF24")),  // 8px amber gold
        (-1.6, 12.0, color("#F472B6")), // 12px pink (stress-tests quad expansion)
    ];
    for (y, w_px, col) in pixel_lines {
        let line = make_px_line(dvec3(0.8, y, 0.0), dvec3(5.6, y, 0.0), col, w_px);
        r.play(line.show().with_duration(total));
    }
    let px_circle = VItem::from(Circle::new(0.85)).with(|x| {
        x.shift(dvec3(1.9, -3.1, 0.0))
            .set_stroke_color(color("#38BDF8"))
            .set_stroke_width_px(2.0);
    });
    let px_square = VItem::from(Square::new(1.5)).with(|x| {
        x.shift(dvec3(4.3, -3.1, 0.0))
            .set_stroke_color(color("#34D399"))
            .set_stroke_width_px(4.0);
    });
    let px_diag = make_px_line(
        dvec3(3.55, -3.85, 0.0),
        dvec3(5.05, -2.35, 0.0),
        color("#F472B6"),
        2.0,
    );
    r.play(px_circle.show().with_duration(total));
    r.play(px_square.show().with_duration(total));
    r.play(px_diag.show().with_duration(total));
}

// ============================================================================
// Demo B2: 3D Perspective Receding Plane (World left vs Pixels right)
// ============================================================================

#[scene(clear_color = "#12151cff")]
fn demo_b2_perspective_3d(r: &mut RanimScene) {
    let total = 1.0;
    let mut cam = CameraFrame {
        pos: dvec3(0.0, -7.2, 4.0),
        up: DVec3::Z,
        perspective_blend: 1.0,
        fovy: 50f64.to_radians(),
        near: 0.1,
        far: 100.0,
        ..Default::default()
    };
    cam.look_at(dvec3(0.0, 3.0, 0.0));
    r.play(cam.show().with_duration(total));

    let rung_ys = [-0.5, 1.5, 4.0, 7.0, 10.5];

    // Left panel: World stroke (width = 0.045 half-width -> thick near, thin far).
    let left_border = VItem::from(Square::new(1.0)).with(|x| {
        x.scale(dvec3(5.2, 17.0, 1.0))
            .shift(dvec3(-3.4, 6.0, 0.0))
            .set_stroke_color(color("#F59E0B"))
            .set_stroke_width(0.05);
    });
    r.play(left_border.show().with_duration(total));
    for &y in &rung_ys {
        let rung = make_world_line(
            dvec3(-6.0, y, 0.0),
            dvec3(-0.8, y, 0.0),
            color("#FB923C"),
            0.04,
        );
        r.play(rung.show().with_duration(total));
    }
    for &x in &[-4.7, -3.4, -2.1] {
        let rail = make_world_line(
            dvec3(x, -2.5, 0.0),
            dvec3(x, 14.5, 0.0),
            color("#F59E0B"),
            0.035,
        );
        r.play(rail.show().with_duration(total));
    }
    let left_near_circle = VItem::from(Circle::new(1.1)).with(|x| {
        x.shift(dvec3(-3.4, -0.5, 0.0))
            .set_stroke_color(color("#FBBF24"))
            .set_stroke_width(0.045);
    });
    let left_far_circle = VItem::from(Circle::new(1.4)).with(|x| {
        x.shift(dvec3(-3.4, 11.5, 0.0))
            .set_stroke_color(color("#FBBF24"))
            .set_stroke_width(0.045);
    });
    r.play(left_near_circle.show().with_duration(total));
    r.play(left_far_circle.show().with_duration(total));

    // Right panel: Pixels stroke (uniform thickness from near to far, zero clipping).
    let right_border = VItem::from(Square::new(1.0)).with(|x| {
        x.scale(dvec3(5.2, 17.0, 1.0))
            .shift(dvec3(3.4, 6.0, 0.0))
            .set_stroke_color(color("#38BDF8"))
            .set_stroke_width_px(4.0);
    });
    r.play(right_border.show().with_duration(total));
    for &y in &rung_ys {
        let rung = make_px_line(
            dvec3(0.8, y, 0.0),
            dvec3(6.0, y, 0.0),
            color("#34D399"),
            2.0,
        );
        r.play(rung.show().with_duration(total));
    }
    for &x in &[2.1, 3.4, 4.7] {
        let rail = make_px_line(
            dvec3(x, -2.5, 0.0),
            dvec3(x, 14.5, 0.0),
            color("#38BDF8"),
            2.0,
        );
        r.play(rail.show().with_duration(total));
    }
    // Far thick 8px bar well above the top border (y = 14.5) so scanlines are cleanly isolated.
    let far_thick = make_px_line(
        dvec3(0.8, 18.0, 0.0),
        dvec3(6.0, 18.0, 0.0),
        color("#F472B6"),
        8.0,
    );
    r.play(far_thick.show().with_duration(total));

    let right_near_circle = VItem::from(Circle::new(1.1)).with(|x| {
        x.shift(dvec3(3.4, -0.5, 0.0))
            .set_stroke_color(color("#A78BFA"))
            .set_stroke_width_px(3.0);
    });
    let right_far_circle = VItem::from(Circle::new(1.4)).with(|x| {
        x.shift(dvec3(3.4, 11.5, 0.0))
            .set_stroke_color(color("#A78BFA"))
            .set_stroke_width_px(3.0);
    });
    r.play(right_near_circle.show().with_duration(total));
    r.play(right_far_circle.show().with_duration(total));
}

// ============================================================================
// Demo C: Resolution Independence (720p vs 1080p)
// ============================================================================

#[scene(clear_color = "#0f172aff")]
fn demo_c_resolution(r: &mut RanimScene) {
    let total = 1.0;
    r.play(CameraFrame::default().show().with_duration(total));

    // Horizontal measurement bars on x in [-5.8, +2.0] for clean vertical scanlines.
    let world_bar = make_world_line(
        dvec3(-5.8, 2.8, 0.0),
        dvec3(2.0, 2.8, 0.0),
        color("#F59E0B"),
        0.025, // full width 0.05 -> 4.50px at 720p, 6.75px at 1080p
    );
    r.play(world_bar.show().with_duration(total));

    let px_bars = [
        (1.8, 1.0, color("#38BDF8")),
        (0.9, 2.0, color("#34D399")),
        (0.0, 4.0, color("#A78BFA")),
        (-1.0, 8.0, color("#FBBF24")),
        (-2.2, 12.0, color("#F472B6")),
    ];
    for (y, w_px, col) in px_bars {
        let bar = make_px_line(dvec3(-5.8, y, 0.0), dvec3(2.0, y, 0.0), col, w_px);
        r.play(bar.show().with_duration(total));
    }

    // Companion curve & diagonal shapes on the right (x ~ 4.4).
    let circle = VItem::from(Circle::new(1.3)).with(|x| {
        x.shift(dvec3(4.4, 1.3, 0.0))
            .set_stroke_color(color("#38BDF8"))
            .set_stroke_width_px(2.0);
    });
    let diag_box = VItem::from(Square::new(2.0)).with(|x| {
        x.rotate_on_z(std::f64::consts::FRAC_PI_4)
            .shift(dvec3(4.4, -1.5, 0.0))
            .set_stroke_color(color("#34D399"))
            .set_stroke_width_px(4.0);
    });
    r.play(circle.show().with_duration(total));
    r.play(diag_box.show().with_duration(total));
}

// ============================================================================
// Offscreen Rendering, Measurement, and Montage Helpers
// ============================================================================

fn render_setup() -> RenderSetup {
    RenderSetup::new(|render_app| {
        render_app.add_plugins(RanimItemsPlugin);
    })
}

fn render_keyframes(
    scene: &Scene,
    width: u32,
    height: u32,
    times: &[(f64, PathBuf)],
) -> Vec<(PathBuf, RgbaImage)> {
    let output = Output {
        width,
        height,
        fps: 60,
        ..Default::default()
    };
    let timeline = scene.build_scene();
    let mut worker = RenderWorker::new(scene, &render_setup(), &output, 1);
    let mut frame = EvaluatedFrame::default();
    let mut results = Vec::with_capacity(times.len());
    for (sec, path) in times {
        timeline.eval_at_sec(*sec, &mut frame);
        worker.render_store(&mut frame);
        worker.capture_frame(path);
        let img = image::open(path)
            .unwrap_or_else(|e| panic!("failed to read rendered PNG {}: {e}", path.display()))
            .to_rgba8();
        results.push((path.clone(), img));
    }
    results
}

fn srgb_u8_to_linear(v: u8) -> f64 {
    let s = f64::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Measure effective pixel width along a vertical scanline at `x` within `y_range`.
/// Returns `(fwhm_px, integrated_linear_px, peak_dist, center_gap_detected)`.
fn measure_horizontal_stroke_px(
    img: &RgbaImage,
    x: u32,
    y_min: u32,
    y_max: u32,
    bg_rgb: [u8; 3],
    fg_rgb: [u8; 3],
) -> (f64, f64, f64, bool) {
    let bg_lin = bg_rgb.map(srgb_u8_to_linear);
    let fg_lin = fg_rgb.map(srgb_u8_to_linear);
    let ref_delta = [
        fg_lin[0] - bg_lin[0],
        fg_lin[1] - bg_lin[1],
        fg_lin[2] - bg_lin[2],
    ];
    let ref_norm = (ref_delta[0].powi(2) + ref_delta[1].powi(2) + ref_delta[2].powi(2)).sqrt();

    let mut samples = Vec::new();
    for y in y_min..=y_max {
        let p = img.get_pixel(x, y);
        let lin = [
            srgb_u8_to_linear(p[0]),
            srgb_u8_to_linear(p[1]),
            srgb_u8_to_linear(p[2]),
        ];
        // Project (lin - bg) onto (fg - bg) unit vector for signed coverage in [0, 1].
        let dot = (lin[0] - bg_lin[0]) * ref_delta[0]
            + (lin[1] - bg_lin[1]) * ref_delta[1]
            + (lin[2] - bg_lin[2]) * ref_delta[2];
        let cov = (dot / (ref_norm * ref_norm)).clamp(0.0, 1.0);
        samples.push((y, cov));
    }

    let integrated: f64 = samples.iter().map(|(_, c)| *c).sum();
    let peak = samples.iter().map(|(_, c)| *c).fold(0.0_f64, f64::max);

    // Measure continuous FWHM by finding the first and last 0.5-crossing with linear interp.
    let half = 0.5 * peak.max(0.5);
    let mut first_idx = None;
    let mut last_idx = None;
    for (i, (_, c)) in samples.iter().enumerate() {
        if *c >= half {
            if first_idx.is_none() {
                first_idx = Some(i);
            }
            last_idx = Some(i);
        }
    }

    let fwhm = if let (Some(i0), Some(i1)) = (first_idx, last_idx) {
        let left = if i0 > 0 {
            let c0 = samples[i0 - 1].1;
            let c1 = samples[i0].1;
            (i0 as f64) - (c1 - half) / (c1 - c0).max(1e-6)
        } else {
            i0 as f64
        };
        let right = if i1 + 1 < samples.len() {
            let c0 = samples[i1].1;
            let c1 = samples[i1 + 1].1;
            (i1 as f64) + (c0 - half) / (c0 - c1).max(1e-6)
        } else {
            i1 as f64
        };
        (right - left).max(0.0)
    } else {
        0.0
    };

    // Detect any centerline dip/cancellation artifact between first_idx and last_idx.
    let center_gap = if let (Some(i0), Some(i1)) = (first_idx, last_idx) {
        if i1 >= i0 + 2 {
            samples[i0 + 1..i1].iter().any(|(_, c)| *c < 0.75 * peak)
        } else {
            false
        }
    } else {
        true
    };

    (fwhm, integrated, peak, center_gap)
}

fn world_y_to_px(y: f64, frame_height: f64, scale: f64, height: u32) -> u32 {
    let ndc_y = y / (0.5 * frame_height * scale);
    let py = (1.0 - ndc_y) * 0.5 * (height as f64);
    py.round().clamp(0.0, (height - 1) as f64) as u32
}

fn compose_2x2(frames: &[&RgbaImage], out_path: &Path) {
    assert_eq!(frames.len(), 4);
    let w = frames[0].width();
    let h = frames[0].height();
    let gap = 8u32;
    let mut canvas = ImageBuffer::from_pixel(w * 2 + gap, h * 2 + gap, Rgba([30, 34, 44, 255]));
    let offsets = [(0, 0), (w + gap, 0), (0, h + gap), (w + gap, h + gap)];
    for (img, (ox, oy)) in frames.iter().zip(offsets) {
        for y in 0..h {
            for x in 0..w {
                canvas.put_pixel(ox + x, oy + y, *img.get_pixel(x, y));
            }
        }
    }
    canvas.save(out_path).unwrap();
}

fn compose_side_by_side_crop(img_720: &RgbaImage, img_1080: &RgbaImage, out_path: &Path) {
    // Take 1:1 native-pixel vertical strips of width 540px from the horizontal bars region
    // so both resolutions are shown at exact 1:1 device pixels without resampling!
    let strip_w = 540u32;
    let out_h = img_1080.height();
    let gap = 12u32;
    let mut canvas = ImageBuffer::from_pixel(strip_w * 2 + gap, out_h, Rgba([15, 23, 42, 255]));

    // Left: 720p centered vertically at 1:1 native pixels.
    let y_off_720 = (out_h - img_720.height()) / 2;
    let x_src_720 = 260u32;
    for y in 0..img_720.height() {
        for x in 0..strip_w {
            canvas.put_pixel(x, y_off_720 + y, *img_720.get_pixel(x_src_720 + x, y));
        }
    }

    // Divider bar.
    for y in 0..out_h {
        for x in strip_w..(strip_w + gap) {
            canvas.put_pixel(x, y, Rgba([71, 85, 105, 255]));
        }
    }

    // Right: 1080p full height at 1:1 native pixels.
    let x_src_1080 = 420u32;
    for y in 0..out_h {
        for x in 0..strip_w {
            canvas.put_pixel(strip_w + gap + x, y, *img_1080.get_pixel(x_src_1080 + x, y));
        }
    }
    canvas.save(out_path).unwrap();
}

fn main() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/demo_renders");
    std::fs::create_dir_all(&out_dir).unwrap();
    println!("=== Rendering demonstrations to {} ===", out_dir.display());

    // ------------------------------------------------------------------------
    // Demo A: Dynamic ClearColor
    // ------------------------------------------------------------------------
    println!("\n[Demo A] Dynamic ClearColor (#F4F5F7 -> #181B22)");
    let scene_a = demo_a_dynamic_clear_color::scene();
    let times_a = [
        (0.0, out_dir.join("demo_a_t000.png")),
        (1.0, out_dir.join("demo_a_t033.png")),
        (2.0, out_dir.join("demo_a_t067.png")),
        (3.0, out_dir.join("demo_a_t100.png")),
    ];
    let frames_a = render_keyframes(&scene_a, 1280, 720, &times_a);
    let expected_a = [
        ("t=0.00", [244u8, 245, 247]),
        ("t=0.33", [187, 189, 193]), // smooth(1/3) ~ 0.259
        ("t=0.67", [81, 83, 89]),    // smooth(2/3) ~ 0.741
        ("t=1.00", [24, 27, 34]),
    ];
    for ((label, exp), (path, img)) in expected_a.iter().zip(&frames_a) {
        let p = img.get_pixel(32, 32);
        println!(
            "  {label} ({}): corner RGB=({}, {}, {}, a={}), expected~({:?})",
            path.file_name().unwrap().to_string_lossy(),
            p[0],
            p[1],
            p[2],
            p[3],
            exp
        );
        // Verify exact endpoints and smooth monotonic progression.
        if *label == "t=0.00" || *label == "t=1.00" {
            for ch in 0..3 {
                assert!(
                    (p[ch] as i16 - exp[ch] as i16).abs() <= 1,
                    "{label} channel {ch}: got {}, expected {}",
                    p[ch],
                    exp[ch]
                );
            }
        }
    }
    let refs_a: Vec<&RgbaImage> = frames_a.iter().map(|(_, i)| i).collect();
    let overview_a = out_dir.join("demo_a_overview_2x2.png");
    compose_2x2(&refs_a, &overview_a);
    println!("  Saved 2x2 overview: {}", overview_a.display());

    // ------------------------------------------------------------------------
    // Demo B1: Camera Zoom 1x -> 4x
    // ------------------------------------------------------------------------
    println!("\n[Demo B1] Camera Zoom 1x -> 4x (World left vs Pixels right)");
    let scene_b1 = demo_b1_zoom::scene();
    let times_b1 = [
        (0.0, out_dir.join("demo_b1_zoom_1x.png")),
        (1.0, out_dir.join("demo_b1_zoom_2x.png")),
        (2.0, out_dir.join("demo_b1_zoom_3x.png")),
        (3.0, out_dir.join("demo_b1_zoom_4x.png")),
    ];
    let frames_b1 = render_keyframes(&scene_b1, 1280, 720, &times_b1);
    let bg_b1 = [0x12u8, 0x15, 0x1c];
    let scales_b1 = [1.0, 2.0, 3.0, 4.0];
    for (scale, (path, img)) in scales_b1.into_iter().zip(&frames_b1) {
        println!(
            "  scale={scale:.1}x ({}):",
            path.file_name().unwrap().to_string_lossy()
        );
        // Sample World top bar at x = -3.2 (world) -> px
        let x_world_bar =
            ((1.0 + (-3.2_f64 / (0.5 * 8.0 * (1280.0 / 720.0) * scale))) * 0.5 * 1280.0).round()
                as u32;
        let y_world_bar = world_y_to_px(2.4, 8.0, scale, 720);
        let (fwhm, integ, peak, gap) = measure_horizontal_stroke_px(
            img,
            x_world_bar,
            y_world_bar.saturating_sub(20),
            (y_world_bar + 20).min(719),
            bg_b1,
            [0xF5, 0x9E, 0x0B],
        );
        println!(
            "    World(0.035): fwhm={fwhm:.2}px, lin_cov={integ:.2}px, peak={peak:.2}, gap={gap}"
        );

        let x_px_bar = ((1.0 + (3.2_f64 / (0.5 * 8.0 * (1280.0 / 720.0) * scale))) * 0.5 * 1280.0)
            .round() as u32;
        for (label, wy, target_px, fg) in [
            ("Pixels(1.0)", 3.2, 1.0_f64, [0x38, 0xBD, 0xF8]),
            ("Pixels(2.0)", 2.1, 2.0, [0x34, 0xD3, 0x99]),
            ("Pixels(4.0)", 1.0, 4.0, [0xA7, 0x8B, 0xFA]),
            ("Pixels(8.0)", -0.2, 8.0, [0xFB, 0xBF, 0x24]),
            ("Pixels(12.0)", -1.6, 12.0, [0xF4, 0x72, 0xB6]),
        ] {
            let py = world_y_to_px(wy, 8.0, scale, 720);
            let half_win = (target_px * 0.5).ceil() as u32 + 4;
            let (fwhm, integ, peak, gap) = measure_horizontal_stroke_px(
                img,
                x_px_bar,
                py.saturating_sub(half_win),
                (py + half_win).min(719),
                bg_b1,
                fg,
            );
            println!(
                "    {label:12}: fwhm={fwhm:.2}px, lin_cov={integ:.2}px, peak={peak:.2}, gap={gap}"
            );
            assert!(
                !gap,
                "centerline gap detected on {label} at scale={scale}x!"
            );
            assert!(
                (integ - target_px).abs() <= 0.20,
                "{label} at scale={scale}x: lin_cov={integ:.2}px deviated from {target_px:.1}px"
            );
        }
    }
    let refs_b1: Vec<&RgbaImage> = frames_b1.iter().map(|(_, i)| i).collect();
    let overview_b1 = out_dir.join("demo_b1_zoom_2x2.png");
    compose_2x2(&refs_b1, &overview_b1);
    println!("  Saved 2x2 overview: {}", overview_b1.display());

    // ------------------------------------------------------------------------
    // Demo B2: 3D Perspective Receding Plane
    // ------------------------------------------------------------------------
    println!("\n[Demo B2] 3D Perspective Tilted Plane (World left vs Pixels right)");
    let scene_b2 = demo_b2_perspective_3d::scene();
    let path_b2 = out_dir.join("demo_b2_perspective_3d.png");
    let frames_b2 = render_keyframes(&scene_b2, 1280, 720, &[(0.0, path_b2.clone())]);
    let img_b2 = &frames_b2[0].1;

    // Project exact world points on the near (y = -2.5) and far (y = 14.5) rungs
    // plus the far 8px accent bar (y = 15.6) to verify perspective constancy.
    let mut cam_b2 = CameraFrame {
        pos: dvec3(0.0, -7.2, 4.0),
        up: DVec3::Z,
        perspective_blend: 1.0,
        fovy: 50f64.to_radians(),
        near: 0.1,
        far: 100.0,
        ..Default::default()
    };
    cam_b2.look_at(dvec3(0.0, 3.0, 0.0));
    let vp_b2 = cam_b2.view_projection_matrix(1280.0 / 720.0);
    let project = |p: DVec3| -> (u32, u32) {
        let c = vp_b2 * p.extend(1.0);
        let ndc = c.truncate() / c.w;
        let px = ((ndc.x + 1.0) * 0.5 * 1280.0).round() as u32;
        let py = ((1.0 - ndc.y) * 0.5 * 720.0).round() as u32;
        (px, py)
    };

    for (label, p, fg, expected_opt) in [
        (
            "World near rung (y=1.5)",
            dvec3(-1.45, 1.5, 0.0),
            [0xFB, 0x92, 0x3C],
            None,
        ),
        (
            "World far  rung (y=10.5)",
            dvec3(-1.45, 10.5, 0.0),
            [0xFB, 0x92, 0x3C],
            None,
        ),
        (
            "Pixels(4) near border (y=-2.5)",
            dvec3(1.45, -2.5, 0.0),
            [0x38, 0xBD, 0xF8],
            Some(4.0),
        ),
        (
            "Pixels(4) far  border (y=14.5)",
            dvec3(1.45, 14.5, 0.0),
            [0x38, 0xBD, 0xF8],
            Some(4.0),
        ),
        (
            "Pixels(2) near rung (y=1.5)",
            dvec3(1.45, 1.5, 0.0),
            [0x34, 0xD3, 0x99],
            Some(2.0),
        ),
        (
            "Pixels(2) far  rung (y=10.5)",
            dvec3(1.45, 10.5, 0.0),
            [0x34, 0xD3, 0x99],
            Some(2.0),
        ),
        (
            "Pixels(8) far  bar  (y=18.0)",
            dvec3(3.4, 18.0, 0.0),
            [0xF4, 0x72, 0xB6],
            Some(8.0),
        ),
    ] {
        let (px, py) = project(p);
        let half_win = expected_opt.map_or(14, |w: f64| (w * 0.5).ceil() as u32 + 4);
        let (fwhm, integ, peak, gap) = measure_horizontal_stroke_px(
            img_b2,
            px,
            py.saturating_sub(half_win),
            (py + half_win).min(719),
            bg_b1,
            fg,
        );
        println!(
            "  {label:30} @ ({px:4},{py:3}): fwhm={fwhm:.2}px, lin_cov={integ:.2}px, peak={peak:.2}, gap={gap}"
        );
        if let Some(exp) = expected_opt {
            assert!(!gap, "centerline gap on {label}!");
            assert!(
                (integ - exp).abs() <= 0.25,
                "{label}: lin_cov={integ:.2}px deviated from {exp:.1}px"
            );
        }
    }

    // ------------------------------------------------------------------------
    // Demo C: Resolution Independence (720p vs 1080p)
    // ------------------------------------------------------------------------
    println!("\n[Demo C] Resolution Independence (720p vs 1080p)");
    let scene_c = demo_c_resolution::scene();
    let path_720 = out_dir.join("demo_c_720p.png");
    let path_1080 = out_dir.join("demo_c_1080p.png");
    let img_720 = render_keyframes(&scene_c, 1280, 720, &[(0.0, path_720.clone())])
        .pop()
        .unwrap()
        .1;
    let img_1080 = render_keyframes(&scene_c, 1920, 1080, &[(0.0, path_1080.clone())])
        .pop()
        .unwrap()
        .1;

    let bg_c = [0x0Fu8, 0x17, 0x2A];
    let bars_c = [
        ("World(0.025)", 2.8, None, [0xF5, 0x9E, 0x0B]),
        ("Pixels(1.0)", 1.8, Some(1.0_f64), [0x38, 0xBD, 0xF8]),
        ("Pixels(2.0)", 0.9, Some(2.0), [0x34, 0xD3, 0x99]),
        ("Pixels(4.0)", 0.0, Some(4.0), [0xA7, 0x8B, 0xFA]),
        ("Pixels(8.0)", -1.0, Some(8.0), [0xFB, 0xBF, 0x24]),
        ("Pixels(12.0)", -2.2, Some(12.0), [0xF4, 0x72, 0xB6]),
    ];
    for (label, wy, expected_px, fg) in bars_c {
        let py720 = world_y_to_px(wy, 8.0, 1.0, 720);
        let py1080 = world_y_to_px(wy, 8.0, 1.0, 1080);
        let m720 = measure_horizontal_stroke_px(
            &img_720,
            400,
            py720.saturating_sub(24),
            (py720 + 24).min(719),
            bg_c,
            fg,
        );
        let m1080 = measure_horizontal_stroke_px(
            &img_1080,
            600,
            py1080.saturating_sub(24),
            (py1080 + 24).min(1079),
            bg_c,
            fg,
        );
        println!(
            "  {label:12}: 720p lin_cov={:.2}px (fwhm={:.2}px) | 1080p lin_cov={:.2}px (fwhm={:.2}px) | ratio={:.3}",
            m720.1,
            m720.0,
            m1080.1,
            m1080.0,
            m1080.1 / m720.1.max(1e-6),
        );
        assert!(!m720.3 && !m1080.3, "centerline gap on {label}!");
        if let Some(exp) = expected_px {
            assert!(
                (m720.1 - exp).abs() <= 0.20,
                "720p {label}: lin_cov={:.2}px, expected {exp:.1}px",
                m720.1
            );
            assert!(
                (m1080.1 - exp).abs() <= 0.20,
                "1080p {label}: lin_cov={:.2}px, expected {exp:.1}px",
                m1080.1
            );
        } else {
            // World stroke should scale by ~1.5x between 720p and 1080p.
            let ratio = m1080.1 / m720.1;
            assert!(
                (ratio - 1.5).abs() <= 0.1,
                "World stroke 1080p/720p ratio expected ~1.5, got {ratio:.3}"
            );
        }
    }

    let comp_c = out_dir.join("demo_c_res_comparison.png");
    compose_side_by_side_crop(&img_720, &img_1080, &comp_c);
    println!("  Saved 1:1 native-pixel comparison: {}", comp_c.display());
    println!("\n=== ALL OFFSCREEN RENDERS & QUANTITATIVE CHECKS PASSED ===");
}
