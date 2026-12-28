use std::{collections::HashSet, ops::Range};

use egui::{
    Align2, Color32, CornerRadius, FontId, PointerButton, Rect, Rgba, ScrollArea, Sense, Stroke,
    TextStyle, Ui, pos2, vec2,
};

use crate::core::{animation::def_node::AnimDefNode, color::palettes::manim};

const HEADER_HEIGHT: f32 = 26.0;
const TRACK_HEIGHT: f32 = 28.0;
const TRACK_GAP: f32 = 2.0;
const INDENT_WIDTH: f32 = 16.0;
const MIN_VISIBLE_SECS: f64 = 0.1;
const MIN_TREE_WIDTH: f32 = 136.0;
const MAX_TREE_WIDTH: f32 = 420.0;
const MIN_INTERACTIVE_CLIP_WIDTH: f32 = 3.0;
const VIEWPORT_SCROLLBAR_HEIGHT: f32 = 14.0;
const VIEWPORT_SCROLLBAR_GAP: f32 = 3.0;
const MIN_VIEWPORT_THUMB_WIDTH: f32 = 28.0;

type AnimationPath = Vec<usize>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoldSide {
    Before,
    After,
}

#[derive(Clone)]
struct VisibleClip {
    path: AnimationPath,
    /// Global range of the animation body (`play_start..play_end`).
    body_range: Range<f64>,
    /// Leading hold range (`active_start..play_start`), if non-empty.
    hold_before_range: Option<Range<f64>>,
    /// Trailing hold range (`play_end..active_end`), if non-empty.
    hold_after_range: Option<Range<f64>>,
    /// Total active range (`active_start..active_end`).
    global_range: Range<f64>,
    serial_depth: usize,
}

impl VisibleClip {
    fn from_ranges(
        path: AnimationPath,
        body_range: Range<f64>,
        active_range: Range<f64>,
        serial_depth: usize,
    ) -> Self {
        let hold_before_range = (body_range.start - active_range.start > 1e-9)
            .then_some(active_range.start..body_range.start);
        let hold_after_range =
            (active_range.end - body_range.end > 1e-9).then_some(body_range.end..active_range.end);
        Self {
            path,
            body_range,
            hold_before_range,
            hold_after_range,
            global_range: active_range,
            serial_depth,
        }
    }

    fn has_holds(&self) -> bool {
        self.hold_before_range.is_some() || self.hold_after_range.is_some()
    }
}

#[derive(Clone)]
struct SerialBand {
    path: AnimationPath,
    global_range: Range<f64>,
    depth: usize,
}

struct VisibleTrack {
    path: AnimationPath,
    depth: usize,
    global_range: Range<f64>,
    clips: Vec<VisibleClip>,
    serial_bands: Vec<SerialBand>,
}

struct ExpandedContainer {
    path: AnimationPath,
    body_range: Range<f64>,
}

pub struct TimelineState {
    pub total_sec: f64,
    pub current_sec: f64,
    width_sec: f64,
    offset_sec: f64,
    expanded: HashSet<AnimationPath>,
    selected: Option<AnimationPath>,
    tree_width: f32,
    visible_tracks: Vec<VisibleTrack>,
    tracks_dirty: bool,
}

impl TimelineState {
    pub fn new(total_sec: f64, definitions: &[AnimDefNode]) -> Self {
        let mut expanded = HashSet::new();
        collect_default_expanded(definitions, &mut Vec::new(), 0, &mut expanded);

        let tree_width = preferred_tree_width(definitions);

        Self {
            total_sec,
            current_sec: 0.0,
            width_sec: total_sec.max(MIN_VISIBLE_SECS),
            offset_sec: 0.0,
            expanded,
            selected: None,
            tree_width,
            visible_tracks: Vec::new(),
            tracks_dirty: true,
        }
    }

    pub fn ui_main_timeline(&mut self, ui: &mut Ui, definitions: &[AnimDefNode]) {
        egui::Frame::canvas(ui.style()).show(ui, |ui| {
            let min_height =
                HEADER_HEIGHT + TRACK_HEIGHT + VIEWPORT_SCROLLBAR_GAP + VIEWPORT_SCROLLBAR_HEIGHT;
            let desired_size = vec2(ui.available_width(), ui.available_height().max(min_height));
            let (timeline_rect, _) = ui.allocate_exact_size(desired_size, Sense::hover());
            let scrollbar_top = timeline_rect.bottom() - VIEWPORT_SCROLLBAR_HEIGHT;
            let track_viewport_rect = Rect::from_min_max(
                timeline_rect.min,
                pos2(
                    timeline_rect.right(),
                    scrollbar_top - VIEWPORT_SCROLLBAR_GAP,
                ),
            );
            let mut track_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("timeline_tracks")
                    .max_rect(track_viewport_rect),
            );
            let scroll_output = ScrollArea::vertical()
                .max_height(track_viewport_rect.height())
                .show(&mut track_ui, |ui| {
                    if self.tracks_dirty {
                        self.visible_tracks = self.build_visible_tracks(definitions);
                        self.tracks_dirty = false;
                    }
                    let tracks = std::mem::take(&mut self.visible_tracks);
                    let tracks_height = tracks.len() as f32 * (TRACK_HEIGHT + TRACK_GAP);
                    let available_height = ui.available_height().max(HEADER_HEIGHT + TRACK_HEIGHT);
                    let content_height = (HEADER_HEIGHT + tracks_height).max(available_height);
                    let desired_size = vec2(ui.available_width(), content_height);
                    let (canvas, response) =
                        ui.allocate_exact_size(desired_size, Sense::click_and_drag());

                    let max_tree_width = (canvas.width() * 0.6).min(MAX_TREE_WIDTH);
                    self.tree_width = self
                        .tree_width
                        .clamp(MIN_TREE_WIDTH.min(max_tree_width), max_tree_width);

                    let initial_separator_x = canvas.left() + self.tree_width;
                    let splitter_rect = Rect::from_min_max(
                        pos2(initial_separator_x - 4.0, canvas.top()),
                        pos2(initial_separator_x + 4.0, canvas.bottom()),
                    );
                    let splitter_response = ui
                        .interact(
                            splitter_rect,
                            ui.id().with("timeline_tree_splitter"),
                            Sense::click_and_drag(),
                        )
                        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                    if splitter_response.dragged() {
                        self.tree_width = (self.tree_width
                            + ui.ctx().input(|input| input.pointer.delta().x))
                        .clamp(MIN_TREE_WIDTH, max_tree_width);
                    }
                    if splitter_response.double_clicked() {
                        self.tree_width =
                            preferred_tree_width(definitions).clamp(MIN_TREE_WIDTH, max_tree_width);
                    }

                    let tree_rect = Rect::from_min_max(
                        canvas.min,
                        pos2(
                            (canvas.left() + self.tree_width).min(canvas.right()),
                            canvas.bottom(),
                        ),
                    );
                    let time_rect =
                        Rect::from_min_max(pos2(tree_rect.right(), canvas.top()), canvas.max);

                    self.interact_timeline(ui, &response, time_rect);
                    self.paint_timeline(ui, canvas, tree_rect, time_rect, &tracks, definitions);
                    if splitter_response.hovered() || splitter_response.dragged() {
                        ui.painter().line_segment(
                            [
                                pos2(tree_rect.right(), canvas.top()),
                                pos2(tree_rect.right(), canvas.bottom()),
                            ],
                            Stroke::new(2.0, ui.visuals().selection.stroke.color),
                        );
                    }

                    if !self.tracks_dirty {
                        self.visible_tracks = tracks;
                    }
                });

            let scrollbar_rect = Rect::from_min_max(
                pos2(timeline_rect.left(), scrollbar_top),
                pos2(scroll_output.inner_rect.right(), timeline_rect.bottom()),
            );
            self.ui_viewport_scrollbar(ui, scrollbar_rect);
        });
    }

    fn ui_viewport_scrollbar(&mut self, ui: &Ui, rect: Rect) {
        let visuals = ui.visuals();
        let painter = ui.painter_at(rect);
        let tree_right = (rect.left() + self.tree_width).min(rect.right());

        painter.rect_filled(rect, 0.0, visuals.panel_fill);
        painter.line_segment(
            [
                pos2(rect.left(), rect.top()),
                pos2(rect.right(), rect.top()),
            ],
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        );
        painter.line_segment(
            [
                pos2(tree_right, rect.top()),
                pos2(tree_right, rect.bottom()),
            ],
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        );

        let time_rect = Rect::from_min_max(pos2(tree_right, rect.top()), rect.max);
        let track_rect = time_rect.shrink2(vec2(6.0, 3.0));
        if track_rect.width() <= 0.0 {
            return;
        }

        painter.rect_filled(track_rect, CornerRadius::same(3), visuals.extreme_bg_color);

        let total_sec = self.total_sec.max(MIN_VISIBLE_SECS);
        let max_offset = (self.total_sec - self.width_sec).max(0.0);
        let visible_ratio = (self.width_sec / total_sec).clamp(0.0, 1.0) as f32;
        let thumb_width = (track_rect.width() * visible_ratio)
            .max(MIN_VIEWPORT_THUMB_WIDTH.min(track_rect.width()))
            .min(track_rect.width());
        let thumb_travel = (track_rect.width() - thumb_width).max(0.0);
        let offset_ratio = if max_offset > 0.0 {
            (self.offset_sec / max_offset).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let thumb_left = track_rect.left() + thumb_travel * offset_ratio;
        let thumb_rect = Rect::from_min_size(
            pos2(thumb_left, track_rect.top()),
            vec2(thumb_width, track_rect.height()),
        );

        let thumb_response = ui
            .interact(
                Rect::from_min_max(
                    pos2(thumb_rect.left(), time_rect.top()),
                    pos2(thumb_rect.right(), time_rect.bottom()),
                ),
                ui.id().with("timeline_viewport_thumb"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text(format!(
                "{} - {}",
                format_time(self.offset_sec),
                format_time(self.offset_sec + self.width_sec)
            ));

        if thumb_response.dragged() && thumb_travel > 0.0 {
            let delta_x = ui.ctx().input(|input| input.pointer.delta().x);
            self.offset_sec += delta_x as f64 / thumb_travel as f64 * max_offset;
            self.clamp_viewport();
        }

        if thumb_travel > 0.0 {
            let left_response = ui.interact(
                Rect::from_min_max(time_rect.min, pos2(thumb_rect.left(), time_rect.bottom())),
                ui.id().with("timeline_viewport_track_left"),
                Sense::click(),
            );
            let right_response = ui.interact(
                Rect::from_min_max(pos2(thumb_rect.right(), time_rect.top()), time_rect.max),
                ui.id().with("timeline_viewport_track_right"),
                Sense::click(),
            );
            if let Some(pointer_pos) = left_response
                .interact_pointer_pos()
                .filter(|_| left_response.clicked())
                .or_else(|| {
                    right_response
                        .interact_pointer_pos()
                        .filter(|_| right_response.clicked())
                })
            {
                let thumb_center =
                    (pointer_pos.x - track_rect.left() - thumb_width * 0.5) / thumb_travel;
                self.offset_sec = thumb_center.clamp(0.0, 1.0) as f64 * max_offset;
                self.clamp_viewport();
            }
        }

        let thumb_color = if thumb_response.dragged() || thumb_response.hovered() {
            visuals.widgets.hovered.bg_fill
        } else {
            visuals.widgets.inactive.bg_fill
        };
        painter.rect_filled(thumb_rect, CornerRadius::same(3), thumb_color);
        painter.line_segment(
            [thumb_rect.left_top(), thumb_rect.right_top()],
            Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.18)),
        );

        if self.total_sec > 0.0 {
            let playhead_ratio = (self.current_sec / self.total_sec).clamp(0.0, 1.0) as f32;
            let playhead_x = track_rect.left() + track_rect.width() * playhead_ratio;
            painter.line_segment(
                [
                    pos2(playhead_x, track_rect.top() - 1.0),
                    pos2(playhead_x, track_rect.bottom() + 1.0),
                ],
                Stroke::new(1.5, visuals.selection.stroke.color),
            );
        }
    }

    fn build_visible_tracks(&self, definitions: &[AnimDefNode]) -> Vec<VisibleTrack> {
        let mut tracks = Vec::new();
        let mut path = Vec::new();
        for (index, info) in definitions.iter().enumerate() {
            path.push(index);
            collect_tracks(
                definitions,
                info,
                &mut path,
                0,
                info.time_range(),
                info.active_range(),
                &self.expanded,
                &mut tracks,
            );
            path.pop();
        }
        tracks
    }

    fn interact_timeline(&mut self, ui: &Ui, response: &egui::Response, time_rect: Rect) {
        let Some(pointer_pos) = response.hover_pos() else {
            return;
        };
        if !time_rect.contains(pointer_pos) {
            return;
        }

        if response.dragged_by(PointerButton::Secondary) {
            let delta_sec =
                response.drag_delta().x as f64 / time_rect.width() as f64 * self.width_sec;
            self.offset_sec -= delta_sec;
            self.clamp_viewport();
        } else if response.dragged_by(PointerButton::Primary) || response.clicked() {
            self.current_sec = self
                .sec_from_x(time_rect, pointer_pos.x)
                .clamp(0.0, self.total_sec);
        }

        let zoom_factor = ui.ctx().input(|input| input.zoom_delta_2d().x);
        if zoom_factor != 1.0 && time_rect.width() > 0.0 {
            let anchor_ratio = ((pointer_pos.x - time_rect.left()) / time_rect.width()) as f64;
            let anchor_sec = self.offset_sec + anchor_ratio * self.width_sec;
            let max_width = self.total_sec.max(MIN_VISIBLE_SECS);
            self.width_sec = (self.width_sec / zoom_factor as f64)
                .clamp(MIN_VISIBLE_SECS.min(max_width), max_width);
            self.offset_sec = anchor_sec - anchor_ratio * self.width_sec;
            self.clamp_viewport();
        }
    }

    fn paint_timeline(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        tree_rect: Rect,
        time_rect: Rect,
        tracks: &[VisibleTrack],
        definitions: &[AnimDefNode],
    ) {
        let painter = ui.painter_at(canvas);
        let font_id = TextStyle::Body.resolve(ui.style());
        let small_font_id = TextStyle::Small.resolve(ui.style());
        let visuals = ui.visuals();

        painter.rect_filled(tree_rect, 0.0, visuals.panel_fill);
        painter.line_segment(
            [
                pos2(tree_rect.right(), canvas.top()),
                pos2(tree_rect.right(), canvas.bottom()),
            ],
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        );

        painter.text(
            pos2(
                tree_rect.left() + 10.0,
                tree_rect.top() + HEADER_HEIGHT * 0.5,
            ),
            Align2::LEFT_CENTER,
            "ANIMATIONS",
            small_font_id.clone(),
            visuals.weak_text_color(),
        );
        painter.line_segment(
            [
                pos2(canvas.left(), canvas.top() + HEADER_HEIGHT),
                pos2(canvas.right(), canvas.top() + HEADER_HEIGHT),
            ],
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        );

        self.paint_grid(
            &painter,
            time_rect,
            canvas.bottom(),
            &small_font_id,
            visuals,
        );

        for (track_index, track) in tracks.iter().enumerate() {
            let top =
                canvas.top() + HEADER_HEIGHT + track_index as f32 * (TRACK_HEIGHT + TRACK_GAP);
            let track_rect = Rect::from_min_max(
                pos2(canvas.left(), top),
                pos2(canvas.right(), top + TRACK_HEIGHT),
            );
            let tree_track_rect =
                Rect::from_min_max(track_rect.min, pos2(tree_rect.right(), track_rect.bottom()));
            let time_track_rect =
                Rect::from_min_max(pos2(time_rect.left(), track_rect.top()), track_rect.max);

            if !track_rect.intersects(painter.clip_rect()) {
                continue;
            }

            if track_index % 2 == 1 {
                painter.rect_filled(track_rect, 0.0, visuals.faint_bg_color);
            }

            self.paint_tree_track(ui, &painter, tree_track_rect, track, &font_id, definitions);
            self.paint_serial_bands(&painter, time_track_rect, track);
            self.paint_track_clips(
                ui,
                &painter,
                time_track_rect,
                track,
                &font_id,
                &small_font_id,
                definitions,
            );
            self.paint_container_rails(
                &painter,
                time_rect,
                tracks,
                track_index,
                track,
                definitions,
            );
        }

        let playhead_x = self.x_from_sec(time_rect, self.current_sec);
        if time_rect.left() <= playhead_x && playhead_x <= time_rect.right() {
            painter.line_segment(
                [
                    pos2(playhead_x, canvas.top()),
                    pos2(playhead_x, canvas.bottom()),
                ],
                Stroke::new(1.5, visuals.selection.stroke.color),
            );
            let marker = [
                pos2(playhead_x - 5.0, canvas.top()),
                pos2(playhead_x + 5.0, canvas.top()),
                pos2(playhead_x, canvas.top() + 6.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                marker.to_vec(),
                visuals.selection.stroke.color,
                Stroke::NONE,
            ));

            let time_text = format_time(self.current_sec);
            let text_size = painter.layout_no_wrap(
                time_text.clone(),
                small_font_id.clone(),
                visuals.text_color(),
            );
            let badge_width = text_size.rect.width() + 10.0;
            let badge_left = (playhead_x - badge_width * 0.5)
                .clamp(time_rect.left(), time_rect.right() - badge_width);
            let badge_rect = Rect::from_min_size(
                pos2(badge_left, canvas.top() + 3.0),
                vec2(badge_width, HEADER_HEIGHT - 6.0),
            );
            painter.rect_filled(badge_rect, CornerRadius::same(3), visuals.selection.bg_fill);
            painter.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                time_text,
                small_font_id,
                visuals.selection.stroke.color,
            );
        }
    }

    fn paint_tree_track(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        track: &VisibleTrack,
        font_id: &FontId,
        definitions: &[AnimDefNode],
    ) {
        let small_font_id = TextStyle::Small.resolve(ui.style());
        let info = definition_at_path(definitions, &track.path);
        let selected = self.selected.as_ref() == Some(&track.path);
        if selected {
            painter.rect_filled(rect, 0.0, ui.visuals().selection.bg_fill);
        }

        for depth in 0..track.depth {
            let x = rect.left() + 14.0 + depth as f32 * INDENT_WIDTH;
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
            );
        }

        let indent_x = rect.left() + 6.0 + track.depth as f32 * INDENT_WIDTH;
        let expandable = is_expandable_container(info) && !info.definitions().is_empty();
        let label_x = if expandable {
            let marker = if self.expanded.contains(&track.path) {
                egui_phosphor::regular::CARET_DOWN
            } else {
                egui_phosphor::regular::CARET_RIGHT
            };
            painter.text(
                pos2(indent_x + 8.0, rect.center().y),
                Align2::CENTER_CENTER,
                marker,
                font_id.clone(),
                ui.visuals().text_color(),
            );
            indent_x + 20.0
        } else {
            indent_x + 4.0
        };

        let duration = track.global_range.end - track.global_range.start;
        painter.text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format_duration(duration),
            small_font_id.clone(),
            ui.visuals().weak_text_color(),
        );

        let label_rect = Rect::from_min_max(
            pos2(label_x, rect.top()),
            pos2(rect.right() - 54.0, rect.bottom()),
        );
        let text_color = if !info.enabled() {
            ui.visuals().weak_text_color()
        } else if info.is_scoped() {
            scope_color()
        } else {
            ui.visuals().text_color()
        };
        let display_label = track_label(info);
        painter.with_clip_rect(label_rect).text(
            pos2(label_x, rect.center().y),
            Align2::LEFT_CENTER,
            display_label,
            font_id.clone(),
            text_color,
        );

        let response = ui
            .interact(
                rect,
                ui.id().with(("animation_track", &track.path)),
                Sense::click(),
            )
            .on_hover_text(format_track_tooltip(info, duration));
        if response.clicked() {
            self.selected = Some(track.path.clone());
        }

        if expandable {
            let toggle_rect = Rect::from_min_size(
                pos2(indent_x, rect.top() + 4.0),
                vec2(18.0, rect.height() - 8.0),
            );
            let toggle_response = ui.interact(
                toggle_rect,
                ui.id().with(("animation_track_toggle", &track.path)),
                Sense::click(),
            );
            if toggle_response.clicked() {
                toggle_path(&mut self.expanded, &track.path);
                self.tracks_dirty = true;
            }
        }
    }

    fn paint_serial_bands(&self, painter: &egui::Painter, track_rect: Rect, track: &VisibleTrack) {
        for band in &track.serial_bands {
            let start_x = self.x_from_sec(track_rect, band.global_range.start);
            let end_x = self.x_from_sec(track_rect, band.global_range.end);
            if track_rect.right() < start_x || end_x < track_rect.left() {
                continue;
            }

            let vertical_inset = (2.0 + band.depth as f32 * 2.0).min(8.0);
            let rect = Rect::from_min_max(
                pos2(
                    start_x.max(track_rect.left()),
                    track_rect.top() + vertical_inset,
                ),
                pos2(
                    end_x.min(track_rect.right()),
                    track_rect.bottom() - vertical_inset,
                ),
            );
            let selected = self.selected.as_ref() == Some(&band.path);
            let color = if selected {
                painter
                    .ctx()
                    .style_of(egui::Theme::Dark)
                    .visuals
                    .selection
                    .stroke
                    .color
            } else {
                container_color().gamma_multiply(0.55)
            };
            painter.rect_filled(rect, CornerRadius::same(3), color.gamma_multiply(0.12));
            painter.line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(if selected { 2.0 } else { 1.0 }, color),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_track_clips(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        track_rect: Rect,
        track: &VisibleTrack,
        font_id: &FontId,
        small_font_id: &FontId,
        definitions: &[AnimDefNode],
    ) {
        let mut clip_index = 0;
        while clip_index < track.clips.len() {
            let clip = &track.clips[clip_index];
            let active_start_x = self.x_from_sec(track_rect, clip.global_range.start);
            let active_end_x = self.x_from_sec(track_rect, clip.global_range.end);
            if track_rect.right() < active_start_x || active_end_x < track_rect.left() {
                clip_index += 1;
                continue;
            }

            let nested_inset = (5.0 + clip.serial_depth as f32 * 1.5).min(9.0);
            let zero_duration = (clip.body_range.end - clip.body_range.start).abs() < f64::EPSILON;
            let active_visible_start = active_start_x.max(track_rect.left());
            let active_visible_end = if zero_duration && !clip.has_holds() {
                (active_start_x + 4.0).min(track_rect.right())
            } else {
                active_end_x
                    .min(track_rect.right())
                    .max(active_visible_start + 1.0)
            };

            // Only collapse ultra-narrow clips when they have no distinct hold segments.
            if !clip.has_holds()
                && active_visible_end - active_visible_start < MIN_INTERACTIVE_CLIP_WIDTH
            {
                let run_start_index = clip_index;
                let run_start_sec = clip.global_range.start;
                let mut run_end_sec = clip.global_range.end;
                let mut run_end_x = active_visible_end;
                let mut run_inset = nested_inset;
                let mut run_selected = self.selected.as_ref() == Some(&clip.path);
                clip_index += 1;

                while let Some(next) = track.clips.get(clip_index) {
                    if next.has_holds() {
                        break;
                    }
                    let next_start_x = self.x_from_sec(track_rect, next.global_range.start);
                    let next_end_x = self.x_from_sec(track_rect, next.global_range.end);
                    if next_start_x > track_rect.right() || next_start_x > run_end_x + 1.0 {
                        break;
                    }

                    let next_zero_duration =
                        (next.body_range.end - next.body_range.start).abs() < f64::EPSILON;
                    let next_visible_start = next_start_x.max(track_rect.left());
                    let next_visible_end = if next_zero_duration {
                        (next_start_x + 4.0).min(track_rect.right())
                    } else {
                        next_end_x
                            .min(track_rect.right())
                            .max(next_visible_start + 1.0)
                    };
                    if next_visible_end - next_visible_start >= MIN_INTERACTIVE_CLIP_WIDTH {
                        break;
                    }

                    run_end_sec = next.global_range.end;
                    run_end_x = run_end_x.max(next_visible_end);
                    run_inset = run_inset.max((5.0 + next.serial_depth as f32 * 1.5).min(9.0));
                    run_selected |= self.selected.as_ref() == Some(&next.path);
                    clip_index += 1;
                }

                let run_rect = Rect::from_min_max(
                    pos2(active_visible_start, track_rect.top() + run_inset),
                    pos2(run_end_x, track_rect.bottom() - run_inset),
                );
                let run_len = clip_index - run_start_index;
                let response = ui
                    .interact(
                        run_rect.expand2(vec2(2.0, 3.0)),
                        ui.id()
                            .with(("animation_clip_cluster", &track.path, run_start_index)),
                        Sense::click(),
                    )
                    .on_hover_text(format!(
                        "{run_len} animations\n{} - {}",
                        format_time(run_start_sec),
                        format_time(run_end_sec)
                    ));
                self.paint_dense_clip_run(painter, run_rect, run_selected, response.hovered());
                if response.clicked() {
                    self.selected = Some(track.path.clone());
                }
                continue;
            }

            let info = definition_at_path(definitions, &clip.path);
            let selected = self.selected.as_ref() == Some(&clip.path);
            let base_color = definition_color(info);

            // 1. Leading hold segment (visually separated from animation body).
            if let Some(hb) = &clip.hold_before_range {
                self.paint_interactive_hold_segment(
                    ui,
                    painter,
                    track_rect,
                    nested_inset,
                    hb,
                    HoldSide::Before,
                    &clip.path,
                    short_anim_name(info.anim_name()),
                    base_color,
                    info.enabled(),
                    selected,
                    small_font_id,
                    "Hold (before)",
                    "hold_before",
                );
            }

            // 2. Trailing hold segment (visually separated from animation body).
            if let Some(ha) = &clip.hold_after_range {
                self.paint_interactive_hold_segment(
                    ui,
                    painter,
                    track_rect,
                    nested_inset,
                    ha,
                    HoldSide::After,
                    &clip.path,
                    short_anim_name(info.anim_name()),
                    base_color,
                    info.enabled(),
                    selected,
                    small_font_id,
                    "Hold (after)",
                    "hold_after",
                );
            }

            // 3. Animation body (or Scoped container with its modifier window + scope hold_after).
            if let Some(scope) = info.scope_def() {
                self.paint_scoped_clip_body(
                    ui,
                    painter,
                    track_rect,
                    nested_inset,
                    clip,
                    track,
                    info,
                    scope,
                    selected,
                    font_id,
                    small_font_id,
                );
            } else {
                let body_start_x = self.x_from_sec(track_rect, clip.body_range.start);
                let body_end_x = self.x_from_sec(track_rect, clip.body_range.end);
                if track_rect.right() >= body_start_x && body_end_x >= track_rect.left() {
                    let visible_start = body_start_x.max(track_rect.left());
                    let visible_end = if zero_duration {
                        (body_start_x + 4.0).min(track_rect.right())
                    } else {
                        body_end_x.min(track_rect.right()).max(visible_start + 1.0)
                    };
                    let clip_rect = Rect::from_min_max(
                        pos2(visible_start, track_rect.top() + nested_inset),
                        pos2(visible_end, track_rect.bottom() - nested_inset),
                    );
                    let response = ui
                        .interact(
                            clip_rect.expand2(vec2(2.0, 3.0)),
                            ui.id().with(("animation_clip", &clip.path)),
                            Sense::click(),
                        )
                        .on_hover_text(format_clip_tooltip(info, clip));
                    self.paint_clip_body(
                        painter,
                        clip_rect,
                        info,
                        selected,
                        response.hovered(),
                        zero_duration,
                        clip.hold_before_range.is_some(),
                        clip.hold_after_range.is_some(),
                        font_id,
                    );
                    if response.clicked() {
                        self.selected = Some(clip.path.clone());
                    }

                    self.paint_inline_expand_toggle(
                        ui, painter, clip_rect, clip, track, info, font_id,
                    );
                }
            }
            clip_index += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_scoped_clip_body(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        track_rect: Rect,
        nested_inset: f32,
        clip: &VisibleClip,
        track: &VisibleTrack,
        info: &AnimDefNode,
        scope: &crate::core::animation::scope::ScopeDef,
        selected: bool,
        font_id: &FontId,
        small_font_id: &FontId,
    ) {
        let body_start_x = self.x_from_sec(track_rect, clip.body_range.start);
        let body_end_x = self.x_from_sec(track_rect, clip.body_range.end);
        if track_rect.right() < body_start_x || body_end_x < track_rect.left() {
            return;
        }

        let visible_start = body_start_x.max(track_rect.left());
        let visible_end = body_end_x.min(track_rect.right()).max(visible_start + 1.0);
        let full_body_rect = Rect::from_min_max(
            pos2(visible_start, track_rect.top() + nested_inset),
            pos2(visible_end, track_rect.bottom() - nested_inset),
        );

        let color = scope_color();
        // Paint subtle container frame across the full wrapped body span so pre-window Identity regions remain visible.
        painter.rect_filled(
            full_body_rect,
            CornerRadius::same(3),
            color.gamma_multiply(0.10),
        );
        painter.rect_stroke(
            full_body_rect,
            CornerRadius::same(3),
            Stroke::new(1.0, color.gamma_multiply(0.35)),
            egui::StrokeKind::Inside,
        );

        let content_duration = info.content_duration_secs();
        let scope_short = short_anim_name(scope.scope_name());
        if let Some(window) = scope.resolved_window(content_duration) {
            let scope_body_global = map_child_range(info, &clip.body_range, &window);
            let scope_zero = (scope_body_global.end - scope_body_global.start).abs() < f64::EPSILON;

            // Trailing scope hold_after segment (after scope window ends, up to child body end).
            let has_scope_hold = scope.hold_after() && window.end < content_duration - 1e-9;
            if has_scope_hold {
                let hold_global =
                    map_child_range(info, &clip.body_range, &(window.end..content_duration));
                self.paint_interactive_hold_segment(
                    ui,
                    painter,
                    track_rect,
                    nested_inset,
                    &hold_global,
                    HoldSide::After,
                    &clip.path,
                    scope_short,
                    color,
                    info.enabled(),
                    selected,
                    small_font_id,
                    "Scope Hold (after)",
                    "scope_hold_after",
                );
            }

            // Active scope modifier window segment.
            let sx0 = self.x_from_sec(track_rect, scope_body_global.start);
            let sx1 = self.x_from_sec(track_rect, scope_body_global.end);
            if track_rect.right() >= sx0 && sx1 >= track_rect.left() {
                let vs = sx0.max(track_rect.left());
                let ve = if scope_zero {
                    (sx0 + 4.0).min(track_rect.right())
                } else {
                    sx1.min(track_rect.right()).max(vs + 1.0)
                };
                let scope_rect = Rect::from_min_max(
                    pos2(vs, track_rect.top() + nested_inset),
                    pos2(ve, track_rect.bottom() - nested_inset),
                );
                let tooltip = format!(
                    "Scope: {}\n{} - {} ({})\nhold_after={}",
                    scope.scope_name(),
                    format_time(scope_body_global.start),
                    format_time(scope_body_global.end),
                    format_duration(scope_body_global.end - scope_body_global.start),
                    scope.hold_after()
                );
                let response = ui
                    .interact(
                        scope_rect.expand2(vec2(2.0, 3.0)),
                        ui.id().with(("scoped_modifier_clip", &clip.path)),
                        Sense::click(),
                    )
                    .on_hover_text(tooltip);
                self.paint_clip_body(
                    painter,
                    scope_rect,
                    info,
                    selected,
                    response.hovered(),
                    scope_zero,
                    false,
                    has_scope_hold,
                    font_id,
                );
                if response.clicked() {
                    self.selected = Some(clip.path.clone());
                }
            }
        } else {
            // Static scope active across the entire child body span.
            let response = ui
                .interact(
                    full_body_rect.expand2(vec2(2.0, 3.0)),
                    ui.id().with(("animation_clip", &clip.path)),
                    Sense::click(),
                )
                .on_hover_text(format!(
                    "Scope (static): {}\n{} - {}",
                    scope.scope_name(),
                    format_time(clip.body_range.start),
                    format_time(clip.body_range.end)
                ));
            let zero_duration = (clip.body_range.end - clip.body_range.start).abs() < f64::EPSILON;
            self.paint_clip_body(
                painter,
                full_body_rect,
                info,
                selected,
                response.hovered(),
                zero_duration,
                clip.hold_before_range.is_some(),
                clip.hold_after_range.is_some(),
                font_id,
            );
            if response.clicked() {
                self.selected = Some(clip.path.clone());
            }
        }

        self.paint_inline_expand_toggle(ui, painter, full_body_rect, clip, track, info, font_id);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_inline_expand_toggle(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        clip_rect: Rect,
        clip: &VisibleClip,
        track: &VisibleTrack,
        info: &AnimDefNode,
        font_id: &FontId,
    ) {
        if is_expandable_container(info)
            && !info.definitions().is_empty()
            && clip.path != track.path
        {
            let marker = if self.expanded.contains(&clip.path) {
                egui_phosphor::regular::CARET_DOWN
            } else {
                egui_phosphor::regular::CARET_RIGHT
            };
            let toggle_rect = Rect::from_min_size(
                pos2(clip_rect.left() + 2.0, clip_rect.top()),
                vec2(14.0, clip_rect.height()),
            );
            painter.text(
                toggle_rect.center(),
                Align2::CENTER_CENTER,
                marker,
                font_id.clone(),
                Color32::BLACK,
            );
            let toggle_response = ui.interact(
                toggle_rect.expand(2.0),
                ui.id().with(("animation_clip_toggle", &clip.path)),
                Sense::click(),
            );
            if toggle_response.clicked() {
                toggle_path(&mut self.expanded, &clip.path);
                self.tracks_dirty = true;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_interactive_hold_segment(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        track_rect: Rect,
        nested_inset: f32,
        range: &Range<f64>,
        side: HoldSide,
        path: &AnimationPath,
        label_name: &str,
        base_color: Color32,
        enabled: bool,
        selected: bool,
        small_font_id: &FontId,
        tooltip_prefix: &str,
        id_salt: &str,
    ) {
        let start_x = self.x_from_sec(track_rect, range.start);
        let end_x = self.x_from_sec(track_rect, range.end);
        if track_rect.right() < start_x || end_x < track_rect.left() {
            return;
        }
        let visible_start = start_x.max(track_rect.left());
        let visible_end = end_x.min(track_rect.right()).max(visible_start + 1.0);
        let rect = Rect::from_min_max(
            pos2(visible_start, track_rect.top() + nested_inset),
            pos2(visible_end, track_rect.bottom() - nested_inset),
        );
        let duration = range.end - range.start;
        let response = ui
            .interact(
                rect.expand2(vec2(1.0, 2.0)),
                ui.id().with((id_salt, path)),
                Sense::click(),
            )
            .on_hover_text(format!(
                "{tooltip_prefix}: {label_name}\n{} - {} ({})",
                format_time(range.start),
                format_time(range.end),
                format_duration(duration)
            ));
        if response.clicked() {
            self.selected = Some(path.clone());
        }
        self.paint_hold_segment(
            painter,
            rect,
            side,
            base_color,
            enabled,
            selected,
            response.hovered(),
            small_font_id,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_hold_segment(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        side: HoldSide,
        base_color: Color32,
        enabled: bool,
        selected: bool,
        hovered: bool,
        small_font_id: &FontId,
    ) {
        // Muted translucent fill distinct from the solid animation body.
        let alpha_factor = if !enabled {
            0.10
        } else if hovered {
            0.30
        } else {
            0.20
        };
        let fill = base_color.gamma_multiply(alpha_factor);
        let corner = match side {
            HoldSide::Before => CornerRadius {
                nw: 4,
                sw: 4,
                ne: 0,
                se: 0,
            },
            HoldSide::After => CornerRadius {
                nw: 0,
                sw: 0,
                ne: 4,
                se: 4,
            },
        };
        painter.rect_filled(rect, corner, fill);

        // Subtle diagonal hatching clipped to the hold segment.
        let clipped = painter.with_clip_rect(rect);
        let hatch_color = base_color.gamma_multiply(if hovered { 0.55 } else { 0.38 });
        let step = 8.0;
        let mut x = rect.left() - rect.height();
        while x < rect.right() {
            clipped.line_segment(
                [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
                Stroke::new(1.0, hatch_color),
            );
            x += step;
        }

        // Dashed top and bottom borders to visually contrast with the solid body bar.
        let border_color = if selected {
            painter
                .ctx()
                .style_of(egui::Theme::Dark)
                .visuals
                .selection
                .stroke
                .color
        } else {
            base_color.gamma_multiply(0.65)
        };
        let dash_stroke = Stroke::new(1.0, border_color);
        let mut dx = rect.left();
        while dx < rect.right() {
            let seg_end = (dx + 4.0).min(rect.right());
            painter.line_segment(
                [pos2(dx, rect.top()), pos2(seg_end, rect.top())],
                dash_stroke,
            );
            painter.line_segment(
                [pos2(dx, rect.bottom()), pos2(seg_end, rect.bottom())],
                dash_stroke,
            );
            dx += 7.0;
        }

        // Crisp vertical divider separating the hold segment from the animation body.
        let divider_x = match side {
            HoldSide::Before => rect.right(),
            HoldSide::After => rect.left(),
        };
        painter.line_segment(
            [pos2(divider_x, rect.top()), pos2(divider_x, rect.bottom())],
            Stroke::new(1.5, base_color.gamma_multiply(0.90)),
        );

        // Outer end cap line.
        let outer_x = match side {
            HoldSide::Before => rect.left(),
            HoldSide::After => rect.right(),
        };
        painter.line_segment(
            [pos2(outer_x, rect.top()), pos2(outer_x, rect.bottom())],
            Stroke::new(1.0, border_color),
        );

        if rect.width() > 36.0 {
            clipped.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "hold",
                small_font_id.clone(),
                Color32::WHITE.gamma_multiply(0.70),
            );
        }
    }

    fn paint_dense_clip_run(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        selected: bool,
        hovered: bool,
    ) {
        let mut color = container_color().gamma_multiply(0.78);
        if hovered {
            color = color.gamma_multiply(1.15);
        }
        let border = if selected {
            painter
                .ctx()
                .style_of(egui::Theme::Dark)
                .visuals
                .selection
                .stroke
                .color
        } else {
            color.gamma_multiply(0.72)
        };
        painter.rect_filled(rect, CornerRadius::same(3), border);
        let inner = rect.shrink(if selected { 2.0 } else { 1.0 });
        painter.rect_filled(inner, CornerRadius::same(2), color);
        painter.line_segment(
            [inner.left_top(), inner.right_top()],
            Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.22)),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_clip_body(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        info: &AnimDefNode,
        selected: bool,
        hovered: bool,
        zero_duration: bool,
        has_hold_before: bool,
        has_hold_after: bool,
        font_id: &FontId,
    ) {
        let mut color = definition_color(info);
        if !info.enabled() {
            color = color.gamma_multiply(0.38);
        } else if hovered {
            color = color.gamma_multiply(1.15);
        }

        let border = if selected {
            painter
                .ctx()
                .style_of(egui::Theme::Dark)
                .visuals
                .selection
                .stroke
                .color
        } else {
            color.gamma_multiply(0.72)
        };
        let corner = CornerRadius {
            nw: if has_hold_before { 0 } else { 4 },
            sw: if has_hold_before { 0 } else { 4 },
            ne: if has_hold_after { 0 } else { 4 },
            se: if has_hold_after { 0 } else { 4 },
        };
        let inner_corner = CornerRadius {
            nw: if has_hold_before { 0 } else { 3 },
            sw: if has_hold_before { 0 } else { 3 },
            ne: if has_hold_after { 0 } else { 3 },
            se: if has_hold_after { 0 } else { 3 },
        };
        painter.rect_filled(rect, corner, border);
        let inner = rect.shrink(if selected { 2.0 } else { 1.0 });
        painter.rect_filled(inner, inner_corner, color);

        if zero_duration {
            painter.line_segment(
                [
                    pos2(rect.center().x, rect.top() - 2.0),
                    pos2(rect.center().x, rect.bottom() + 2.0),
                ],
                Stroke::new(2.0, color),
            );
            return;
        }

        painter.line_segment(
            [inner.left_top(), inner.right_top()],
            Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.28)),
        );

        if !info.enabled() {
            let mut x = rect.left() - rect.height();
            while x < rect.right() {
                painter.line_segment(
                    [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
                    Stroke::new(1.0, Color32::BLACK.gamma_multiply(0.35)),
                );
                x += 7.0;
            }
        }

        let label_inset = if is_expandable_container(info) && !info.definitions().is_empty() {
            17.0
        } else {
            5.0
        };
        if rect.width() > label_inset + 24.0 {
            let label_rect = Rect::from_min_max(
                pos2(rect.left() + label_inset, rect.top()),
                pos2(rect.right() - 4.0, rect.bottom()),
            );
            painter.with_clip_rect(label_rect).text(
                pos2(label_rect.left(), label_rect.center().y),
                Align2::LEFT_CENTER,
                short_anim_name(info.anim_name()),
                font_id.clone(),
                Color32::BLACK,
            );
        }
    }

    fn paint_container_rails(
        &self,
        painter: &egui::Painter,
        time_rect: Rect,
        tracks: &[VisibleTrack],
        track_index: usize,
        track: &VisibleTrack,
        definitions: &[AnimDefNode],
    ) {
        let canvas_top = time_rect.top();
        for clip in &track.clips {
            let info = definition_at_path(definitions, &clip.path);
            if !is_expandable_container(info) || !self.expanded.contains(&clip.path) {
                continue;
            }

            let last_descendant = tracks
                .iter()
                .enumerate()
                .skip(track_index + 1)
                .take_while(|(_, candidate)| is_descendant(&candidate.path, &clip.path))
                .map(|(index, _)| index)
                .last();
            let Some(last_descendant) = last_descendant else {
                continue;
            };

            let rail_top = canvas_top
                + HEADER_HEIGHT
                + track_index as f32 * (TRACK_HEIGHT + TRACK_GAP)
                + TRACK_HEIGHT;
            let rail_bottom = canvas_top
                + HEADER_HEIGHT
                + last_descendant as f32 * (TRACK_HEIGHT + TRACK_GAP)
                + TRACK_HEIGHT;
            let color = definition_color(info).gamma_multiply(0.48);
            for sec in [clip.global_range.start, clip.global_range.end] {
                let x = self.x_from_sec(time_rect, sec);
                if time_rect.left() <= x && x <= time_rect.right() {
                    painter.line_segment(
                        [pos2(x, rail_top), pos2(x, rail_bottom)],
                        Stroke::new(1.0, color),
                    );
                }
            }
        }
    }

    fn paint_grid(
        &self,
        painter: &egui::Painter,
        time_rect: Rect,
        bottom: f32,
        font_id: &FontId,
        visuals: &egui::Visuals,
    ) {
        if time_rect.width() <= 0.0 || self.width_sec <= 0.0 {
            return;
        }

        let painter = painter.with_clip_rect(time_rect);

        let header_rect = Rect::from_min_max(
            time_rect.min,
            pos2(time_rect.right(), time_rect.top() + HEADER_HEIGHT),
        );
        painter.rect_filled(header_rect, 0.0, visuals.panel_fill);

        let step = nice_grid_step(self.width_sec, time_rect.width());
        let first = (self.offset_sec / step).floor() as i64;
        let last = ((self.offset_sec + self.width_sec) / step).ceil() as i64;
        let grid_color = visuals.widgets.noninteractive.bg_stroke.color;
        let text_color = visuals.weak_text_color();

        for index in first..=last {
            let sec = index as f64 * step;
            let x = self.x_from_sec(time_rect, sec);
            painter.line_segment(
                [pos2(x, header_rect.bottom()), pos2(x, bottom)],
                Stroke::new(1.0, grid_color.gamma_multiply(0.52)),
            );
            painter.text(
                pos2(x + 5.0, header_rect.center().y),
                Align2::LEFT_CENTER,
                format_grid_time(sec),
                font_id.clone(),
                text_color,
            );
        }
    }

    fn x_from_sec(&self, rect: Rect, sec: f64) -> f32 {
        rect.left() + ((sec - self.offset_sec) / self.width_sec) as f32 * rect.width()
    }

    fn sec_from_x(&self, rect: Rect, x: f32) -> f64 {
        self.offset_sec + ((x - rect.left()) / rect.width()) as f64 * self.width_sec
    }

    fn clamp_viewport(&mut self) {
        let max_width = self.total_sec.max(MIN_VISIBLE_SECS);
        self.width_sec = self
            .width_sec
            .clamp(MIN_VISIBLE_SECS.min(max_width), max_width);
        let max_offset = (self.total_sec - self.width_sec).max(0.0);
        self.offset_sec = self.offset_sec.clamp(0.0, max_offset);
    }
}

fn collect_default_expanded(
    infos: &[AnimDefNode],
    path: &mut AnimationPath,
    container_depth: usize,
    expanded: &mut HashSet<AnimationPath>,
) {
    for (index, info) in infos.iter().enumerate() {
        path.push(index);
        if is_expandable_container(info) && !info.definitions().is_empty() && container_depth < 2 {
            expanded.insert(path.clone());
        }
        let next_container_depth = container_depth + usize::from(is_expandable_container(info));
        collect_default_expanded(info.definitions(), path, next_container_depth, expanded);
        path.pop();
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_tracks(
    roots: &[AnimDefNode],
    info: &AnimDefNode,
    path: &mut AnimationPath,
    depth: usize,
    global_body_range: Range<f64>,
    global_active_range: Range<f64>,
    expanded: &HashSet<AnimationPath>,
    output: &mut Vec<VisibleTrack>,
) {
    if is_serial_container(info) {
        let mut clips = Vec::new();
        let mut serial_bands = Vec::new();
        let mut expanded_containers = Vec::new();
        collect_serial_content(
            info,
            path,
            global_body_range.clone(),
            global_active_range.clone(),
            0,
            expanded,
            &mut clips,
            &mut serial_bands,
            &mut expanded_containers,
        );
        output.push(VisibleTrack {
            path: path.clone(),
            depth,
            global_range: global_active_range,
            clips,
            serial_bands,
        });

        for container in expanded_containers {
            let container_info = definition_at_path(roots, &container.path);
            for (index, child) in container_info.definitions().iter().enumerate() {
                let mut child_path = container.path.clone();
                child_path.push(index);
                let child_body =
                    map_child_range(container_info, &container.body_range, &child.time_range());
                let child_active =
                    map_child_range(container_info, &container.body_range, &child.active_range());
                collect_tracks(
                    roots,
                    child,
                    &mut child_path,
                    depth + 1,
                    child_body,
                    child_active,
                    expanded,
                    output,
                );
            }
        }
    } else {
        output.push(VisibleTrack {
            path: path.clone(),
            depth,
            global_range: global_active_range.clone(),
            clips: vec![VisibleClip::from_ranges(
                path.clone(),
                global_body_range.clone(),
                global_active_range,
                0,
            )],
            serial_bands: Vec::new(),
        });
        if is_expandable_container(info) && expanded.contains(path) {
            for (index, child) in info.definitions().iter().enumerate() {
                path.push(index);
                let child_body = map_child_range(info, &global_body_range, &child.time_range());
                let child_active = map_child_range(info, &global_body_range, &child.active_range());
                collect_tracks(
                    roots,
                    child,
                    path,
                    depth + 1,
                    child_body,
                    child_active,
                    expanded,
                    output,
                );
                path.pop();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_serial_content(
    info: &AnimDefNode,
    path: &mut AnimationPath,
    global_body_range: Range<f64>,
    global_active_range: Range<f64>,
    serial_depth: usize,
    expanded: &HashSet<AnimationPath>,
    clips: &mut Vec<VisibleClip>,
    bands: &mut Vec<SerialBand>,
    expanded_containers: &mut Vec<ExpandedContainer>,
) {
    bands.push(SerialBand {
        path: path.clone(),
        global_range: global_active_range,
        depth: serial_depth,
    });

    for (index, child) in info.definitions().iter().enumerate() {
        path.push(index);
        let child_body = map_child_range(info, &global_body_range, &child.time_range());
        let child_active = map_child_range(info, &global_body_range, &child.active_range());
        if is_serial_container(child) {
            collect_serial_content(
                child,
                path,
                child_body,
                child_active,
                serial_depth + 1,
                expanded,
                clips,
                bands,
                expanded_containers,
            );
        } else {
            clips.push(VisibleClip::from_ranges(
                path.clone(),
                child_body.clone(),
                child_active,
                serial_depth,
            ));
            if is_expandable_container(child) && expanded.contains(path) {
                expanded_containers.push(ExpandedContainer {
                    path: path.clone(),
                    body_range: child_body,
                });
            }
        }
        path.pop();
    }
}

fn map_child_range(
    parent: &AnimDefNode,
    parent_global_body_range: &Range<f64>,
    child_range: &Range<f64>,
) -> Range<f64> {
    let content_duration = parent.content_duration_secs();
    if content_duration <= 0.0 {
        return parent_global_body_range.start..parent_global_body_range.start;
    }

    let duration = parent_global_body_range.end - parent_global_body_range.start;
    let start_alpha = child_range.start / content_duration;
    let end_alpha = child_range.end / content_duration;
    parent_global_body_range.start + duration * start_alpha
        ..parent_global_body_range.start + duration * end_alpha
}

fn definition_at_path<'a>(roots: &'a [AnimDefNode], path: &[usize]) -> &'a AnimDefNode {
    let mut info = &roots[path[0]];
    for &index in &path[1..] {
        info = &info.definitions()[index];
    }
    info
}

fn is_descendant(candidate: &[usize], parent: &[usize]) -> bool {
    candidate.len() > parent.len() && candidate.starts_with(parent)
}

fn toggle_path(expanded: &mut HashSet<AnimationPath>, path: &[usize]) {
    if !expanded.remove(path) {
        expanded.insert(path.to_vec());
    }
}

fn short_anim_name(name: &str) -> &str {
    // Trim the Pure<...>/Iterative<...> adapter wrappers to show the inner type.
    let name = [
        "ranim_core::animation::eval::pure::Pure<",
        "ranim_core::animation::eval::iterative::Iterative<",
    ]
    .iter()
    .find_map(|prefix| name.strip_prefix(prefix).and_then(|s| s.strip_suffix('>')))
    .unwrap_or(name);
    let outer_type = name.split('<').next().unwrap_or(name);
    let short = outer_type.rsplit("::").next().unwrap_or(outer_type);
    if short == "{{closure}}" {
        "Eval"
    } else {
        short
    }
}

fn track_label(info: &AnimDefNode) -> String {
    if let Some(scope) = info.scope_def() {
        format!("Scoped({})", short_anim_name(scope.scope_name()))
    } else {
        short_anim_name(info.anim_name()).to_owned()
    }
}

fn format_track_tooltip(info: &AnimDefNode, active_duration: f64) -> String {
    let mut text = format!("{}\n{}", info.anim_name(), format_duration(active_duration));
    if info.hold_before() > 0.0 || info.hold_after() > 0.0 {
        text.push_str(&format!(
            "\nbody: {}  hold_before: {}  hold_after: {}",
            format_duration(info.duration_secs()),
            format_duration(info.hold_before()),
            format_duration(info.hold_after()),
        ));
    }
    if let Some(scope) = info.scope_def() {
        if scope.is_static() {
            text.push_str("\nscope: static");
        } else if let Some(w) = scope.resolved_window(info.content_duration_secs()) {
            text.push_str(&format!(
                "\nscope window: {} - {} (hold_after={})",
                format_time(w.start),
                format_time(w.end),
                scope.hold_after()
            ));
        }
    }
    text
}

fn format_clip_tooltip(info: &AnimDefNode, clip: &VisibleClip) -> String {
    let mut text = format!(
        "{}\nBody: {} - {}",
        info.anim_name(),
        format_time(clip.body_range.start),
        format_time(clip.body_range.end)
    );
    if let Some(hb) = &clip.hold_before_range {
        text.push_str(&format!(
            "\nHold (before): {} - {} ({})",
            format_time(hb.start),
            format_time(hb.end),
            format_duration(hb.end - hb.start)
        ));
    }
    if let Some(ha) = &clip.hold_after_range {
        text.push_str(&format!(
            "\nHold (after): {} - {} ({})",
            format_time(ha.start),
            format_time(ha.end),
            format_duration(ha.end - ha.start)
        ));
    }
    text
}

fn preferred_tree_width(infos: &[AnimDefNode]) -> f32 {
    fn required_width(infos: &[AnimDefNode], container_depth: usize, widest: &mut f32) {
        for info in infos {
            if !info.is_container() || !info.definitions().is_empty() {
                let indent = container_depth as f32 * INDENT_WIDTH;
                let toggle = if is_expandable_container(info) && !info.definitions().is_empty() {
                    20.0
                } else {
                    4.0
                };
                let label = track_label(info).chars().count() as f32 * 7.25;
                let duration_column = 54.0;
                *widest = widest.max(6.0 + indent + toggle + label + duration_column);
            }
            let child_depth = container_depth + usize::from(is_expandable_container(info));
            required_width(info.definitions(), child_depth, widest);
        }
    }

    let mut widest = MIN_TREE_WIDTH;
    required_width(infos, 0, &mut widest);
    widest.clamp(MIN_TREE_WIDTH, 320.0)
}

fn definition_color(info: &AnimDefNode) -> Color32 {
    let rgba = if info.is_scoped() {
        manim::PURPLE_C.to_rgba8()
    } else if info.is_container() {
        manim::ORANGE.to_rgba8()
    } else if info.is_audio() {
        manim::GREEN_C.to_rgba8()
    } else if info.anim_name().contains("::Static<") {
        manim::YELLOW_C.to_rgba8()
    } else {
        manim::BLUE_C.to_rgba8()
    };
    Rgba::from_srgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a).into()
}

/// Ordered, non-overlapping `Sequence` containers fold onto one visual track.
/// `Stack` and `Scoped` nodes are never folded as serial containers.
fn is_serial_container(info: &AnimDefNode) -> bool {
    info.is_sequence()
        && info
            .definitions()
            .windows(2)
            .all(|pair| pair[0].active_range().end <= pair[1].active_range().start)
}

/// `Stack`, `Scoped`, and any overlapping `Sequence` expand into child rows.
fn is_expandable_container(info: &AnimDefNode) -> bool {
    info.is_stack() || info.is_scoped() || (info.is_sequence() && !is_serial_container(info))
}

fn container_color() -> Color32 {
    let rgba = manim::ORANGE.to_rgba8();
    Rgba::from_srgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a).into()
}

fn scope_color() -> Color32 {
    let rgba = manim::PURPLE_C.to_rgba8();
    Rgba::from_srgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a).into()
}

fn nice_grid_step(width_sec: f64, width_points: f32) -> f64 {
    let target_lines = (width_points / 90.0).max(1.0) as f64;
    let raw_step = width_sec / target_lines;
    let magnitude = 10.0f64.powf(raw_step.log10().floor());
    let normalized = raw_step / magnitude;
    let factor = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    factor * magnitude
}

fn format_grid_time(sec: f64) -> String {
    if sec.abs() >= 10.0 {
        format!("{sec:.1}s")
    } else {
        format!("{sec:.2}s")
    }
}

fn format_duration(sec: f64) -> String {
    if sec >= 10.0 {
        format!("{sec:.1}s")
    } else {
        format!("{sec:.3}s")
    }
}

fn format_time(sec: f64) -> String {
    format!("{sec:.3}s")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ranim_core::{
        animation::{
            AnimRecipe, build::PlaybackExt, compose::sequence::AnimSequence, eval::Static,
            node::AnimNode, scope,
        },
        glam::DVec3,
        lagged, stack,
    };

    fn animation(range: Range<f64>) -> AnimDefNode {
        let mut definition: AnimDefNode = Static(0_u8).into();
        definition.time_range = Some(range);
        definition
    }

    #[test]
    fn sequence_folds_onto_one_track_while_stack_and_scoped_expand() {
        let mut seq = AnimDefNode::sequence(vec![animation(0.0..1.0), animation(1.0..3.0)]);
        seq.time_range = Some(0.0..3.0);
        seq.internal_time_secs = Some(3.0);
        let mut tracks = Vec::new();
        collect_tracks(
            std::slice::from_ref(&seq),
            &seq,
            &mut vec![0],
            0,
            10.0..16.0,
            10.0..16.0,
            &HashSet::from([vec![0]]),
            &mut tracks,
        );
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].clips.len(), 2);
        assert_eq!(tracks[0].clips[0].body_range, 10.0..12.0);
        assert_eq!(tracks[0].clips[1].body_range, 12.0..16.0);

        // Stack always expands even when children do not overlap.
        let mut stk = AnimDefNode::stack(vec![animation(0.0..1.0), animation(1.0..3.0)]);
        stk.time_range = Some(0.0..3.0);
        stk.internal_time_secs = Some(3.0);
        tracks.clear();
        collect_tracks(
            std::slice::from_ref(&stk),
            &stk,
            &mut vec![0],
            0,
            10.0..16.0,
            10.0..16.0,
            &HashSet::from([vec![0]]),
            &mut tracks,
        );
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[1].path, vec![0, 0]);
        assert_eq!(tracks[1].global_range, 10.0..12.0);
        assert_eq!(tracks[2].path, vec![0, 1]);
        assert_eq!(tracks[2].global_range, 12.0..16.0);

        // Scoped is never folded by is_serial_container and expands to show its child.
        let scoped: AnimDefNode = stack![
            Static(1_u8).with_duration(1.0),
            Static(2_u8).with_duration(2.0),
        ]
        .with_scope(scope::shift(DVec3::X).at(0.5).with_duration(1.0));
        assert!(!is_serial_container(&scoped));
        assert!(is_expandable_container(&scoped));
        let roots = [scoped];
        let state = TimelineState::new(2.0, &roots);
        let tracks = state.build_visible_tracks(&roots);
        // Row 0: Scoped, Row 1: inner Stack, Row 2 & 3: Stack children
        assert_eq!(tracks.len(), 4);
        assert_eq!(tracks[0].path, vec![0]);
        assert_eq!(tracks[1].path, vec![0, 0]);
    }

    #[test]
    fn sequence_holds_and_lagged_fills_keep_body_and_hold_segments_separate() {
        let mut seq = AnimSequence::new();
        seq.push(Static(1_u8).with_duration(1.0)).hold(2.0);
        let seq_node: AnimDefNode = seq.into();
        let roots = [seq_node];
        let state = TimelineState::new(3.0, &roots);
        let tracks = state.build_visible_tracks(&roots);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].clips.len(), 1);
        let clip = &tracks[0].clips[0];
        assert_eq!(clip.body_range, 0.0..1.0);
        assert_eq!(clip.hold_before_range, None);
        assert_eq!(clip.hold_after_range, Some(1.0..3.0));
        assert_eq!(clip.global_range, 0.0..3.0);

        // Lagged expands as a Stack where each child separates body vs leading/trailing holds.
        let lagged_node: AnimDefNode = lagged![
            0.5;
            Static(1_u8).with_duration(1.0),
            Static(2_u8).with_duration(1.0),
        ]
        .into();
        let roots = [lagged_node];
        let state = TimelineState::new(1.5, &roots);
        let tracks = state.build_visible_tracks(&roots);
        assert_eq!(tracks.len(), 3);
        // Child 0: body 0..1, hold_after 1..1.5
        assert_eq!(tracks[1].clips[0].body_range, 0.0..1.0);
        assert_eq!(tracks[1].clips[0].hold_before_range, None);
        assert_eq!(tracks[1].clips[0].hold_after_range, Some(1.0..1.5));
        // Child 1: hold_before 0..0.5, body 0.5..1.5
        assert_eq!(tracks[2].clips[0].body_range, 0.5..1.5);
        assert_eq!(tracks[2].clips[0].hold_before_range, Some(0.0..0.5));
        assert_eq!(tracks[2].clips[0].hold_after_range, None);
    }

    #[test]
    fn a_recipe_leaf_stays_one_timeline_clip_even_when_runtime_expands() {
        struct Expand;
        impl AnimRecipe<()> for Expand {
            fn build(&self, _: &()) -> AnimNode {
                AnimDefNode::sequence(vec![animation(0.0..1.0), animation(1.0..2.0)]).build()
            }
        }
        let definition = AnimDefNode::from_recipe((), Expand);
        assert_eq!(definition.build().children().len(), 2);
        let roots = [definition];
        let state = TimelineState::new(2.0, &roots);
        let tracks = state.build_visible_tracks(&roots);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].clips.len(), 1);
        assert_eq!(tracks[0].clips[0].path, [0]);
    }
}
