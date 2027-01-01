use super::*;

const HEADER_INSET: f32 = 20.0;
const GAP_BEFORE_LAST_BUTTON: f32 = 12.0;

// The window buttons' width past `header_frame`'s inset.
pub(super) fn controls_room(ui: &egui::Ui) -> f32 {
    let room =
        vino_ui::window::controls_width() + vino_ui::window::BAR_GAP + GAP_BEFORE_LAST_BUTTON;
    (room - HEADER_INSET - ui.spacing().item_spacing.x).max(0.0)
}

pub(super) fn stamp_pill(ui: &mut egui::Ui, seconds: u64) -> egui::Response {
    let p = theme::palette(ui.ctx());
    let text = format!("[{}]", sessions::stamp(seconds));
    let galley = ui.painter().layout_no_wrap(
        text.clone(),
        egui::FontId::monospace(11.5),
        Color32::PLACEHOLDER,
    );
    let (rect, response) =
        ui.allocate_exact_size(galley.size() + egui::vec2(12.0, 4.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &text));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if response.hovered() { p.field } else { p.tint };
        painter.rect_filled(rect, theme::shape::full(rect.height()), fill);
        painter.galley(rect.center() - galley.size() / 2.0, galley, p.accent);
        if response.has_focus() {
            let focus = rect.expand(2.0);
            painter.rect_stroke(
                focus,
                theme::shape::full(focus.height()),
                egui::Stroke::new(2.0_f32, p.accent),
                egui::StrokeKind::Inside,
            );
        }
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "Jump to {} in transcript",
            sessions::stamp(seconds)
        ))
}
