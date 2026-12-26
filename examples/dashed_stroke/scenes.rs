use ranim::{
    anims::{creation::Create, morph::Morph},
    color::{AlphaColor, Srgb},
    core::utils::bezier::PathBuilder,
    glam::{DVec3, dvec3},
    items::vitem::{
        FillRule, VItem,
        geometry::{Circle, Line, Polygon, RegularPolygon, Square},
    },
    prelude::*,
    utils::rate_functions::{linear, smooth},
};

fn build_chevron(origin: DVec3, width: f64, peak: f64) -> VItem {
    let mut pb = PathBuilder::new();
    pb.move_to(origin)
        .line_to(origin + dvec3(width * 0.5, peak, 0.0))
        .line_to(origin + dvec3(width, 0.0, 0.0));
    VItem::from_vpoints(pb.vpoints().to_vec())
}

fn build_star(center: DVec3, outer_r: f64, inner_r: f64, points: usize) -> VItem {
    let mut verts = Vec::with_capacity(points * 2);
    for i in 0..(points * 2) {
        let angle = std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / points as f64;
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        verts.push(center + dvec3(r * angle.cos(), r * angle.sin(), 0.0));
    }
    VItem::from(Polygon::new(verts))
}

fn build_high_curvature_wave(origin: DVec3) -> VItem {
    let mut pb = PathBuilder::new();
    pb.move_to(origin + dvec3(-1.55, -0.35, 0.0))
        .quad_to(
            origin + dvec3(-0.9, 1.55, 0.0),
            origin + dvec3(-0.25, -0.25, 0.0),
        )
        .quad_to(
            origin + dvec3(0.35, -1.65, 0.0),
            origin + dvec3(0.95, 0.25, 0.0),
        )
        .quad_to(
            origin + dvec3(1.3, 1.35, 0.0),
            origin + dvec3(1.55, -0.35, 0.0),
        );
    VItem::from_vpoints(pb.vpoints().to_vec())
}

/// Multi-subpath shape: outer square + inner diamond hole (EvenOdd fill).
fn build_hollow_frame(center: DVec3, outer: f64, inner: f64) -> VItem {
    let mut pb = PathBuilder::new();
    let h = outer * 0.5;
    pb.move_to(center + dvec3(-h, -h, 0.0))
        .line_to(center + dvec3(h, -h, 0.0))
        .line_to(center + dvec3(h, h, 0.0))
        .line_to(center + dvec3(-h, h, 0.0))
        .close_path();
    // Second subpath (hole): resets dash arc length independently.
    pb.move_to(center + dvec3(0.0, inner, 0.0))
        .line_to(center + dvec3(inner, 0.0, 0.0))
        .line_to(center + dvec3(0.0, -inner, 0.0))
        .line_to(center + dvec3(-inner, 0.0, 0.0))
        .close_path();
    VItem::from_vpoints(pb.vpoints().to_vec()).with_fill_rule(FillRule::EvenOdd)
}

fn make_line(start: DVec3, end: DVec3, stroke: AlphaColor<Srgb>) -> VItem {
    VItem::from(Line::new(start, end)).with_stroke_color(stroke)
}

// ============================================================================
// Scene 1: Caps, Geometry, Multi-Subpath, Marching Ants, Create & Morph
// ============================================================================

#[scene(clear_color = "#111827ff")]
#[wasm_demo_doc]
#[output(dir = "./output/dashed_stroke")]
pub fn dashed_stroke(r: &mut RanimScene) {
    let total = 4.0;
    r.play(CameraFrame::default().show().with_duration(total));

    // --- Left column: Solid vs Butt / Round / Square / Dotted ---
    // Each row pairs a horizontal line and a sharp 90-degree chevron with thick stroke
    // so cap geometry and corner continuity are easy to inspect.
    let cap_rows: [(f64, AlphaColor<Srgb>, Option<StrokeDash>); 5] = [
        (2.8, color("#E2E8F0"), None),
        (1.4, color("#38BDF8"), Some(StrokeDash::new(0.45, 0.30))),
        (
            0.0,
            color("#34D399"),
            Some(StrokeDash::new(0.45, 0.30).with_cap(DashCap::Round)),
        ),
        (
            -1.4,
            color("#FBBF24"),
            Some(StrokeDash::new(0.45, 0.30).with_cap(DashCap::Square)),
        ),
        (-2.8, color("#F472B6"), Some(StrokeDash::dotted(0.30))),
    ];
    for (y, col, dash) in cap_rows {
        let line = make_line(dvec3(-6.2, y, 0.0), dvec3(-3.3, y, 0.0), col)
            .with_stroke_width(0.09)
            .with_stroke_dash(dash);
        let chevron = build_chevron(dvec3(-3.0, y - 0.38, 0.0), 1.35, 0.76)
            .with_stroke_color(col)
            .with_stroke_width(0.09)
            .with_stroke_dash(dash);
        r.play(line.show().with_duration(total));
        r.play(chevron.show().with_duration(total));
    }

    // --- Center column: Star + High-Curvature Bezier + Multi-Subpath Hole ---
    let star_start = build_star(dvec3(0.4, 2.3, 0.0), 1.15, 0.52, 6)
        .with_stroke_color(color("#34D399"))
        .with_stroke_width(0.05)
        .with_fill_color(rgba8(16, 185, 129, 64))
        .with_stroke_dash(StrokeDash::new(0.24, 0.18).with_cap(DashCap::Round));
    let star_end = star_start.clone().with_stroke_dash_offset(-1.68);
    r.play(
        star_start
            .anim(Morph::to(star_end))
            .with_duration(total)
            .with_rate_func(linear),
    );

    let wave_start = build_high_curvature_wave(dvec3(0.4, 0.05, 0.0))
        .with_stroke_color(color("#38BDF8"))
        .with_stroke_width(0.055)
        .with_stroke_dash(StrokeDash::new(0.26, 0.16).with_cap(DashCap::Butt));
    let wave_end = wave_start.clone().with_stroke_dash_offset(1.68);
    r.play(
        wave_start
            .anim(Morph::to(wave_end))
            .with_duration(total)
            .with_rate_func(linear),
    );

    let hollow_start = build_hollow_frame(dvec3(0.4, -2.35, 0.0), 1.9, 0.58)
        .with_stroke_color(color("#FBBF24"))
        .with_stroke_width(0.045)
        .with_fill_color(rgba8(56, 189, 248, 72))
        .with_stroke_dash(StrokeDash::new(0.22, 0.18).with_cap(DashCap::Square));
    let hollow_end = hollow_start.clone().with_stroke_dash_offset(-1.6);
    r.play(
        hollow_start
            .anim(Morph::to(hollow_end))
            .with_duration(total)
            .with_rate_func(linear),
    );

    // --- Right column: Closed Seam Circle + Create (Partial) + Morph (Solid <-> Dashed) ---
    // Circle radius 0.95 -> circumference ~5.969 (intentionally non-multiple of period 0.50).
    let mut circle_start = VItem::from(Circle::new(0.95))
        .with_stroke_color(color("#A78BFA"))
        .with_stroke_width(0.055)
        .with_fill_color(rgba8(167, 139, 250, 56))
        .with_stroke_dash(StrokeDash::new(0.30, 0.20).with_cap(DashCap::Butt));
    circle_start.shift(dvec3(4.5, 2.35, 0.0));
    let circle_end = circle_start.clone().with_stroke_dash_offset(-2.0);
    r.play(
        circle_start
            .anim(Morph::to(circle_end))
            .with_duration(total)
            .with_rate_func(linear),
    );

    // Partial / Create animation on a dashed pentagon.
    let mut pentagon = VItem::from(Polygon::from(RegularPolygon::new(5, 0.95)))
        .with_stroke_color(color("#FB7185"))
        .with_stroke_width(0.055)
        .with_fill_color(rgba8(251, 113, 133, 48))
        .with_stroke_dash(StrokeDash::new(0.22, 0.16).with_cap(DashCap::Round));
    pentagon.shift(dvec3(4.5, 0.0, 0.0));
    r.play(
        pentagon
            .anim(Create)
            .with_duration(total)
            .with_rate_func(smooth),
    );

    // Morph: solid Square -> dashed Circle (tests solid <-> dashed interpolation + geometry morph).
    let mut morph_from = VItem::from(Square::new(1.5))
        .with_stroke_color(color("#38BDF8"))
        .with_stroke_width(0.055)
        .with_fill_color(rgba8(56, 189, 248, 56));
    morph_from.shift(dvec3(4.1, -2.35, 0.0));
    let mut morph_to = VItem::from(Circle::new(0.85))
        .with_stroke_color(color("#F472B6"))
        .with_stroke_width(0.055)
        .with_fill_color(rgba8(244, 114, 182, 56))
        .with_stroke_dash(StrokeDash::new(0.20, 0.16).with_cap(DashCap::Round));
    morph_to.shift(dvec3(4.1, -2.35, 0.0));
    r.play(
        morph_from
            .anim(Morph::to(morph_to))
            .with_duration(total)
            .with_rate_func(smooth),
    );

    // Zero-length Butt edge case badge: dash = 0.0 + Butt should render fill cleanly with no stroke/NaN.
    let mut zero_butt = VItem::from(Circle::new(0.45))
        .with_stroke_color(color("#FFFFFF"))
        .with_stroke_width(0.06)
        .with_fill_color(rgba8(251, 191, 36, 190))
        .with_stroke_dash(StrokeDash::new(0.0, 0.25).with_cap(DashCap::Butt));
    zero_butt.shift(dvec3(5.8, -2.35, 0.0));
    r.play(zero_butt.show().with_duration(total));

    r.insert_time_mark(total * 0.5, TimeMark::Capture("preview.png".to_string()));
}

// ============================================================================
// Scene 2: StrokeWidthUnit::World vs Pixels under 1x -> 4x Camera Zoom
// ============================================================================

#[scene(clear_color = "#0f172aff")]
pub fn dashed_world_vs_pixels(r: &mut RanimScene) {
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

    // Subtle 1px center divider.
    let divider = make_line(
        dvec3(0.0, -3.6, 0.0),
        dvec3(0.0, 3.6, 0.0),
        rgba8(148, 163, 184, 128),
    )
    .with_stroke_width_px(1.5)
    .with_stroke_dash(StrokeDash::new(8.0, 6.0));
    r.play(divider.show().with_duration(total));

    // Left column: World units (shrinks 4x as camera zooms out).
    let world_rows = [
        (2.6, color("#F59E0B"), StrokeDash::new(0.35, 0.25)),
        (
            1.6,
            color("#FB923C"),
            StrokeDash::new(0.35, 0.25).with_cap(DashCap::Round),
        ),
        (
            0.6,
            color("#FB7185"),
            StrokeDash::new(0.35, 0.25).with_cap(DashCap::Square),
        ),
        (-0.4, color("#F472B6"), StrokeDash::dotted(0.28)),
    ];
    for (y, col, dash) in world_rows {
        let line = make_line(dvec3(-5.8, y, 0.0), dvec3(-0.8, y, 0.0), col)
            .with_stroke_width(0.04)
            .with_stroke_dash(dash);
        r.play(line.show().with_duration(total));
    }
    let mut world_circle = VItem::from(Circle::new(1.05))
        .with_stroke_color(color("#F59E0B"))
        .with_stroke_width(0.04)
        .with_stroke_dash(StrokeDash::new(0.28, 0.20).with_cap(DashCap::Round));
    world_circle.shift(dvec3(-4.4, -2.2, 0.0));
    let mut world_square = VItem::from(Square::new(1.9))
        .with_stroke_color(color("#FB7185"))
        .with_stroke_width(0.04)
        .with_stroke_dash(StrokeDash::new(0.30, 0.20));
    world_square.shift(dvec3(-1.9, -2.2, 0.0));
    r.play(world_circle.show().with_duration(total));
    r.play(world_square.show().with_duration(total));

    // Right column: Pixels units (constant crisp screen-pixel dashes at every zoom!).
    let pixel_rows = [
        (2.6, 4.0, color("#38BDF8"), StrokeDash::new(18.0, 12.0)),
        (
            1.6,
            5.0,
            color("#34D399"),
            StrokeDash::new(18.0, 12.0).with_cap(DashCap::Round),
        ),
        (
            0.6,
            5.0,
            color("#A78BFA"),
            StrokeDash::new(18.0, 12.0).with_cap(DashCap::Square),
        ),
        (-0.4, 6.0, color("#FBBF24"), StrokeDash::dotted(16.0)),
    ];
    for (y, w_px, col, dash) in pixel_rows {
        let line = make_line(dvec3(0.8, y, 0.0), dvec3(5.8, y, 0.0), col)
            .with_stroke_width_px(w_px)
            .with_stroke_dash(dash);
        r.play(line.show().with_duration(total));
    }
    let mut px_circle = VItem::from(Circle::new(1.05))
        .with_stroke_color(color("#38BDF8"))
        .with_stroke_width_px(4.0)
        .with_stroke_dash(StrokeDash::new(16.0, 10.0).with_cap(DashCap::Round));
    px_circle.shift(dvec3(1.9, -2.2, 0.0));
    let mut px_square = VItem::from(Square::new(1.9))
        .with_stroke_color(color("#34D399"))
        .with_stroke_width_px(4.0)
        .with_stroke_dash(StrokeDash::new(16.0, 10.0));
    px_square.shift(dvec3(4.4, -2.2, 0.0));
    r.play(px_circle.show().with_duration(total));
    r.play(px_square.show().with_duration(total));
}

// ============================================================================
// Scene 3: 3D Perspective Receding Plane (World left vs Pixels right)
// ============================================================================

#[scene(clear_color = "#12151cff")]
pub fn dashed_perspective_3d(r: &mut RanimScene) {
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

    let rung_ys = [-0.5, 2.0, 5.0, 8.5, 12.0];

    // Left panel: World dashes (foreshortens naturally in 3D perspective).
    for &x in &[-5.2, -3.4, -1.6] {
        let rail = make_line(dvec3(x, -2.5, 0.0), dvec3(x, 14.5, 0.0), color("#F59E0B"))
            .with_stroke_width(0.045)
            .with_stroke_dash(StrokeDash::new(0.45, 0.30).with_cap(DashCap::Round));
        r.play(rail.show().with_duration(total));
    }
    for &y in &rung_ys {
        let rung = make_line(dvec3(-5.8, y, 0.0), dvec3(-1.0, y, 0.0), color("#FB923C"))
            .with_stroke_width(0.04)
            .with_stroke_dash(StrokeDash::new(0.40, 0.25));
        r.play(rung.show().with_duration(total));
    }
    let mut left_near = VItem::from(Circle::new(1.1))
        .with_stroke_color(color("#FBBF24"))
        .with_stroke_width(0.045)
        .with_stroke_dash(StrokeDash::new(0.32, 0.22).with_cap(DashCap::Round));
    left_near.shift(dvec3(-3.4, 0.0, 0.0));
    let mut left_far = VItem::from(Circle::new(1.5))
        .with_stroke_color(color("#FBBF24"))
        .with_stroke_width(0.045)
        .with_stroke_dash(StrokeDash::new(0.32, 0.22).with_cap(DashCap::Round));
    left_far.shift(dvec3(-3.4, 10.5, 0.0));
    r.play(left_near.show().with_duration(total));
    r.play(left_far.show().with_duration(total));

    // Right panel: Pixels dashes (constant pixel dash length and stroke width near to far).
    for &x in &[1.6, 3.4, 5.2] {
        let rail = make_line(dvec3(x, -2.5, 0.0), dvec3(x, 14.5, 0.0), color("#38BDF8"))
            .with_stroke_width_px(3.5)
            .with_stroke_dash(StrokeDash::new(16.0, 10.0).with_cap(DashCap::Round));
        r.play(rail.show().with_duration(total));
    }
    for &y in &rung_ys {
        let rung = make_line(dvec3(1.0, y, 0.0), dvec3(5.8, y, 0.0), color("#34D399"))
            .with_stroke_width_px(3.0)
            .with_stroke_dash(StrokeDash::new(14.0, 9.0));
        r.play(rung.show().with_duration(total));
    }
    let mut right_near = VItem::from(Circle::new(1.1))
        .with_stroke_color(color("#A78BFA"))
        .with_stroke_width_px(3.5)
        .with_stroke_dash(StrokeDash::new(14.0, 10.0).with_cap(DashCap::Round));
    right_near.shift(dvec3(3.4, 0.0, 0.0));
    let mut right_far = VItem::from(Circle::new(1.5))
        .with_stroke_color(color("#F472B6"))
        .with_stroke_width_px(3.5)
        .with_stroke_dash(StrokeDash::dotted(12.0));
    right_far.shift(dvec3(3.4, 10.5, 0.0));
    r.play(right_near.show().with_duration(total));
    r.play(right_far.show().with_duration(total));
}

/// Register the scenes provided by this example.
pub struct ScenesPlugin;

impl ranim::Plugin for ScenesPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_scenes([
            dashed_stroke::scene(),
            dashed_world_vs_pixels::scene(),
            dashed_perspective_3d::scene(),
        ]);
    }
}
