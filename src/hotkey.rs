//! Разбор горячей клавиши переключения перехвата (`Ctrl+Shift+F12`).
//!
//! Модуль чистый: без Win32 и без ввода-вывода. `parse_hotkey` разбирает
//! строку из конфига в [`HotkeySpec`], таблицы виртуальных кодов
//! ([`Modifier::vk`], [`HotkeyKey::vk`] в `config.rs`) используются хуком
//! клавиатуры для проверки нажатия.

use anyhow::{Result, anyhow};

use crate::config::{HotkeyKey, Modifier};

/// Значение `settings.toggle_hotkey` по умолчанию.
pub const DEFAULT_TOGGLE_HOTKEY: &str = "Ctrl+Shift+F12";

/// Разобранная горячая клавиша: модификаторы + одна клавиша.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeySpec {
    pub modifiers: Vec<Modifier>,
    pub key: HotkeyKey,
}

impl HotkeySpec {
    /// Метка вида `Ctrl+Shift+F12` — для подсказок в GUI.
    pub fn label(&self) -> String {
        crate::config::hotkey_label(&self.modifiers, self.key)
    }

    /// Виртуальные коды модификаторов (Windows) — для проверки в хуке.
    pub fn modifier_vks(&self) -> Vec<u32> {
        self.modifiers.iter().map(|m| m.vk()).collect()
    }
}

/// Разбирает строку вида `Ctrl+Shift+F12` (регистр и пробелы вокруг
/// частей не важны, разделитель — `+`).
pub fn parse_hotkey(input: &str) -> Result<HotkeySpec> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("горячая клавиша не может быть пустой"));
    }

    let mut modifiers: Vec<Modifier> = Vec::new();
    let mut key: Option<HotkeyKey> = None;

    for part in trimmed.split('+') {
        let part = part.trim();
        if part.is_empty() {
            return Err(anyhow!(
                "в комбинации {input:?} есть пустая часть между знаками «+»"
            ));
        }
        let lower = part.to_ascii_lowercase();
        if let Some(modifier) = modifier_from_name(&lower) {
            if modifiers.contains(&modifier) {
                return Err(anyhow!(
                    "повторяющийся модификатор: {}",
                    modifier.title()
                ));
            }
            if modifiers.len() >= 3 {
                return Err(anyhow!("модификаторов больше трёх (максимум 3)"));
            }
            modifiers.push(modifier);
            continue;
        }
        if let Some(parsed_key) = key_from_name(&lower) {
            if key.is_some() {
                return Err(anyhow!(
                    "в комбинации {input:?} может быть только одна клавиша"
                ));
            }
            key = Some(parsed_key);
            continue;
        }
        return Err(anyhow!("неизвестная клавиша или модификатор: {part:?}"));
    }

    let Some(key) = key else {
        return Err(anyhow!(
            "в комбинации {input:?} не указана клавиша (пример: Ctrl+Shift+F12)"
        ));
    };
    Ok(HotkeySpec { modifiers, key })
}

fn modifier_from_name(name: &str) -> Option<Modifier> {
    match name {
        "ctrl" | "control" => Some(Modifier::Ctrl),
        "shift" => Some(Modifier::Shift),
        "alt" => Some(Modifier::Alt),
        "win" | "windows" | "super" => Some(Modifier::Win),
        _ => None,
    }
}

fn key_from_name(name: &str) -> Option<HotkeyKey> {
    match name {
        "tab" => Some(HotkeyKey::Tab),
        "enter" | "return" => Some(HotkeyKey::Enter),
        "esc" | "escape" => Some(HotkeyKey::Escape),
        "backspace" => Some(HotkeyKey::Backspace),
        "del" | "delete" => Some(HotkeyKey::Delete),
        "space" => Some(HotkeyKey::Space),
        "left" => Some(HotkeyKey::Left),
        "right" => Some(HotkeyKey::Right),
        "up" => Some(HotkeyKey::Up),
        "down" => Some(HotkeyKey::Down),
        "home" => Some(HotkeyKey::Home),
        "end" => Some(HotkeyKey::End),
        "pageup" | "page_up" => Some(HotkeyKey::PageUp),
        "pagedown" | "page_down" => Some(HotkeyKey::PageDown),
        "f1" => Some(HotkeyKey::F1),
        "f2" => Some(HotkeyKey::F2),
        "f3" => Some(HotkeyKey::F3),
        "f4" => Some(HotkeyKey::F4),
        "f5" => Some(HotkeyKey::F5),
        "f6" => Some(HotkeyKey::F6),
        "f7" => Some(HotkeyKey::F7),
        "f8" => Some(HotkeyKey::F8),
        "f9" => Some(HotkeyKey::F9),
        "f10" => Some(HotkeyKey::F10),
        "f11" => Some(HotkeyKey::F11),
        "f12" => Some(HotkeyKey::F12),
        other => {
            if let Some(ch) = other.chars().next().filter(|_| other.chars().count() == 1) {
                return HotkeyKey::ALL
                    .iter()
                    .copied()
                    .find(|key| key.title().eq_ignore_ascii_case(&ch.to_string()));
            }
            // Цифры: «0»..«9» и «digit0»..«digit9».
            if let Some(digit) = other.strip_prefix("digit").and_then(|d| d.chars().next()) {
                if digit.is_ascii_digit() {
                    return HotkeyKey::ALL
                        .iter()
                        .copied()
                        .find(|key| key.title() == digit.to_string());
                }
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_toggle_hotkey() {
        let spec = parse_hotkey(DEFAULT_TOGGLE_HOTKEY).unwrap();
        assert_eq!(spec.modifiers, vec![Modifier::Ctrl, Modifier::Shift]);
        assert_eq!(spec.key, HotkeyKey::F12);
        assert_eq!(spec.label(), "Ctrl+Shift+F12");
    }

    #[test]
    fn parses_case_insensitive_and_spaces() {
        let spec = parse_hotkey(" ctrl + f9 ").unwrap();
        assert_eq!(spec.modifiers, vec![Modifier::Ctrl]);
        assert_eq!(spec.key, HotkeyKey::F9);

        let spec = parse_hotkey("Alt+Win+Space").unwrap();
        assert_eq!(spec.modifiers, vec![Modifier::Alt, Modifier::Win]);
        assert_eq!(spec.key, HotkeyKey::Space);
    }

    #[test]
    fn parses_single_key_and_aliases() {
        let spec = parse_hotkey("Esc").unwrap();
        assert!(spec.modifiers.is_empty());
        assert_eq!(spec.key, HotkeyKey::Escape);

        let spec = parse_hotkey("ctrl+return").unwrap();
        assert_eq!(spec.key, HotkeyKey::Enter);
    }

    #[test]
    fn rejects_empty_and_unknown() {
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("   ").is_err());
        assert!(parse_hotkey("Ctrl+UnknownKey").is_err());
        assert!(parse_hotkey("Ctrl++S").is_err());
        // Модификаторы без клавиши.
        assert!(parse_hotkey("Ctrl+Shift").is_err());
        // Дубли модификаторов и больше трёх.
        assert!(parse_hotkey("Ctrl+Ctrl+S").is_err());
        assert!(parse_hotkey("Ctrl+Shift+Alt+Win+F1").is_err());
        // Две клавиши.
        assert!(parse_hotkey("Ctrl+A+B").is_err());
    }

    #[test]
    fn modifier_vks_match_windows_codes() {
        let spec = parse_hotkey("Ctrl+Shift+F12").unwrap();
        assert_eq!(spec.modifier_vks(), vec![0x11, 0x10]);
        assert_eq!(spec.key.vk(), 0x7B);
    }
}