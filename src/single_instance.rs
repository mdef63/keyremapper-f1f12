//! Защита от повторного запуска перехвата.
//!
//! Перехват клавиш F1-F12 — глобальный low-level hook. Если запустить
//! перехват дважды, два процесса поставят по себе hook, и каждое нажатие
//! будет обработано дважды (например, текст вставится дважды). Именованный
//! мьютекс позволяет первому процессу занять «место», а второму не запускать
//! перехват.
//!
//! Guard проверяется только при старте перехвата (`run`): GUI-редактор hook
//! не ставит, поэтому может открываться параллельно с работающим перехватом
//! (например, из контекстного меню значка в трее).

/// Имя мьютекса в namespace сессии: `Local\` делает объект видимым только в
/// пределах текущей сессии входа, поэтому разные пользователи могут запускать
/// программу одновременно.
#[cfg_attr(not(windows), allow(dead_code))]
const MUTEX_NAME: &str = r"Local\KeyRemapper_SingleInstance";

#[cfg(windows)]
mod windows_impl {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};

    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::PCWSTR;

    /// Дескриптор мьютекса хранится в статике до конца процесса.
    ///
    /// Это сделано намеренно: если дескриптор будет уничтожен, ОС освободит
    /// мьютекс и защита перестанет работать, хотя процесс ещё жив.
    static MUTEX_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    /// Занимает именованный мьютекс. Возвращает false, если перехват уже запущен.
    pub(super) fn acquire() -> bool {
        // Имя мьютекса передаётся как UTF-16C с завершающим нулём.
        let name: Vec<u16> = super::MUTEX_NAME.encode_utf16().chain(std::iter::once(0)).collect();

        unsafe {
            // `bInitialOwner: false` — не захватываем владение сразу: владение
            // нужно только тому, кто ожидает освобождения мьютекса.
            let handle = match CreateMutexW(None, false, PCWSTR::from_raw(name.as_ptr())) {
                Ok(handle) => handle,
                Err(err) => {
                    // Мьютекс создать не удалось по неожиданной причине — не
                    // блокируем запуск: лучше работать без защиты, чем отказать.
                    log::warn!("не удалось создать мьютекс защиты от повторного запуска: {err}");
                    return true;
                }
            };

            // GetLastError() читаем немедленно: следующий вызов Win32 API
            // может перезаписать код последней ошибки.
            let last_error = GetLastError();

            // Дескриптор остаётся в статике и закрывается вместе с процессом.
            MUTEX_HANDLE.store(handle.0, Ordering::Relaxed);

            if last_error == ERROR_ALREADY_EXISTS {
                // Мьютекс уже принадлежит другому процессу: значит, KeyRemapper
                // уже перехватывает клавиши, второй запуск перехвата не нужен.
                return false;
            }
        }

        true
    }
}

/// Проверяет, не запущен ли уже перехват клавиш.
///
/// Возвращает false, если другой экземпляр работает: вызывающий код сам
/// решает, что делать (сообщение пользователю и выход без ошибки).
pub fn ensure_single_instance() -> bool {
    #[cfg(windows)]
    {
        windows_impl::acquire()
    }
    #[cfg(not(windows))]
    {
        // На других ОС перехват клавиш не реализован, защита не нужна.
        true
    }
}

#[cfg(test)]
mod tests {
    use super::MUTEX_NAME;

    #[test]
    fn mutex_name_is_session_local() {
        // `Local\` — мьютекс в пределах сессии входа, а не глобальный (`Global\`).
        assert!(MUTEX_NAME.starts_with("Local\\"));
        assert!(MUTEX_NAME.ends_with("KeyRemapper_SingleInstance"));
    }

    #[test]
    fn mutex_name_contains_no_invalid_chars() {
        // Служебные символы ломают имя именованного объекта Windows.
        assert!(!MUTEX_NAME.contains('\0'));
        assert!(MUTEX_NAME.chars().all(|c| !matches!(c, '"' | '\'' | '*' | '<' | '>' | '?')));
        // После префикса `Local\` должно остаться непустое имя.
        assert_eq!(&MUTEX_NAME["Local\\".len()..], "KeyRemapper_SingleInstance");
    }
}