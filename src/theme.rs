use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, RichText, Stroke};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub card: Color32,
    pub row_alt: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub cyan: Color32,
    pub emerald: Color32,
    pub amber: Color32,
    pub danger: Color32,
    pub violet: Color32,
    pub text: Color32,
    pub muted: Color32,
}

impl Palette {
    pub const fn dark() -> Self {
        Self {
            bg: Color32::from_rgb(7, 11, 18),
            surface: Color32::from_rgb(13, 20, 32),
            card: Color32::from_rgb(18, 28, 44),
            row_alt: Color32::from_rgb(15, 23, 37),
            border: Color32::from_rgb(31, 46, 69),
            accent: Color32::from_rgb(20, 184, 166),
            accent_soft: Color32::from_rgb(15, 46, 50),
            on_accent: Color32::from_rgb(6, 17, 22),
            cyan: Color32::from_rgb(34, 211, 238),
            emerald: Color32::from_rgb(16, 185, 129),
            amber: Color32::from_rgb(245, 158, 11),
            danger: Color32::from_rgb(244, 63, 94),
            violet: Color32::from_rgb(139, 92, 246),
            text: Color32::from_rgb(237, 242, 247),
            muted: Color32::from_rgb(138, 155, 179),
        }
    }

    pub const fn light() -> Self {
        Self {
            bg: Color32::from_rgb(244, 247, 251),
            surface: Color32::WHITE,
            card: Color32::from_rgb(248, 250, 252),
            row_alt: Color32::from_rgb(241, 245, 249),
            border: Color32::from_rgb(218, 226, 236),
            accent: Color32::from_rgb(13, 148, 136),
            accent_soft: Color32::from_rgb(224, 245, 242),
            on_accent: Color32::WHITE,
            cyan: Color32::from_rgb(8, 145, 178),
            emerald: Color32::from_rgb(5, 150, 105),
            amber: Color32::from_rgb(180, 83, 9),
            danger: Color32::from_rgb(225, 29, 72),
            violet: Color32::from_rgb(124, 58, 237),
            text: Color32::from_rgb(15, 23, 42),
            muted: Color32::from_rgb(100, 116, 139),
        }
    }
}

pub fn mode(context: &egui::Context) -> ThemeMode {
    context.data_mut(|data| {
        data.get_temp::<ThemeMode>(egui::Id::unique("foa_theme_mode"))
            .unwrap_or(ThemeMode::Dark)
    })
}

pub fn palette(context: &egui::Context) -> Palette {
    match mode(context) {
        ThemeMode::Dark => Palette::dark(),
        ThemeMode::Light => Palette::light(),
    }
}

pub fn configure(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "cjk".into(),
        egui::FontData::from_static(include_bytes!("assets/NotoSansCJKsc-Regular.otf")).into(),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "cjk".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("cjk".into());
    context.set_fonts(fonts);
    apply(context, ThemeMode::Dark);
}

pub fn apply(context: &egui::Context, next: ThemeMode) {
    context.data_mut(|data| data.insert_temp(egui::Id::unique("foa_theme_mode"), next));
    let pal = match next {
        ThemeMode::Dark => {
            context.set_theme(egui::Theme::Dark);
            Palette::dark()
        }
        ThemeMode::Light => {
            context.set_theme(egui::Theme::Light);
            Palette::light()
        }
    };
    let mut style = egui::Style {
        visuals: match next {
            ThemeMode::Dark => egui::Visuals::dark(),
            ThemeMode::Light => egui::Visuals::light(),
        },
        ..Default::default()
    };
    configure_visuals(&mut style.visuals, pal);
    configure_spacing(&mut style);
    context.set_global_style(style);
}

fn configure_spacing(style: &mut egui::Style) {
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size = egui::vec2(34.0, 32.0);
    style.spacing.icon_width = 16.0;
    style.spacing.icon_width_inner = 9.0;
    style.spacing.icon_spacing = 7.0;
    style.spacing.text_edit_width = 240.0;
    style.spacing.window_margin = egui::Margin::same(18);
    style.spacing.menu_margin = egui::Margin::same(8);
    for (text_style, font) in [
        (egui::TextStyle::Heading, FontId::proportional(22.0)),
        (egui::TextStyle::Body, FontId::proportional(14.0)),
        (egui::TextStyle::Button, FontId::proportional(13.5)),
        (egui::TextStyle::Small, FontId::proportional(12.0)),
        (egui::TextStyle::Monospace, FontId::monospace(12.5)),
    ] {
        style.text_styles.insert(text_style, font);
    }
}

fn configure_visuals(visuals: &mut egui::Visuals, pal: Palette) {
    visuals.override_text_color = Some(pal.text);
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.surface;
    visuals.window_stroke = Stroke::new(1.0, pal.border);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = pal.bg;
    visuals.faint_bg_color = pal.row_alt;
    visuals.hyperlink_color = pal.accent;
    visuals.warn_fg_color = pal.amber;
    visuals.error_fg_color = pal.danger;
    visuals.selection.bg_fill = pal.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, pal.accent);
    visuals.text_cursor.stroke = Stroke::new(2.0, pal.accent);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(8);
        widget.bg_fill = pal.card;
        widget.weak_bg_fill = pal.card;
        widget.bg_stroke = Stroke::new(1.0, pal.border);
        widget.fg_stroke = Stroke::new(1.4, pal.text);
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.weak_bg_fill = pal.surface;
    visuals.widgets.hovered.bg_fill = pal.accent_soft;
    visuals.widgets.hovered.weak_bg_fill = pal.accent_soft;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent);
    visuals.widgets.active.bg_fill = pal.accent_soft;
    visuals.widgets.active.weak_bg_fill = pal.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, pal.accent);
    visuals.widgets.open.bg_fill = pal.accent_soft;
    visuals.widgets.open.weak_bg_fill = pal.accent_soft;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, pal.accent);
}

pub fn surface_frame(pal: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.surface)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(12)
        .inner_margin(16)
}

pub fn card_frame(pal: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(10)
        .inner_margin(12)
}

pub fn accent_frame(pal: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.accent_soft)
        .stroke(Stroke::new(1.0, pal.accent))
        .corner_radius(12)
        .inner_margin(16)
}

pub fn muted(pal: Palette, text: impl Into<String>) -> RichText {
    RichText::new(text).color(pal.muted)
}

pub fn primary_button(pal: Palette, text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(pal.on_accent).strong().size(13.5))
        .fill(pal.accent)
        .stroke(Stroke::NONE)
        .corner_radius(8)
        .min_size(egui::vec2(0.0, 30.0))
}

pub fn segmented_button(
    ui: &mut egui::Ui,
    pal: Palette,
    selected: bool,
    text: &str,
) -> egui::Response {
    let fill = if selected { pal.card } else { Color32::TRANSPARENT };
    let stroke = if selected {
        Stroke::new(1.0, pal.accent)
    } else {
        Stroke::NONE
    };
    let color = if selected { pal.text } else { pal.muted };
    ui.add(
        egui::Button::new(RichText::new(text).color(color).size(13.0).strong())
            .fill(fill)
            .stroke(stroke)
            .corner_radius(8)
            .min_size(egui::vec2(0.0, 28.0)),
    )
}

pub fn compact_controls(ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
    ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
    ui.spacing_mut().interact_size = egui::vec2(28.0, 26.0);
}

pub fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(11.5).strong());
        });
}

pub fn progress_bar(ui: &mut egui::Ui, pal: Palette, fraction: f32, color: Color32, height: f32) {
    let clamped = fraction.clamp(0.0, 1.0);
    let width = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    let radius = height * 0.5;
    painter.rect_filled(rect, radius, pal.border.gamma_multiply(0.55));
    if clamped > 0.0 {
        let fill_rect =
            egui::Rect::from_min_size(rect.min, egui::vec2((width * clamped).max(height), height));
        painter.rect_filled(fill_rect, radius, color);
    }
}

pub fn kpi_card(
    ui: &mut egui::Ui,
    pal: Palette,
    label: &str,
    value: &str,
    caption: &str,
    accent: Color32,
    progress: Option<f32>,
) {
    surface_frame(pal).inner_margin(14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(muted(pal, label).size(12.0));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(value).size(24.0).strong().monospace());
            if !caption.is_empty() {
                ui.label(RichText::new(caption).size(11.5).color(accent));
            }
        });
        if let Some(fraction) = progress {
            ui.add_space(8.0);
            progress_bar(ui, pal, fraction, accent, 5.0);
        }
    });
}

pub fn emblem(ui: &mut egui::Ui, pal: Palette) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8, pal.accent);
    let center = rect.center();
    painter.circle_stroke(center, 9.0, Stroke::new(1.5, pal.on_accent));
    painter.circle_stroke(center, 4.5, Stroke::new(1.2, pal.on_accent));
    painter.line_segment(
        [center, center + egui::vec2(6.5, -6.5)],
        Stroke::new(1.8, pal.on_accent),
    );
}
