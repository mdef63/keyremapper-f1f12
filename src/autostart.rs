//! Управление автозапуском программы вместе с Windows.
//!
//! На Windows используется раздел реестра
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` с именем параметра
//! `KeyRemapper`, указывающим на текущий исполняемый файл с флагом
//! `--minimized` (тихий запуск в фоне при входе в систему).
//!
//! На остальных платформах функции являются заглушками и не делают ничего.

use anyhow::Result;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "KeyRemapper";

#[cfg(windows)]
pub fn register() -> Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPEN_CREATE_OPTIONS, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };

    let exe = std::env::current_exe()?;
    let command = format!("\"{}\" --minimized", exe.display());

    let key_path = to_wide(RUN_KEY);
    let value_path = to_wide(VALUE_NAME);
    let value_bytes: Vec<u8> = to_wide(&command)
        .iter()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();

    unsafe {
        let mut key = HKEY::default();
        let hr = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_path.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPEN_CREATE_OPTIONS(0),
            KEY_WRITE,
            None,
            &mut key,
            None,
        );
        if !hr.is_ok() {
            anyhow::bail!("не удалось открыть раздел реестра автозапуска: {:?}", hr);
        }

        let result = RegSetValueExW(key, PCWSTR(value_path.as_ptr()), 0, REG_SZ, Some(value_bytes.as_slice()));
        let _ = RegCloseKey(key);
        if !result.is_ok() {
            anyhow::bail!("не удалось записать параметр автозапуска в реестр: {:?}", result);
        }
    }

    log::info!("автозапуск зарегистрирован: {VALUE_NAME}");
    Ok(())
}

#[cfg(windows)]
pub fn unregister() -> Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    };

    let key_path = to_wide(RUN_KEY);
    let value_path = to_wide(VALUE_NAME);

    unsafe {
        let mut key = HKEY::default();
        let hr = RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key_path.as_ptr()), 0, KEY_WRITE, &mut key);
        if !hr.is_ok() {
            return Ok(());
        }

        let result = RegDeleteValueW(key, PCWSTR(value_path.as_ptr()));
        let _ = RegCloseKey(key);
        if !result.is_ok() && result.0 != 2 {
            anyhow::bail!("не удалось удалить параметр автозапуска из реестра: {:?}", result);
        }
    }

    log::info!("автозапуск удалён: {VALUE_NAME}");
    Ok(())
}

#[cfg(windows)]
pub fn is_registered() -> Result<bool> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };

    let key_path = to_wide(RUN_KEY);
    let value_path = to_wide(VALUE_NAME);

    let mut key = HKEY::default();
    let hr = unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key_path.as_ptr()), 0, KEY_READ, &mut key)
    };
    if !hr.is_ok() {
        return Ok(false);
    }

    let mut buffer = [0u16; 512];
    let mut data_len = (buffer.len() * 2) as u32;
    let hr = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(value_path.as_ptr()),
            None,
            None,
            Some(buffer.as_mut_ptr() as *mut u8),
            Some(&mut data_len),
        )
    };
    let _ = unsafe { RegCloseKey(key) };

    Ok(hr.is_ok())
}

#[cfg(windows)]
fn to_wide(value: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(not(windows))]
pub fn register() -> Result<()> {
    log::debug!("автозапуск недоступен на этой платформе");
    Ok(())
}

#[cfg(not(windows))]
pub fn unregister() -> Result<()> {
    log::debug!("автозапуск недоступен на этой платформе");
    Ok(())
}

#[cfg(not(windows))]
pub fn is_registered() -> Result<bool> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(windows)]
    fn wide_conversion_is_null_terminated() {
        let wide = super::to_wide("ключ");
        assert_eq!(wide.last(), Some(&0u16));
        let k: u16 = 'к' as u32 as u16;
        assert!(wide.contains(&k));
    }
}