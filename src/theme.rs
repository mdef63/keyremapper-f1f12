//! Определение системной темы Windows для GUI-редактора.
//!
//! Тема читается из реестра: раздел
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`,
//! параметр `AppsUseLightTheme` (1 — светлая, 0 — тёмная).

use crate::config::Theme;

/// Возвращает системное предпочтение тёмной темы или `None`,
/// если значение недоступно (считаем его светлым).
#[cfg(windows)]
pub fn system_prefers_dark() -> Option<bool> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };

    fn to_wide(value: &str) -> Vec<u16> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    const KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    const VALUE_NAME: &str = "AppsUseLightTheme";

    let key_path = to_wide(KEY_PATH);
    let value_path = to_wide(VALUE_NAME);

    let mut key = HKEY::default();
    let hr = unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key_path.as_ptr()), 0, KEY_READ, &mut key)
    };
    if !hr.is_ok() {
        return None;
    }

    let mut data: u32 = 0;
    let mut data_len = (std::mem::size_of::<u32>()) as u32;
    let mut reg_type = REG_VALUE_TYPE(0);
    let hr = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(value_path.as_ptr()),
            None,
            Some(&mut reg_type),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut data_len),
        )
    };
    let _ = unsafe { RegCloseKey(key) };

    if !hr.is_ok() || data_len < 4 {
        return None;
    }
    Some(data == 0)
}

#[cfg(not(windows))]
pub fn system_prefers_dark() -> Option<bool> {
    None
}

/// Разрешает выбранный пользователем вариант темы в предпочтение тёмного оформления.
pub fn resolve(theme: Theme) -> Option<bool> {
    match theme {
        Theme::System => system_prefers_dark(),
        Theme::Light => Some(false),
        Theme::Dark => Some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_theme_is_always_light() {
        assert_eq!(resolve(Theme::Light), Some(false));
    }

    #[test]
    fn dark_theme_is_always_dark() {
        assert_eq!(resolve(Theme::Dark), Some(true));
    }
}