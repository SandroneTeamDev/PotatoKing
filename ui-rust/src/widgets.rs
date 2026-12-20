use crate::model::{HeatCell, UsagePoint};
use crate::text::{format_count, Language};
use crate::theme::Palette;
use eframe::egui::{self, Align, Align2, Color32, FontFamily, FontId, Layout, Rect, Response, RichText, Rounding, Sense, Shape, Stroke, TextStyle, Vec2};

pub fn card<R>(ui: &mut egui::Ui, palette: &Palette, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(palette.card)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(14.0))
        .inner_margin(egui::Margin::same(15.0))
        .outer_margin(egui::Margin::symmetric(0.0, 5.0))
        .show(ui, add)
        .inner
}

pub fn section_title(ui: &mut egui::Ui, title: &str, subtitle: &str, palette: &Palette) {
    ui.label(RichText::new(title).text_style(TextStyle::Name("PanelTitle".into())).strong());
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).small().color(palette.faint));
    }
    ui.add_space(5.0);
}

pub fn caption(ui: &mut egui::Ui, text: impl Into<String>, palette: &Palette) {
    ui.label(RichText::new(text.into()).text_style(TextStyle::Name("Caption".into())).color(palette.faint));
}

pub fn mono(ui: &mut egui::Ui, text: impl Into<String>, palette: &Palette) {
    ui.label(RichText::new(text.into()).family(FontFamily::Monospace).size(11.0).color(palette.muted));
}

pub fn pill(ui: &mut egui::Ui, text: &str, color: Color32, text_color: Color32) {
    egui::Frame::none()
        .fill(color)
        .rounding(Rounding::same(20.0))
        .inner_margin(egui::Margin::symmetric(9.0, 4.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(text_color));
        });
}

pub fn status_dot(ui: &mut egui::Ui, healthy: bool, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, if healthy { palette.success } else { palette.error });
}

pub fn primary_button(ui: &mut egui::Ui, text: &str, palette: &Palette) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(palette.primary_text).strong())
            .fill(palette.primary)
            .stroke(Stroke::new(1.0_f32, palette.primary))
            .rounding(Rounding::same(10.0)),
    )
}

pub fn secondary_button(ui: &mut egui::Ui, text: &str, palette: &Palette) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(palette.text))
            .fill(palette.card_high)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .rounding(Rounding::same(10.0)),
    )
}

pub fn danger_button(ui: &mut egui::Ui, text: &str, palette: &Palette) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(palette.error))
            .fill(Palette::with_alpha(palette.error, 18))
            .stroke(Stroke::new(1.0_f32, Palette::with_alpha(palette.error, 100)))
            .rounding(Rounding::same(10.0)),
    )
}

pub fn metric(ui: &mut egui::Ui, title: &str, value: &str, detail: &str, palette: &Palette) {
    card(ui, palette, |ui| {
        ui.set_min_width(130.0);
        caption(ui, title, palette);
        ui.label(RichText::new(value).text_style(TextStyle::Name("Metric".into())).strong().color(palette.text));
        if !detail.is_empty() {
            caption(ui, detail, palette);
        }
    });
}

pub fn key_value(ui: &mut egui::Ui, key: &str, value: &str, palette: &Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(palette.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).color(palette.text));
        });
    });
}

pub fn empty(ui: &mut egui::Ui, title: &str, detail: &str, palette: &Palette) {
    ui.vertical_centered(|ui| {
        ui.add_space(30.0);
        ui.label(RichText::new(title).heading().color(palette.muted));
        ui.add_space(5.0);
        ui.label(RichText::new(detail).color(palette.faint));
        ui.add_space(30.0);
    });
}

pub fn progress(ui: &mut egui::Ui, fraction: f32, color: Color32, palette: &Palette) {
    let desired = Vec2::new(ui.available_width().max(30.0), 7.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let rounding = Rounding::same(4.0);
    ui.painter().rect(rect, rounding, palette.card_high, Stroke::NONE);
    if fraction > 0.0 {
        let mut filled = rect;
        filled.set_width(rect.width() * fraction.clamp(0.0, 1.0));
        ui.painter().rect(filled, rounding, color, Stroke::NONE);
    }
}

pub fn stacked_bars(ui: &mut egui::Ui, points: &[UsagePoint], palette: &Palette, height: f32) {
    if points.is_empty() {
        empty(ui, "No data", "No activity in this range", palette);
        return;
    }
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    let peak = points
        .iter()
        .map(|point| point.bucket.tokens_in + point.bucket.tokens_out + point.bucket.cache_hits + point.bucket.cache_write_tokens)
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let slot = rect.width() / points.len().max(1) as f32;
    let bar_width = (slot * 0.7).clamp(2.0, 32.0);
    let baseline = rect.bottom() - 22.0;
    let chart_height = height - 34.0;
    for (index, point) in points.iter().enumerate() {
        let x = rect.left() + slot * index as f32 + slot / 2.0;
        let mut bottom = baseline;
        let values = [
            (point.bucket.tokens_in, palette.primary),
            (point.bucket.tokens_out, palette.tertiary),
            (point.bucket.cache_hits + point.bucket.cache_write_tokens, palette.secondary),
        ];
        for (value, color) in values {
            if value == 0 {
                continue;
            }
            let h = chart_height * value as f32 / peak;
            let bar = Rect::from_min_max(
                egui::pos2(x - bar_width / 2.0, bottom - h),
                egui::pos2(x + bar_width / 2.0, bottom),
            );
            painter.rect_filled(bar, 2.0, color);
            bottom -= h;
        }
    }
    painter.line_segment(
        [egui::pos2(rect.left(), baseline), egui::pos2(rect.right(), baseline)],
        Stroke::new(1.0_f32, palette.border),
    );
    painter.text(
        egui::pos2(rect.left(), rect.bottom() - 14.0),
        Align2::LEFT_TOP,
        points.first().map(|point| point.label.clone()).unwrap_or_default(),
        FontId::proportional(10.0),
        palette.faint,
    );
    painter.text(
        egui::pos2(rect.right(), rect.bottom() - 14.0),
        Align2::RIGHT_TOP,
        points.last().map(|point| point.label.clone()).unwrap_or_default(),
        FontId::proportional(10.0),
        palette.faint,
    );
    response.on_hover_ui(|ui| {
        for point in points {
            ui.label(format!(
                "{} · {} tokens · ${:.6}",
                point.label,
                point.bucket.tokens,
                point.bucket.actual_cost
            ));
        }
    });
}

pub fn donut(ui: &mut egui::Ui, values: &[(String, f64, Color32)], palette: &Palette) {
    let total: f64 = values.iter().map(|entry| entry.1.max(0.0)).sum();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 138.0), Sense::hover());
    let center = egui::pos2(rect.left() + 72.0, rect.center().y);
    let radius = 50.0;
    let mut start = -std::f32::consts::FRAC_PI_2;
    if total <= 0.0 {
        ui.painter().circle_stroke(center, radius, Stroke::new(14.0_f32, palette.card_high));
    } else {
        for (_, value, color) in values {
            let angle = (*value / total) as f32 * std::f32::consts::TAU;
            if angle <= 0.0 {
                continue;
            }
            let steps = (angle.abs() * 40.0).ceil().max(4.0) as usize;
            let points: Vec<_> = (0..=steps)
                .map(|step| {
                    let theta = start + angle * step as f32 / steps as f32;
                    center + Vec2::new(theta.cos() * radius, theta.sin() * radius)
                })
                .collect();
            ui.painter().add(Shape::line(points, Stroke::new(14.0_f32, *color)));
            start += angle;
        }
    }
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        format_count(total as u64),
        FontId::proportional(17.0),
        palette.text,
    );
    let legend = Rect::from_min_max(egui::pos2(rect.left() + 148.0, rect.top()), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(legend).layout(Layout::top_down(Align::LEFT)));
    child.add_space(12.0);
    for (label, value, color) in values {
        child.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, *color);
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let share = if total > 0.0 { *value / total * 100.0 } else { 0.0 };
                ui.label(format!("{share:.1}%"));
            });
        });
    }
}

pub fn heatmap(ui: &mut egui::Ui, cells: &[HeatCell], palette: &Palette) {
    if cells.is_empty() {
        return;
    }
    let available = ui.available_width();
    let gap = 3.0;
    let cell_size = ((available - gap * 11.0) / 12.0).clamp(12.0, 34.0);
    let width = cell_size * 12.0 + gap * 11.0;
    let height = cell_size * 7.0 + gap * 6.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let peak = cells.iter().map(|cell| cell.requests).max().unwrap_or(1).max(1) as f32;
    for (index, cell) in cells.iter().enumerate() {
        let week = index / 7;
        let day = index % 7;
        let tile = Rect::from_min_size(
            egui::pos2(
                rect.left() + week as f32 * (cell_size + gap),
                rect.top() + day as f32 * (cell_size + gap),
            ),
            Vec2::splat(cell_size),
        );
        let intensity = cell.requests as f32 / peak;
        let color = if cell.requests == 0 {
            palette.card_high
        } else {
            Palette::with_alpha(palette.primary, (70.0 + intensity * 185.0) as u8)
        };
        ui.painter().rect_filled(tile, 3.0, color);
        ui.interact(tile, egui::Id::new(("heat", index)), Sense::hover()).on_hover_text(format!(
            "{} · {} requests · {} tokens",
            cell.date, cell.requests, cell.tokens
        ));
    }
}

pub fn inline_legend(ui: &mut egui::Ui, entries: &[(&str, Color32)]) {
    ui.horizontal_wrapped(|ui| {
        for (label, color) in entries {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 3.5, *color);
            ui.label(RichText::new(*label).size(11.0));
            ui.add_space(4.0);
        }
    });
}

pub fn selectable_tab(ui: &mut egui::Ui, text: &str, selected: bool, palette: &Palette) -> Response {
    let fill = if selected { palette.primary_container } else { Color32::TRANSPARENT };
    let stroke = if selected { Stroke::new(1.0_f32, palette.primary) } else { Stroke::NONE };
    ui.add(egui::Button::new(text).fill(fill).stroke(stroke).rounding(Rounding::same(10.0)))
}

pub fn language_name(language: Language) -> &'static str {
    match language {
        Language::Chinese => "中文",
        Language::English => "English",
    }
}
