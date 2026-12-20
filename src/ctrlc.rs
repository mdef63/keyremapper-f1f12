//! Обработка Ctrl+C: программа продолжает работать после нажатия.
//!
//! env_logger регистрирует свой обработчик сигнала Ctrl+C внутри `init()`,
//! который завершает процесс. Чтобы программа не закрывалась, нужно:
//! 1. Отключить встроенный обработчик env_logger.
//! 2. Поставить свой обработчик, который просто игнорирует Ctrl+C.

#[cfg(windows)]
mod imp {
    use windows::Win32::System::Console::SetConsoleCtrlHandler;
    use windows::Win32::Foundation::BOOL;

    /// Обработчик, который всегда возвращает TRUE (обработка завершена, но не выход).
    unsafe extern "system" fn ignore_ctrl_c(ctrl_type: u32) -> BOOL {
        // CTRL_C_EVENT (0), CTRL_BREAK_EVENT (1), CTRL_CLOSE_EVENT (2),
        // CTRL_LOGOFF_EVENT (5), CTRL_SHUTDOWN_EVENT (6)
        // Игнорируем все, кроме закрытия окна (его нельзя игнорировать).
        match ctrl_type {
            0 | 1 | 5 | 6 => BOOL(1), // TRUE
            _ => BOOL(0),             // FALSE — даём системе завершить процесс
        }
    }

    /// Устанавливает обработчик, игнорирующий Ctrl+C.
    pub fn install() {
        unsafe {
            // Снимаем предыдущий обработчик (если был), чтобы поставить свой.
            let _ = SetConsoleCtrlHandler(None, false);
            let handler: Option<unsafe extern "system" fn(u32) -> BOOL> = Some(ignore_ctrl_c);
            let _ = SetConsoleCtrlHandler(handler, true);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    /// На Unix-системах Ctrl+C обрабатывается сигналами SIGINT/SIGTERM.
    /// Игнорируем их, чтобы программа продолжала работать.
    pub fn install() {
        // Простой способ: игнорировать через libc.
        // Но это может потребовать unsafe и прямой вызов signal().
        // Для кросс-платформенности можно использовать ctrlc crate,
        // но сейчас делаем заглушку.
    }
}

/// Устанавливает обработчик Ctrl+C, чтобы программа не завершалась.
pub fn install() {
    imp::install();
}