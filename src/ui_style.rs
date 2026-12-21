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
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub text_muted: Color32,
    pub radius: f32,
    pub spacing: f32,
}

pub fn tokens(dark: bool) -> Tokens {
    Tokens {
        accent: ACCENT,
        success: Color32::from_rgb(34, 197, 94),
        warning: Color32::from_rgb(245, 158, 11),
        error: Color32::from_rgb(220, 38, 38),
        surface: if dark {
            Color32::from_rgb(32, 32, 36)
        } else {
            Color32::WHITE
        },
        surface_alt: if dark {
            Color32::from_rgb(45, 45, 52)
        } else {
            Color32::from_rgb(241, 243, 245)
        },
        text_muted: if dark {
            Color32::GRAY
        } else {
            Color32::from_rgb(107, 114, 128)
        },
        radius: 12.0,
        spacing: 10.0,
    }
}

/// Применяет тему: фирменные visuals и интервалы style.
/// Используется при старте, при смене темы в GUI и после импорта конфига.
pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    ctx.set_visuals(styled_visuals(dark));
    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    });
}

/// Единый визуальный стиль окна: скругления, акцентный цвет, интервалы.
pub fn styled_visuals(dark: bool) -> egui::Visuals {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.window_rounding = egui::Rounding::same(10.0);
    visuals.menu_rounding = egui::Rounding::same(8.0);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);
    visuals.widgets.active.rounding = egui::Rounding::same(8.0);
    visuals.selection.stroke = egui::Stroke::NONE;
    if !dark {
        // Выделенные строки списков — мягкий акцент (тёмный текст читаем).
        visuals.selection.bg_fill = ACCENT_SOFT;
    }
    visuals.hyperlink_color = ACCENT;
    visuals
}

/// Кнопка главного действия: залитая акцентным цветом.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let button = egui::Button::new(egui::RichText::new(text)
        .color(Color32::WHITE)
        .strong())
    .fill(ACCENT);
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
    egui::Frame::group(&style)
        .inner_margin(egui::Margin::same(16.0))
        .rounding(egui::Rounding::same(12.0))
        .show(ui, add)
        .inner
}

/// Заголовок секции: слева название, справа — действия.
pub fn section_header(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(16.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

/// Чип: маленькая рамочная метка (например, шаг последовательности).
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let button = egui::Button::new(egui::RichText::new(text).color(color).size(12.0))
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
        ui.visuals().strong_text_color(),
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
        tokens.text_muted
    } else {
        Color32::GRAY
    };
    ui.painter().text(
        egui::pos2(rect.left() + 64.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        badge,
        egui::FontId::proportional(12.0),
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
        assert_eq!(light.hyperlink_color, ACCENT);
        assert_eq!(light.window_rounding, egui::Rounding::same(10.0));

        let dark = styled_visuals(true);
        assert_ne!(dark.selection.bg_fill, ACCENT_SOFT);
        assert_eq!(dark.hyperlink_color, ACCENT);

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
}