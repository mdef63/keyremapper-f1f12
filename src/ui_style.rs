//! Визуальный каркас GUI: токены темы, карточки, чипы, кейкапы, кнопки.

use egui::{Color32, Response, Ui};

use crate::config::{KeyId, Remapping};

/// Фирменный акцентный цвет — совпадает со значком трея (#3B82F6).
pub const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);
/// Мягкий акцентный фон выделенной строки (светлая тема).
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(219, 234, 254);
/// Фиолетовая полоса кейкапа «спецсимвол».
pub const SYMBOL_STRIP: Color32 = Color32::from_rgb(139, 92, 246);
/// Зелёная полоса кейкапа «дата/время».
pub const DATETIME_STRIP: Color32 = Color32::from_rgb(34, 197, 94);
/// Оранжевая полоса кейкапа «последовательность».
pub const SEQUENCE_STRIP: Color32 = Color32::from_rgb(249, 115, 22);

/// Палитра и метрики стиля для конкретной темы.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    /// Акцент для полос/заливок/индикаторов (#3B82F6, как значок трея).
    pub accent: Color32,
    /// Фон главных кнопок (белый текст на нём ≥ 4.5:1).
    pub accent_fill: Color32,
    /// Акцентный текст: ссылки, цвет текста чипов, рамка фокуса (≥ 4.5:1).
    pub accent_text: Color32,
    /// Текст/символы на `accent_fill`.
    pub on_accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub info: Color32,
    /// Основной текст.
    pub text: Color32,
    /// Второстепенный текст (описания, подписи полей).
    pub text_secondary: Color32,
    /// Приглушённый текст (подсказки, «не назначена», статусы).
    pub text_muted: Color32,
    /// Фон боковых/верхних/центральной панелей.
    pub panel: Color32,
    /// Фон карточек и всплывающих окон.
    pub surface: Color32,
    /// Фон кнопок, плашек кейкапов, чипов.
    pub surface_alt: Color32,
    /// Фон кнопок/строк под курсором.
    pub surface_hover: Color32,
    /// Фон полей ввода.
    pub input_bg: Color32,
    /// Тонкие рамки карточек и разделителей.
    pub border: Color32,
    /// Рамки кнопок и полей ввода (≥ 3:1 к поверхности).
    pub control_border: Color32,
    /// Фон выделенных строк/пунктов списка.
    pub selection_bg: Color32,
    pub radius: f32,
    pub spacing: f32,
}

pub fn tokens(dark: bool) -> Tokens {
    if dark {
        Tokens {
            accent: ACCENT,
            accent_fill: Color32::from_rgb(0x25, 0x63, 0xEB),
            accent_text: Color32::from_rgb(0x93, 0xC5, 0xFD),
            on_accent: Color32::WHITE,
            success: Color32::from_rgb(0x4A, 0xDE, 0x80),
            warning: Color32::from_rgb(0xFB, 0xBF, 0x24),
            error: Color32::from_rgb(0xF8, 0x71, 0x71),
            info: Color32::from_rgb(0x60, 0xA5, 0xFA),
            text: Color32::from_rgb(0xE5, 0xE7, 0xEB),
            text_secondary: Color32::from_rgb(0xC3, 0xC8, 0xD0),
            text_muted: Color32::from_rgb(0x9A, 0xA1, 0xAC),
            panel: Color32::from_rgb(0x14, 0x16, 0x1A),
            surface: Color32::from_rgb(0x1C, 0x1F, 0x24),
            surface_alt: Color32::from_rgb(0x26, 0x2B, 0x33),
            surface_hover: Color32::from_rgb(0x2A, 0x30, 0x3A),
            input_bg: Color32::from_rgb(0x0F, 0x12, 0x16),
            border: Color32::from_rgb(0x34, 0x3B, 0x45),
            control_border: Color32::from_rgb(0x6B, 0x76, 0x88),
            selection_bg: Color32::from_rgb(0x1E, 0x3A, 0x5F),
            radius: 12.0,
            spacing: 10.0,
        }
    } else {
        Tokens {
            accent: ACCENT,
            accent_fill: Color32::from_rgb(0x25, 0x63, 0xEB),
            accent_text: Color32::from_rgb(0x1D, 0x4E, 0xD8),
            on_accent: Color32::WHITE,
            success: Color32::from_rgb(0x15, 0x80, 0x3D),
            warning: Color32::from_rgb(0xB4, 0x53, 0x09),
            error: Color32::from_rgb(0xB9, 0x1C, 0x1C),
            info: Color32::from_rgb(0x1D, 0x4E, 0xD8),
            text: Color32::from_rgb(0x11, 0x18, 0x27),
            text_secondary: Color32::from_rgb(0x37, 0x41, 0x51),
            text_muted: Color32::from_rgb(0x4B, 0x55, 0x63),
            panel: Color32::from_rgb(0xF3, 0xF4, 0xF6),
            surface: Color32::WHITE,
            surface_alt: Color32::from_rgb(0xEE, 0xF2, 0xF7),
            surface_hover: Color32::from_rgb(0xE2, 0xE8, 0xF0),
            input_bg: Color32::WHITE,
            border: Color32::from_rgb(0xD7, 0xDC, 0xE3),
            control_border: Color32::from_rgb(0x8A, 0x93, 0xA0),
            selection_bg: ACCENT_SOFT,
            radius: 12.0,
            spacing: 10.0,
        }
    }
}

/// Имя дополнительного семейства «полужирного» шрифта.
/// Регистрируется всегда: при отсутствии системного файла совпадает
/// с обычным пропорциональным семейством.
pub const SEMIBOLD_FAMILY: &str = "semibold";

/// Полужирный FontId для заголовков секций и главных кнопок.
pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(SEMIBOLD_FAMILY.into()))
}

/// Каталог системных шрифтов Windows (None на других ОС).
fn windows_fonts_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        let windir = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot"))?;
        Some(std::path::PathBuf::from(windir).join("Fonts"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Собирает FontDefinitions: системные шрифты (если есть) ставятся первыми
/// в Proportional/Monospace, встроенные шрифты egui остаются fallback'ом.
/// Семейство `semibold` регистрируется всегда.
pub fn build_fonts(dir: Option<&std::path::Path>) -> egui::FontDefinitions {
    use egui::{FontData, FontDefinitions, FontFamily};

    let mut fonts = FontDefinitions::default();
    if let Some(dir) = dir {
        let read = |file: &str| std::fs::read(dir.join(file)).ok();

        if let Some(bytes) = read("segoeui.ttf") {
            fonts
                .font_data
                .insert("segoe_ui".into(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe_ui".into());
        }
        if let Some(bytes) = read("seguisb.ttf").or_else(|| read("segoeuib.ttf")) {
            fonts
                .font_data
                .insert("segoe_ui_semibold".into(), FontData::from_owned(bytes));
        }
        if let Some(bytes) = read("consola.ttf") {
            fonts
                .font_data
                .insert("consolas".into(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "consolas".into());
        }
    }

    // Полужирное семейство: сначала semibold-файл (если загружен), затем
    // вся цепочка пропорционального семейства как fallback.
    let mut semibold_chain: Vec<String> = Vec::new();
    if fonts.font_data.contains_key("segoe_ui_semibold") {
        semibold_chain.push("segoe_ui_semibold".to_string());
    }
    semibold_chain.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default(),
    );
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD_FAMILY.into()), semibold_chain);

    fonts
}

/// Устанавливает шрифты один раз на данный egui::Context.
pub fn install_fonts(ctx: &egui::Context) {
    let id = egui::Id::new("keyremapper_fonts_installed");
    let already = ctx.data_mut(|data| {
        let done = data.get_temp::<bool>(id).unwrap_or(false);
        if !done {
            data.insert_temp(id, true);
        }
        done
    });
    if already {
        return;
    }
    ctx.set_fonts(build_fonts(windows_fonts_dir().as_deref()));
}

/// Применяет тему: фирменные visuals, шрифты и типографику style.
/// Используется при старте, при смене темы в GUI и после импорта конфига.
pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    install_fonts(ctx); // шрифты ставятся один раз на Context (см. R3)
    ctx.set_visuals(styled_visuals(dark));
    ctx.style_mut(|style| {
        use egui::{FontFamily, FontId, TextStyle};
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.interact_size.y = 24.0;
        style.text_styles = [
            (TextStyle::Small, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.5, FontFamily::Proportional)),
            (
                TextStyle::Heading,
                FontId::new(20.0, FontFamily::Name(SEMIBOLD_FAMILY.into())),
            ),
            (TextStyle::Monospace, FontId::new(13.5, FontFamily::Monospace)),
        ]
        .into();
    });
}

/// Единый визуальный стиль окна: поверхности, границы, текст, состояния виджетов.
pub fn styled_visuals(dark: bool) -> egui::Visuals {
    let t = tokens(dark);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.override_text_color = Some(t.text);
    visuals.panel_fill = t.panel;
    visuals.window_fill = t.surface;
    visuals.window_stroke = egui::Stroke::new(1.0_f32, t.border);
    visuals.extreme_bg_color = t.input_bg;
    visuals.faint_bg_color = t.surface_alt;
    visuals.code_bg_color = t.surface_alt;
    visuals.window_rounding = egui::Rounding::same(10.0);
    visuals.menu_rounding = egui::Rounding::same(8.0);
    visuals.hyperlink_color = t.accent_text;
    visuals.warn_fg_color = t.warning;
    visuals.error_fg_color = t.error;
    visuals.selection.bg_fill = t.selection_bg;
    // В egui 0.27 цвет selection.stroke используется как цвет текста
    // выбранного пункта selectable_value/SelectableLabel — NONE делать нельзя.
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, t.text);

    // Некликабельные элементы: фон/рамка карточек (Frame::group).
    let noninteractive = &mut visuals.widgets.noninteractive;
    noninteractive.bg_fill = t.surface;
    noninteractive.weak_bg_fill = t.surface;
    noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, t.border);
    noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, t.text);
    noninteractive.rounding = egui::Rounding::same(6.0);

    // Обычные кнопки и неактивные поля ввода.
    let inactive = &mut visuals.widgets.inactive;
    inactive.bg_fill = t.surface_alt;
    inactive.weak_bg_fill = t.surface_alt;
    inactive.bg_stroke = egui::Stroke::new(1.0_f32, t.control_border);
    inactive.fg_stroke = egui::Stroke::new(1.0_f32, t.text);
    inactive.rounding = egui::Rounding::same(8.0);

    // Наведение.
    let hovered = &mut visuals.widgets.hovered;
    hovered.bg_fill = t.surface_hover;
    hovered.weak_bg_fill = t.surface_hover;
    hovered.bg_stroke = egui::Stroke::new(1.0_f32, t.accent_text);
    hovered.fg_stroke = egui::Stroke::new(1.0_f32, t.text);
    hovered.rounding = egui::Rounding::same(8.0);
    hovered.expansion = 0.0;

    // Нажатие/фокус: акцентная рамка.
    let active = &mut visuals.widgets.active;
    active.bg_fill = t.selection_bg;
    active.weak_bg_fill = t.selection_bg;
    active.bg_stroke = egui::Stroke::new(1.5_f32, t.accent_fill);
    active.fg_stroke = egui::Stroke::new(1.0_f32, t.text);
    active.rounding = egui::Rounding::same(8.0);
    active.expansion = 0.0;

    // Раскрытые списки/меню.
    let open = &mut visuals.widgets.open;
    open.bg_fill = t.surface_alt;
    open.weak_bg_fill = t.surface_alt;
    open.bg_stroke = egui::Stroke::new(1.0_f32, t.control_border);
    open.fg_stroke = egui::Stroke::new(1.0_f32, t.text);
    open.rounding = egui::Rounding::same(8.0);

    visuals
}

/// Второстепенный (приглушённый) текст обычного кегля.
pub fn muted(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = tokens(ui.visuals().dark_mode).text_muted;
    ui.label(egui::RichText::new(text).color(color))
}

/// Мелкая подпись-подсказка (12.5 px) приглушённым цветом.
pub fn hint(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = tokens(ui.visuals().dark_mode).text_muted;
    ui.label(egui::RichText::new(text).size(12.5).color(color))
}

/// Текст ошибки (цвет `error` текущей темы).
pub fn error_label(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = tokens(ui.visuals().dark_mode).error;
    ui.label(egui::RichText::new(text).color(color))
}

/// Текст предупреждения (цвет `warning` текущей темы).
pub fn warning_label(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = tokens(ui.visuals().dark_mode).warning;
    ui.label(egui::RichText::new(text).color(color))
}

/// Текст успеха (цвет `success` текущей темы).
pub fn success_label(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = tokens(ui.visuals().dark_mode).success;
    ui.label(egui::RichText::new(text).color(color))
}

/// Информационная подсказка/пример (цвет `info` текущей темы).
pub fn info_label(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = tokens(ui.visuals().dark_mode).info;
    ui.label(egui::RichText::new(text).color(color))
}

/// Кнопка главного действия: залитая акцентным цветом.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let t = tokens(ui.visuals().dark_mode);
    let button = egui::Button::new(
        egui::RichText::new(text)
            .font(semibold(14.5))
            .color(t.on_accent),
    )
    .fill(t.accent_fill);
    ui.add(button)
}

/// Короткая подпись действия для списка клавиш.
pub fn remapping_badge(remapping: &Remapping) -> String {
    match remapping {
        Remapping::Text { value } => {
            let first_line = value
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("");
            let mut badge: String = first_line.chars().take(12).collect();
            if first_line.chars().count() > 12 {
                badge.push('…');
            }
            if badge.is_empty() {
                "текст".to_string()
            } else {
                badge
            }
        }
        Remapping::SpecialChar { value, .. } => value.clone(),
        Remapping::DateTime { .. } => "дата/время".to_string(),
        Remapping::Sequence { steps } => plural_steps(steps.len()),
        Remapping::Hotkey { modifiers, key } => {
            let label = crate::config::hotkey_label(modifiers, *key);
            let mut badge: String = label.chars().take(16).collect();
            if label.chars().count() > 16 {
                badge.push('…');
            }
            badge
        }
    }
}

/// Русская форма множественного числа для шагов последовательности.
pub fn plural_steps(n: usize) -> String {
    let mod100 = n % 100;
    let mod10 = n % 10;
    let form = if (11..=14).contains(&mod100) {
        "шагов"
    } else if mod10 == 1 {
        "шаг"
    } else if (2..=4).contains(&mod10) {
        "шага"
    } else {
        "шагов"
    };
    format!("{n} {form}")
}

/// Карточка: скруглённая секция с внутренними отступами.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let style = ui.style().clone();
    let t = tokens(ui.visuals().dark_mode);
    egui::Frame::group(&style)
        .fill(t.surface)
        .inner_margin(egui::Margin::same(16.0))
        .rounding(egui::Rounding::same(12.0))
        .show(ui, add)
        .inner
}

/// Заголовок секции: слева название, справа — действия.
pub fn section_header(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui)) {
    let color = tokens(ui.visuals().dark_mode).text;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(title)
                .font(semibold(16.0))
                .color(color),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

/// Чип: маленькая рамочная метка (например, шаг последовательности).
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let button = egui::Button::new(egui::RichText::new(text).color(color).size(12.5))
        .fill(Color32::TRANSPARENT)
        .stroke(egui::Stroke::new(1.0_f32, color));
    ui.add(button)
}

/// Цветная полоса слева от кейкапа: по типу действия.
pub fn action_strip_color(remapping: Option<&Remapping>) -> Color32 {
    match remapping {
        Some(Remapping::Text { .. }) => ACCENT,
        Some(Remapping::SpecialChar { .. }) => SYMBOL_STRIP,
        Some(Remapping::DateTime { .. }) => DATETIME_STRIP,
        Some(Remapping::Sequence { .. }) => SEQUENCE_STRIP,
        Some(Remapping::Hotkey { .. }) => ACCENT,
        None => Color32::TRANSPARENT,
    }
}

/// Кейкап в списке клавиш: скруглённая плашка «F5», цветная полоса
/// по типу действия и бейдж описания справа.
pub fn keycap(
    ui: &mut Ui,
    key: KeyId,
    remapping: Option<&Remapping>,
    selected: bool,
) -> Response {
    let dark = ui.visuals().dark_mode;
    let tokens = tokens(dark);
    let width = ui.available_width().clamp(160.0, 240.0);
    let (rect, response) =
        ui.allocate_at_least(egui::vec2(width, 36.0), egui::Sense::click());

    let fill = if selected {
        if dark {
            Color32::from_rgba_unmultiplied(
                tokens.accent.r(),
                tokens.accent.g(),
                tokens.accent.b(),
                64,
            )
        } else {
            ACCENT_SOFT
        }
    } else if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        egui::Stroke::new(1.0_f32, ACCENT)
    } else {
        egui::Stroke::NONE
    };
    ui.painter().rect(rect, 8.0, fill, stroke);

    let strip = action_strip_color(remapping);
    if strip != Color32::TRANSPARENT {
        let strip_rect =
            egui::Rect::from_min_size(rect.min, egui::vec2(4.0, rect.height()));
        ui.painter().rect_filled(strip_rect, 2.0, strip);
    }

    // Плашка «F5»: моноширинный шрифт по центру.
    let cap_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 32.0, rect.center().y),
        egui::vec2(44.0, 32.0),
    );
    ui.painter()
        .rect(cap_rect, 6.0, tokens.surface_alt, egui::Stroke::NONE);
    ui.painter().text(
        cap_rect.center(),
        egui::Align2::CENTER_CENTER,
        format!("{key}"),
        egui::FontId::monospace(14.0),
        tokens.text,
    );

    // Бейдж действия справа от плашки.
    let badge = match remapping {
        Some(remapping) => {
            let mut text = remapping_badge(remapping);
            if text.chars().count() > 18 {
                text = format!("{}…", text.chars().take(18).collect::<String>());
            }
            text
        }
        None => "не назначена".to_string(),
    };
    let badge_color = if remapping.is_some() {
        tokens.text_secondary
    } else {
        tokens.text_muted
    };
    ui.painter().text(
        egui::pos2(rect.left() + 64.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        badge,
        egui::FontId::proportional(12.5),
        badge_color,
    );

    response.on_hover_text(match remapping {
        Some(remapping) => remapping.describe(),
        None => format!("{key}: клавиша работает как обычно"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Step;
    use crate::config::StepKey;

    #[test]
    fn badges_describe_remappings() {
        let special = Remapping::SpecialChar {
            value: "₽".to_string(),
            label: None,
        };
        assert_eq!(remapping_badge(&special), "₽");
        let datetime = Remapping::DateTime {
            format: "%d.%m.%Y".to_string(),
        };
        assert_eq!(remapping_badge(&datetime), "дата/время");

        let long_text = Remapping::Text {
            value: "  \nочень длинная первая строка\nвторая".to_string(),
        };
        assert_eq!(remapping_badge(&long_text), "очень длинна…");

        let sequence = Remapping::Sequence {
            steps: vec![Step::Key { key: StepKey::Tab }, Step::Key { key: StepKey::Enter }],
        };
        assert_eq!(remapping_badge(&sequence), "2 шага");
    }

    #[test]
    fn plural_steps_uses_russian_forms() {
        assert_eq!(plural_steps(1), "1 шаг");
        assert_eq!(plural_steps(2), "2 шага");
        assert_eq!(plural_steps(5), "5 шагов");
        assert_eq!(plural_steps(11), "11 шагов");
        assert_eq!(plural_steps(21), "21 шаг");
        assert_eq!(plural_steps(111), "111 шагов");
    }

    #[test]
    fn styled_visuals_apply_accent_and_rounding() {
        let light = styled_visuals(false);
        assert_eq!(light.selection.bg_fill, ACCENT_SOFT);
        assert_eq!(light.hyperlink_color, tokens(false).accent_text);
        assert_eq!(light.window_rounding, egui::Rounding::same(10.0));

        let dark = styled_visuals(true);
        assert_ne!(dark.selection.bg_fill, ACCENT_SOFT);
        assert_eq!(dark.hyperlink_color, tokens(true).accent_text);

        // Кастомный стиль действительно отличается от дефолтного.
        assert_ne!(
            styled_visuals(true).window_rounding,
            egui::Visuals::dark().window_rounding
        );
        assert_ne!(
            styled_visuals(false).window_rounding,
            egui::Visuals::light().window_rounding
        );
    }

    #[test]
    fn action_strip_color_follows_remapping_type() {
        let text = Remapping::Text { value: "x".to_string() };
        assert_eq!(action_strip_color(Some(&text)), ACCENT);
        let special = Remapping::SpecialChar { value: "₽".to_string(), label: None };
        assert_eq!(action_strip_color(Some(&special)), SYMBOL_STRIP);
        let datetime = Remapping::DateTime { format: "%Y".to_string() };
        assert_eq!(action_strip_color(Some(&datetime)), DATETIME_STRIP);
        let sequence = Remapping::Sequence { steps: vec![] };
        assert_eq!(action_strip_color(Some(&sequence)), SEQUENCE_STRIP);
        assert_eq!(action_strip_color(None), Color32::TRANSPARENT);
    }

    #[test]
    fn tokens_differ_between_themes() {
        let light = tokens(false);
        let dark = tokens(true);
        assert_ne!(light.surface, dark.surface);
        assert_ne!(light.surface_alt, dark.surface_alt);
        assert_ne!(light.text_muted, dark.text_muted);
        assert_eq!(light.accent, dark.accent);
        assert_eq!(light.radius, 12.0);
    }

    /// Относительная яркость по WCAG 2.x.
    fn relative_luminance(color: Color32) -> f32 {
        fn channel(v: u8) -> f32 {
            let c = v as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    /// Контраст по WCAG 2.x (1..21).
    fn contrast(a: Color32, b: Color32) -> f32 {
        let (la, lb) = (relative_luminance(a), relative_luminance(b));
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn text_tokens_meet_contrast_on_both_themes() {
        for &dark in &[false, true] {
            let t = tokens(dark);
            let theme = if dark { "тёмная" } else { "светлая" };

            // Текстовые токены на поверхности карточки/окна — не менее 4.5:1.
            let text_tokens = [
                ("text", t.text),
                ("text_secondary", t.text_secondary),
                ("text_muted", t.text_muted),
                ("info", t.info),
                ("success", t.success),
                ("warning", t.warning),
                ("error", t.error),
                ("accent_text", t.accent_text),
            ];
            for (name, color) in text_tokens {
                let c = contrast(color, t.surface);
                assert!(
                    c >= 4.5,
                    "{theme} тема: {name} на surface контраст {c:.2} < 4.5"
                );
            }

            // Текстовые токены на альтернативной поверхности и под курсором.
            for (name, color) in [
                ("text", t.text),
                ("text_secondary", t.text_secondary),
                ("text_muted", t.text_muted),
            ] {
                let on_alt = contrast(color, t.surface_alt);
                assert!(
                    on_alt >= 4.5,
                    "{theme} тема: {name} на surface_alt контраст {on_alt:.2} < 4.5"
                );
                let on_hover = contrast(color, t.surface_hover);
                assert!(
                    on_hover >= 4.5,
                    "{theme} тема: {name} на surface_hover контраст {on_hover:.2} < 4.5"
                );
            }

            // Текст на акцентной кнопке.
            let on_accent = contrast(t.on_accent, t.accent_fill);
            assert!(
                on_accent >= 4.5,
                "{theme} тема: on_accent на accent_fill контраст {on_accent:.2} < 4.5"
            );

            // Текст на фоне выделения.
            let on_selection = contrast(t.text, t.selection_bg);
            assert!(
                on_selection >= 4.5,
                "{theme} тема: text на selection_bg контраст {on_selection:.2} < 4.5"
            );

            // Рамки контролов — не менее 3:1 к поверхности и к фону ввода.
            let border_surface = contrast(t.control_border, t.surface);
            assert!(
                border_surface >= 3.0,
                "{theme} тема: control_border на surface контраст {border_surface:.2} < 3.0"
            );
            let border_input = contrast(t.control_border, t.input_bg);
            assert!(
                border_input >= 3.0,
                "{theme} тема: control_border на input_bg контраст {border_input:.2} < 3.0"
            );
        }
    }

    #[test]
    fn selection_stroke_is_readable_text_color() {
        // Регрессия невидимого выбранного пункта: stroke выделения — цвет текста.
        assert_eq!(
            styled_visuals(false).selection.stroke.color,
            tokens(false).text
        );
        assert_eq!(
            styled_visuals(true).selection.stroke.color,
            tokens(true).text
        );
    }

    #[test]
    fn styled_visuals_use_theme_tokens() {
        for &dark in &[false, true] {
            let t = tokens(dark);
            let v = styled_visuals(dark);
            assert_eq!(v.override_text_color, Some(t.text));
            assert_eq!(v.panel_fill, t.panel);
            assert_eq!(v.window_fill, t.surface);
            assert_eq!(v.extreme_bg_color, t.input_bg);
            assert_eq!(v.hyperlink_color, t.accent_text);
            assert_eq!(v.widgets.noninteractive.bg_fill, t.surface);
            assert_eq!(v.widgets.noninteractive.bg_stroke.color, t.border);
            assert_eq!(v.widgets.inactive.weak_bg_fill, t.surface_alt);
            assert_eq!(v.widgets.inactive.bg_stroke.color, t.control_border);
            assert_eq!(v.widgets.hovered.weak_bg_fill, t.surface_hover);
            assert_eq!(v.widgets.active.bg_stroke.color, t.accent_fill);
        }
    }

    #[test]
    fn fonts_semibold_family_always_registered() {
        use egui::FontFamily;

        let fonts = build_fonts(None);
        let semibold = fonts
            .families
            .get(&FontFamily::Name(SEMIBOLD_FAMILY.into()))
            .expect("семейство semibold должно регистрироваться всегда");
        assert!(
            !semibold.is_empty(),
            "цепочка semibold не должна быть пустой"
        );
        let proportional = fonts
            .families
            .get(&FontFamily::Proportional)
            .expect("пропорциональное семейство должно присутствовать");
        assert_eq!(semibold, proportional);

        // Несуществующий каталог не паникует и даёт то же семейство.
        let fonts2 = build_fonts(Some(std::path::Path::new("несуществующий-каталог")));
        assert!(
            fonts2
                .families
                .contains_key(&FontFamily::Name(SEMIBOLD_FAMILY.into()))
        );
    }

    #[test]
    fn fonts_put_system_files_first() {
        use egui::FontFamily;

        let dir = std::env::temp_dir().join(format!("kr-fonts-first-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("segoeui.ttf"), b"dummy-font").unwrap();
        std::fs::write(dir.join("seguisb.ttf"), b"dummy-font").unwrap();
        std::fs::write(dir.join("consola.ttf"), b"dummy-font").unwrap();

        let fonts = build_fonts(Some(&dir));

        let proportional = fonts.families.get(&FontFamily::Proportional).unwrap();
        assert_eq!(proportional[0], "segoe_ui");
        let monospace = fonts.families.get(&FontFamily::Monospace).unwrap();
        assert_eq!(monospace[0], "consolas");
        let semibold = fonts
            .families
            .get(&FontFamily::Name(SEMIBOLD_FAMILY.into()))
            .unwrap();
        assert_eq!(semibold[0], "segoe_ui_semibold");

        assert!(fonts.font_data.contains_key("segoe_ui"));
        assert!(fonts.font_data.contains_key("segoe_ui_semibold"));
        assert!(fonts.font_data.contains_key("consolas"));

        assert!(
            proportional.len() >= 4,
            "встроенные fallback'и должны сохраняться после системного шрифта: {}",
            proportional.len()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fonts_without_semibold_file_fall_back() {
        use egui::FontFamily;

        let dir = std::env::temp_dir().join(format!("kr-fonts-fallback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("segoeui.ttf"), b"dummy-font").unwrap();
        // seguisb.ttf/segoeuib.ttf намеренно отсутствуют.

        let fonts = build_fonts(Some(&dir));
        let semibold = fonts
            .families
            .get(&FontFamily::Name(SEMIBOLD_FAMILY.into()))
            .unwrap();
        assert!(!semibold.is_empty(), "цепочка semibold не должна быть пустой");
        assert_eq!(semibold[0], "segoe_ui");

        let _ = std::fs::remove_dir_all(&dir);
    }
}