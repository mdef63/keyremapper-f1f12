//! Подстановки в текстах шаблонов и автозамены.
//!
//! `%DATE%` заменяется текущей датой в формате из настроек (`date_format`),
//! `%TIME%` — временем (`time_format`), `%CLIPBOARD%` — текстом из буфера
//! обмена. `%%` даёт литеральный символ `%`. Неизвестные `%...%` последовательности
//! остаются без изменений.

use crate::config::Settings;
use crate::datetime;

pub const DATE_TOKEN: &str = "%DATE%";
pub const TIME_TOKEN: &str = "%TIME%";
pub const CLIPBOARD_TOKEN: &str = "%CLIPBOARD%";

/// Разворачивает подстановки в тексте.
pub fn expand(text: &str, settings: &Settings) -> String {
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
        if let Some(token) = [DATE_TOKEN, TIME_TOKEN, CLIPBOARD_TOKEN]
            .into_iter()
            .find(|token| tail.starts_with(token))
        {
            result.push_str(&render_token(token, settings));
            index += token.chars().count();
            continue;
        }

        result.push('%');
        index += 1;
    }

    result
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
}