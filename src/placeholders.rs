//! Подстановки в текстах шаблонов и автозамены.
//!
//! `%DATE%` заменяется текущей датой в формате из настроек (`date_format`),
//! `%TIME%` — временем (`time_format`), `%CLIPBOARD%` — текстом из буфера
//! обмена, `%SELECTION%` — выделенным текстом (передаётся в [`expand_with`];
//! без выделения подстановка пустая). `%%` даёт литеральный символ `%`.
//! Неизвестные `%...%` последовательности остаются без изменений.
//!
//! Формат можно задать прямо в шаблоне: `%DATE:%d.%m.%Y%`, `%TIME:%H:%M%`.
//! Закрывающий `%` ищется как первый `%`, за которым не следует латинская
//! буква (иначе `%d`, `%Y` и т.п. внутри формата обрывали бы последовательность).
//! Внутри формата `%` не экранируется: `%%` в `%DATE:...%` не работает.

use crate::config::Settings;
use crate::datetime;

pub const DATE_TOKEN: &str = "%DATE%";
pub const TIME_TOKEN: &str = "%TIME%";
pub const CLIPBOARD_TOKEN: &str = "%CLIPBOARD%";
pub const SELECTION_TOKEN: &str = "%SELECTION%";

/// Префиксы встроенного формата: `%DATE:<формат>%`, `%TIME:<формат>%`.
const DATE_INLINE_PREFIX: &str = "DATE:";
const TIME_INLINE_PREFIX: &str = "TIME:";

/// Разворачивает подстановки в тексте (без `%SELECTION%`).
pub fn expand(text: &str, settings: &Settings) -> String {
    expand_with(text, settings, None)
}

/// Разворачивает подстановки в тексте; `selection` подставляется в `%SELECTION%`.
pub fn expand_with(text: &str, settings: &Settings, selection: Option<&str>) -> String {
    if !text.contains('%') {
        return text.to_string();
    }

    let chars: Vec<char> = text.chars().collect();
    let mut result = String::with_capacity(text.len());
    let mut index = 0;

    while index < chars.len() {
        if chars[index] != '%' {
            result.push(chars[index]);
            index += 1;
            continue;
        }

        // %% — литеральный процент.
        if chars.get(index + 1) == Some(&'%') {
            result.push('%');
            index += 2;
            continue;
        }

        let tail: String = chars[index..].iter().collect();
        if let Some(token) = [DATE_TOKEN, TIME_TOKEN, CLIPBOARD_TOKEN, SELECTION_TOKEN]
            .into_iter()
            .find(|token| tail.starts_with(token))
        {
            result.push_str(&match token {
                SELECTION_TOKEN => selection.unwrap_or("").to_string(),
                _ => render_token(token, settings),
            });
            index += token.chars().count();
            continue;
        }

        // %DATE:<формат>% / %TIME:<формат>% — формат на месте.
        if let Some((rendered, next)) = parse_inline_datetime(&chars, index) {
            result.push_str(&rendered);
            index = next;
            continue;
        }

        result.push('%');
        index += 1;
    }

    result
}

/// Разбирает `%DATE:<формат>%` / `%TIME:<формат>%`, начиная с `%` на позиции
/// `index`. Возвращает готовый текст и позицию сразу за закрывающим `%`.
/// `None` — последовательность не разобрана (оставить как есть).
fn parse_inline_datetime(chars: &[char], index: usize) -> Option<(String, usize)> {
    for (prefix, token) in [(DATE_INLINE_PREFIX, DATE_TOKEN), (TIME_INLINE_PREFIX, TIME_TOKEN)] {
        let prefix_start = index + 1;
        let prefix_len = prefix.chars().count();
        if chars.len() < prefix_start + prefix_len {
            continue;
        }
        let prefix_matched = chars[prefix_start..prefix_start + prefix_len]
            .iter()
            .collect::<String>()
            .eq_ignore_ascii_case(prefix);
        if !prefix_matched {
            continue;
        }

        let fmt_start = prefix_start + prefix_len;
        // Закрывающий '%' — первый '%' без латинской буквы сразу после
        // (буква после '%' — это часть формата: %d, %m, %Y, %H, %M...).
        let mut scan = fmt_start;
        let mut closing = None;
        while scan < chars.len() {
            if chars[scan] == '%' {
                match chars.get(scan + 1) {
                    Some(&c) if c.is_ascii_alphabetic() => {}
                    _ => {
                        closing = Some(scan);
                        break;
                    }
                }
            }
            scan += 1;
        }
        // Запасной разбор: в `%DATE:%Y%year` последний '%' закрывает формат,
        // хотя после него идёт латинская буква. Условие: между началом
        // формата и ним нет других '%' — иначе `%DATE:%d.%m.%Y` без
        // закрывающего токена ошибочно «замкнулся» бы на последнем '%'
        // и остался бы в тексте (см. inline_format_without_closing_token_stays).
        if closing.is_none() {
            closing = (fmt_start + 1..chars.len())
                .rev()
                .find(|&pos| chars[pos] == '%')
                .filter(|&pos| !chars[fmt_start + 1..pos].contains(&'%'));
        }
        let Some(close) = closing else {
            continue;
        };

        let format: String = chars[fmt_start..close].iter().collect();
        if format.is_empty() {
            continue;
        }

        let now = chrono::Local::now();
        match datetime::render_datetime(&format, &now) {
            Ok(value) => return Some((value, close + 1)),
            Err(err) => {
                // Неверный формат не ломает вставку: последовательность
                // остаётся в тексте, причина уходит в журнал.
                log::warn!("{token} с форматом {format:?}: {err}");
                return None;
            }
        }
    }
    None
}

fn render_token(token: &str, settings: &Settings) -> String {
    let now = chrono::Local::now();
    match token {
        DATE_TOKEN => render_with_format(token, &settings.date_format, &now),
        TIME_TOKEN => render_with_format(token, &settings.time_format, &now),
        CLIPBOARD_TOKEN => clipboard_text(),
        _ => token.to_string(),
    }
}

fn render_with_format(token: &str, format: &str, now: &chrono::DateTime<chrono::Local>) -> String {
    match datetime::render_datetime(format, now) {
        Ok(value) => value,
        Err(err) => {
            // Неверный формат в настройках не должен ломать вставку:
            // токен остаётся в тексте как есть, а причина уходит в журнал.
            log::warn!("{token}: неверный формат {format:?}: {err}");
            token.to_string()
        }
    }
}

fn clipboard_text() -> String {
    match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text()) {
        Ok(text) => text,
        Err(err) => {
            log::debug!("{CLIPBOARD_TOKEN}: буфер обмена недоступен: {err}");
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings::default()
    }

    #[test]
    fn text_without_percent_is_unchanged() {
        let text = "обычный текст";
        assert_eq!(expand(text, &settings()), text);
    }

    #[test]
    fn date_and_time_are_expanded() {
        let settings = settings();
        let expanded = expand("От %DATE% %TIME%", &settings);
        assert!(!expanded.contains('%'), "{expanded}");
        // Форматы по умолчанию: %d.%m.%Y и %H:%M.
        assert_eq!(expanded.matches('.').count(), 2, "{expanded}");
        assert!(expanded.contains(':'), "{expanded}");
    }

    #[test]
    fn custom_formats_are_used() {
        let settings = Settings {
            date_format: "%Y".to_string(),
            time_format: "%H".to_string(),
            ..Settings::default()
        };
        let expanded = expand("%DATE% %TIME%", &settings);
        let parts: Vec<&str> = expanded.split(' ').collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].len(), 4, "{}", parts[0]);
        assert_eq!(parts[1].len(), 2, "{}", parts[1]);
    }

    #[test]
    fn double_percent_gives_literal_percent() {
        assert_eq!(expand("100%%", &settings()), "100%");
        assert_eq!(expand("%%DATE%%", &settings()), "%DATE%");
    }

    #[test]
    fn unknown_tokens_stay_unchanged() {
        assert_eq!(expand("%FOO% и %DATEX%", &settings()), "%FOO% и %DATEX%");
        assert_eq!(expand("50% выгода", &settings()), "50% выгода");
    }

    #[test]
    fn clipboard_token_never_panics() {
        // Буфер обмена может быть недоступен в срезах без сессии —
        // подстановка обязана вернуть текст (возможно, пустой).
        let expanded = expand("%CLIPBOARD%", &settings());
        assert!(!expanded.contains("%CLIPBOARD%"));
    }

    #[test]
    fn bad_format_keeps_token() {
        let settings = Settings {
            date_format: "%Q".to_string(),
            ..Settings::default()
        };
        assert_eq!(expand("%DATE%", &settings), "%DATE%");
    }

    #[test]
    fn inline_date_format_is_used() {
        let now = chrono::Local::now();
        let expected = now.format("%d.%m.%Y").to_string();
        assert_eq!(expand("%DATE:%d.%m.%Y%", &settings()), expected);
        // Формат на месте соседствует с обычными токенами.
        let expanded = expand("Год: %DATE:%Y%", &settings());
        assert!(expanded.starts_with(&format!("Год: {}", now.format("%Y"))), "{expanded}");
    }

    #[test]
    fn inline_time_format_is_used() {
        let expanded = expand("%TIME:%H:%M%", &settings());
        assert_eq!(expanded.len(), 5, "{expanded}");
        assert!(expanded.contains(':'), "{expanded}");
    }

    #[test]
    fn inline_format_without_closing_token_stays() {
        assert_eq!(expand("%DATE:%d.%m.%Y", &settings()), "%DATE:%d.%m.%Y");
        assert_eq!(expand("%TIME:%H", &settings()), "%TIME:%H");
        // Пустой формат — тоже как есть.
        assert_eq!(expand("%DATE:%", &settings()), "%DATE:%");
    }

    #[test]
    fn inline_format_closes_before_latinal_suffix() {
        // Запасной разбор: последний '%' закрывает формат, даже если после
        // него латинская буква, — если между ними нет других '%'.
        let expanded = expand("%DATE:%Y%year", &settings());
        assert!(expanded.ends_with("year"), "{expanded}");
        assert!(!expanded.contains('%'), "{expanded}");

        // Без запаса поведение прежнее: незакрытый формат остаётся как есть.
        assert_eq!(expand("%DATE:%d.%m.%Y", &settings()), "%DATE:%d.%m.%Y");
        assert_eq!(expand("%TIME:%H", &settings()), "%TIME:%H");
        // Несколько '%' в формате — запасной разбор не применяем.
        assert_eq!(expand("%TIME:%H:%M%year", &settings()), "%TIME:%H:%M%year");
    }

    #[test]
    fn bad_inline_format_keeps_sequence_and_logs() {
        assert_eq!(expand("%DATE:%Q%", &settings()), "%DATE:%Q%");
    }

    #[test]
    fn selection_token_expands_with_passed_text() {
        assert_eq!(
            expand_with("Копия: %SELECTION%", &settings(), Some("выделенный текст")),
            "Копия: выделенный текст"
        );
        // Без выделения токен становится пустой строкой.
        assert_eq!(expand("Копия: %SELECTION%", &settings()), "Копия: ");
    }

    #[test]
    fn selection_and_inline_formats_combine() {
        let combined = expand_with(
            "%DATE:%Y% — %SELECTION%",
            &settings(),
            Some("текст"),
        );
        let year = chrono::Local::now().format("%Y").to_string();
        assert_eq!(combined, format!("{year} — текст"));
    }
}