use std::fmt::Write as _;

use anyhow::{Result, anyhow};
use chrono::{DateTime, Datelike, Local, Weekday};

/// Пресет формата даты/времени для меню.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatPreset {
    pub format: &'static str,
    pub description: &'static str,
}

/// Поддерживаемые форматы. `%A`, `%a`, `%B` и `%b` выводятся на русском языке.
pub const FORMATS: &[FormatPreset] = &[
    FormatPreset { format: "%Y-%m-%d", description: "Год-Месяц-День — 2026-12-13" },
    FormatPreset { format: "%d.%m.%Y", description: "День.Месяц.Год — 13.12.2026" },
    FormatPreset { format: "%d.%m.%Y %H:%M", description: "День.Месяц.Год Час:Минута" },
    FormatPreset { format: "%d/%m/%Y %H:%M", description: "День/Месяц/Год Час:Минута" },
    FormatPreset { format: "%d.%m.%Y %H:%M:%S", description: "День.Месяц.Год Час:Минута:Секунда" },
    FormatPreset { format: "%Y-%m-%dT%H:%M:%S", description: "ISO 8601 без смещения" },
    FormatPreset { format: "%Y-%m-%dT%H:%M:%S%:z", description: "ISO 8601 со смещением пояса" },
    FormatPreset { format: "%H:%M:%S", description: "Только время" },
    FormatPreset { format: "%d %B %Y", description: "13 декабря 2026" },
    FormatPreset { format: "%d %B %Y, %A %H:%M", description: "Полный: 13 декабря 2026, Воскресенье 14:30" },
];

const WEEKDAYS: [&str; 7] = [
    "понедельник",
    "вторник",
    "среда",
    "четверг",
    "пятница",
    "суббота",
    "воскресенье",
];

const WEEKDAYS_SHORT: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];

const MONTHS: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

const MONTHS_SHORT: [&str; 12] = [
    "янв",
    "фев",
    "мар",
    "апр",
    "мая",
    "июн",
    "июл",
    "авг",
    "сен",
    "окт",
    "ноя",
    "дек",
];

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn weekday_index(weekday: Weekday) -> usize {
    // 0 — понедельник, 6 — воскресенье
    weekday.num_days_from_monday() as usize
}

fn russian_word(directive: char, dt: &DateTime<Local>) -> String {
    match directive {
        'A' => capitalize(WEEKDAYS[weekday_index(dt.weekday())]),
        'a' => WEEKDAYS_SHORT[weekday_index(dt.weekday())].to_string(),
        'B' => MONTHS[dt.month0() as usize].to_string(),
        'b' => MONTHS_SHORT[dt.month0() as usize].to_string(),
        _ => String::new(),
    }
}

/// Форматирует дату/время, подставляя русские названия дня недели и месяца
/// для директив `%A`, `%a`, `%B`, `%b`. Остальные директивы обрабатывает chrono.
///
/// Неверный формат возвращает ошибку: `DelayedFormat` при ошибке отдаёт
/// `fmt::Error`, а `to_string()` на этом месте паникует, поэтому используется
/// `write!` с обработкой ошибки.
pub fn render_datetime(format: &str, dt: &DateTime<Local>) -> Result<String> {
    if format.trim().is_empty() {
        return Err(anyhow!("пустой формат даты/времени"));
    }

    let chars: Vec<char> = format.chars().collect();
    let mut result = String::new();
    let mut segment = String::new();
    let mut index = 0;

    while index < chars.len() {
        if chars[index] == '%' && index + 1 < chars.len() {
            let directive = chars[index + 1];
            if matches!(directive, 'A' | 'a' | 'B' | 'b') {
                append_segment(&mut result, &segment, dt)?;
                segment.clear();
                result.push_str(&russian_word(directive, dt));
                index += 2;
                continue;
            }
        }
        segment.push(chars[index]);
        index += 1;
    }

    append_segment(&mut result, &segment, dt)?;
    Ok(result)
}

fn append_segment(result: &mut String, segment: &str, dt: &DateTime<Local>) -> Result<()> {
    if segment.is_empty() {
        return Ok(());
    }
    write!(result, "{}", dt.format(segment)).map_err(|_| {
        anyhow!(
            "некорректный формат даты/времени: {}",
            segment.trim()
        )
    })
}

/// Текущее время в заданном формате.
pub fn format_now(format: &str) -> Result<String> {
    render_datetime(format, &Local::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn fixed() -> DateTime<Local> {
        // 13 декабря 2026 — воскресенье
        Local
            .with_ymd_and_hms(2026, 12, 13, 14, 30, 5)
            .single()
            .expect("корректная дата")
    }

    #[test]
    fn renders_basic_formats() {
        let dt = fixed();
        assert_eq!(render_datetime("%Y-%m-%d", &dt).unwrap(), "2026-12-13");
        assert_eq!(render_datetime("%d.%m.%Y", &dt).unwrap(), "13.12.2026");
        assert_eq!(render_datetime("%d.%m.%Y %H:%M", &dt).unwrap(), "13.12.2026 14:30");
        assert_eq!(render_datetime("%d/%m/%Y %H:%M", &dt).unwrap(), "13/12/2026 14:30");
        assert_eq!(render_datetime("%H:%M:%S", &dt).unwrap(), "14:30:05");
    }

    #[test]
    fn renders_iso_8601() {
        let dt = fixed();
        assert_eq!(render_datetime("%Y-%m-%dT%H:%M:%S", &dt).unwrap(), "2026-12-13T14:30:05");
        let with_offset = render_datetime("%Y-%m-%dT%H:%M:%S%:z", &dt).unwrap();
        assert!(with_offset.starts_with("2026-12-13T14:30:05"), "{with_offset}");
        assert!(with_offset.contains('+') || with_offset.contains('-'), "{with_offset}");
    }

    #[test]
    fn renders_russian_month_and_weekday() {
        let dt = fixed();
        assert_eq!(render_datetime("%d %B %Y", &dt).unwrap(), "13 декабря 2026");
        assert_eq!(
            render_datetime("%d %B %Y, %A %H:%M", &dt).unwrap(),
            "13 декабря 2026, Воскресенье 14:30"
        );
        assert_eq!(render_datetime("%b %Y", &dt).unwrap(), "дек 2026");
        assert_eq!(render_datetime("%a", &dt).unwrap(), "вс");
    }

    #[test]
    fn rejects_empty_format() {
        assert!(render_datetime("", &fixed()).is_err());
        assert!(render_datetime("   ", &fixed()).is_err());
    }

    #[test]
    fn invalid_directive_returns_error_instead_of_panicking() {
        // chrono при неверной директиве отдаёт fmt::Error, а to_string()
        // на этом месте паникует. Проверяем, что ошибка возвращается корректно.
        assert!(render_datetime("%Q", &fixed()).is_err());
        assert!(render_datetime("%Q-not-a-format", &fixed()).is_err());
        assert!(render_datetime("%", &fixed()).is_err());
        assert!(render_datetime("%%%", &fixed()).is_err());
    }

    #[test]
    fn valid_formats_still_render_after_invalid_probe() {
        let dt = fixed();
        assert_eq!(render_datetime("%Y", &dt).unwrap(), "2026");
        assert_eq!(render_datetime("%%", &dt).unwrap(), "%");
    }

    #[test]
    fn all_presets_render() {
        let dt = fixed();
        for preset in FORMATS {
            let rendered = render_datetime(preset.format, &dt);
            assert!(rendered.is_ok(), "формат {:?} не отформатировался", preset.format);
            assert!(!rendered.unwrap().is_empty());
        }
    }

    #[test]
    fn required_formats_are_present() {
        for required in ["%Y-%m-%d", "%d.%m.%Y", "%d/%m/%Y %H:%M"] {
            assert!(
                FORMATS.iter().any(|p| p.format == required),
                "нет пресета {required}"
            );
        }
        assert!(FORMATS.iter().any(|p| p.format.contains("%A")));
        assert!(FORMATS.iter().any(|p| p.format.contains("%B")));
        assert!(FORMATS.iter().any(|p| p.format.contains("T%H:%M:%S")));
    }

    #[test]
    fn format_now_does_not_panic() {
        for preset in FORMATS {
            assert!(format_now(preset.format).is_ok());
        }
    }
}