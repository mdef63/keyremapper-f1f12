//! Глобальный перехват клавиш с подавлением нажатия (Windows).
//!
//! `rdev::listen` только наблюдает за клавишами и всегда пропускает их дальше
//! через `CallNextHookEx`, поэтому нажатие получало и активное окно: браузер
//! параллельно обновлял страницу по F5 или открывал DevTools по F12. Здесь
//! собственный low-level hook, который для обработанных нажатий возвращает 1 —
//! система не доставляет такое нажатие активному окну.
//!
//! Вся логика решений (какие клавиши подавлять, какие замены запускать)
//! вынесена в обработчик [`crate::hook::raw_key_handler`]; этот модуль —
//! Win32-обвязка: hook, горячая клавиша переключения, значок в трее и
//! message loop.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::sync::mpsc;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW,
    TranslateMessage, HC_ACTION, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

use crate::hook::{HookEvent, PressedKeys, RawDecision, RawKeyDown};
use crate::hotkey::HotkeySpec;

/// Старший бит возврата `GetAsyncKeyState`: клавиша сейчас нажата.
const KEY_DOWN_BIT: u16 = 0x8000;

/// Флаг «событие внедрено приложением» (наши же нажатия из enigo).
/// Их не обрабатываем: иначе вставка результата автозамены сама
/// запускала бы автозамену и портила буфер.
const LLKHF_INJECTED: u32 = 0x10;

/// Состояние хука. Колбэк не может захватывать переменные, поэтому указатель
/// хранится в статике и устанавливается до установки хука.
struct HookContext {
    handler: Box<dyn Fn(RawKeyDown) -> RawDecision + Send + Sync>,
    sender: mpsc::Sender<HookEvent>,
    /// Включён ли перехват. Переключается горячей клавишей из настроек
    /// (`settings.toggle_hotkey`) и значком в трее.
    enabled: Arc<AtomicBool>,
    /// Горячая клавиша переключения: конфигурация читается под блокировкой,
    /// потому что перезагружается вместе с конфиг-файлом.
    hotkey: Arc<RwLock<HotkeySpec>>,
    /// Зажатые клавиши: нажатие уже существующей клавиши — автоповтор.
    pressed: Mutex<PressedKeys>,
}

static CONTEXT: AtomicPtr<HookContext> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Проверяет, нажата ли клавиша с указанным виртуальным кодом прямо сейчас.
fn key_is_down(vk: u32) -> bool {
    // Приведение к u16 корректно для любой разрядности возврата: нужный бит
    // лежит в младших 16 битах.
    unsafe { (GetAsyncKeyState(vk as i32) as u16) & KEY_DOWN_BIT != 0 }
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hook = HHOOK(HOOK_HANDLE.load(Ordering::Acquire));
    let pass = || CallNextHookEx(hook, code, wparam, lparam);

    if code != HC_ACTION as i32 {
        return pass();
    }

    let message = wparam.0 as u32;
    let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);

    let context = CONTEXT.load(Ordering::Acquire);
    if context.is_null() {
        return pass();
    }
    let context = &*context;

    // Отпускание клавиши: убираем из учёта зажатых и всегда пропускаем дальше.
    if message == WM_KEYUP || message == WM_SYSKEYUP {
        context
            .pressed
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .on_up(info.vkCode);
        return pass();
    }

    // Нас интересуют только нажатия.
    if message != WM_KEYDOWN && message != WM_SYSKEYDOWN {
        return pass();
    }

    // Горячая клавиша переключения перехвата (из `settings.toggle_hotkey`).
    // Проверяем до фильтра внедрённых нажатий и подавляем, чтобы система
    // не отработала по комбинации сама (например, DevTools).
    {
        let spec = context.hotkey.read().unwrap_or_else(|err| err.into_inner());
        let modifier_vks = spec.modifier_vks();
        let key_vk = spec.key.vk();
        drop(spec);
        let pressed =
            info.vkCode == key_vk && modifier_vks.iter().all(|vk| key_is_down(*vk));
        if pressed {
            // Автоповтор зажатой комбинации: подавляем клавишу, но не
            // переключаем перехват — иначе удержание «мигает» режимом.
            // Отпускание обрабатывается выше (WM_KEYUP → on_up).
            let is_repeat = context
                .pressed
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .on_down(info.vkCode);
            if is_repeat {
                return LRESULT(1);
            }
            let now_enabled = context.enabled.fetch_xor(true, Ordering::AcqRel);
            if now_enabled {
                log::info!("перехват клавиш выключен");
            } else {
                log::info!("перехват клавиш включён");
            }
            crate::tray::update_after_toggle();
            return LRESULT(1);
        }
    }

    // Наши собственные нажатия (вставка текста, Backspace при автозамене).
    if info.flags.0 & LLKHF_INJECTED != 0 {
        return pass();
    }

    // Перехват выключен: пропускаем все нажатия как есть.
    if !context.enabled.load(Ordering::Acquire) {
        return pass();
    }

    // Автоповтор: клавиша уже была зажата — помечаем нажатие как repeat.
    let repeat = context
        .pressed
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .on_down(info.vkCode);

    let raw = RawKeyDown {
        vk: info.vkCode,
        scan: info.scanCode,
        repeat,
    };
    match (context.handler)(raw) {
        RawDecision::Pass => pass(),
        RawDecision::Key(key) => {
            // Нажатое обработано: подавляем его, чтобы активное окно не сработало
            // по собственной горячей клавише (обновление страницы, DevTools и т.п.).
            log::debug!("{key}: нажатие подавлено, активное окно его не получит");
            if context.sender.send(HookEvent::Key(key)).is_err() {
                log::error!("рабочий поток обработки завершился, перехват остановлен");
            }
            LRESULT(1)
        }
        RawDecision::Expand {
            backspaces,
            text,
            send_enter,
        } => {
            // Разделитель, запустивший замену, подавляем: он будет повторён
            // рабочим потоком в составе вставленного текста.
            if context
                .sender
                .send(HookEvent::Hotstring {
                    backspaces,
                    text,
                    send_enter,
                })
                .is_err()
            {
                log::error!("рабочий поток обработки завершился, перехват остановлен");
            }
            LRESULT(1)
        }
    }
}

/// Устанавливает перехватчик и блокирует поток message loop'ом до выхода.
///
/// `handler` принимает решение по каждому нажатию; `enabled` — общее
/// состояние перехвата (горячая клавиша переключения и значок в трее);
/// `hotkey` — разобранная горячая клавиша переключения; `notifications` —
/// флаг уведомления при переключении; `config_path` — путь к конфигурации
/// для пункта меню «Открыть папку с конфигурацией».
pub fn run(
    handler: impl Fn(RawKeyDown) -> RawDecision + Send + Sync + 'static,
    sender: mpsc::Sender<HookEvent>,
    enabled: Arc<AtomicBool>,
    hotkey: Arc<RwLock<HotkeySpec>>,
    notifications: Arc<AtomicBool>,
    config_path: PathBuf,
) -> Result<()> {
    let tray_enabled = Arc::clone(&enabled);
    let tray_notifications = Arc::clone(&notifications);
    let tray_config_path = config_path.clone();

    let context = Box::new(HookContext {
        handler: Box::new(handler),
        sender,
        enabled,
        hotkey,
        pressed: Mutex::new(PressedKeys::default()),
    });
    CONTEXT.store(Box::into_raw(context), Ordering::Release);

    unsafe {
        // Значок трея обслуживается message loop'ом этого же потока,
        // поэтому создаётся до цикла разбора сообщений.
        if let Err(err) = crate::tray::install(tray_enabled, tray_notifications, tray_config_path) {
            log::warn!("не удалось создать значок в трее: {err:#}");
        }

        let hook = SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(keyboard_hook),
            HINSTANCE::default(),
            0,
        )
        .context("не удалось установить перехватчик клавиш")?;
        HOOK_HANDLE.store(hook.0, Ordering::Release);

        // Low-level hook вызывается в контексте установившего его потока,
        // поэтому этот поток обязан качать сообщения.
        // 0 — WM_QUIT, -1 — ошибка; в обоих случаях выходим, иначе цикл
        // на ошибке крутился бы бесконечно.
        let mut message = MSG::default();
        while GetMessageW(&mut message, HWND::default(), 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        crate::tray::uninstall();
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_state_starts_enabled_and_flips() {
        let enabled = Arc::new(AtomicBool::new(true));
        assert!(enabled.load(Ordering::Acquire), "по умолчанию перехват включён");

        // Логика переключения из keyboard_hook: fetch_xor(true) возвращает
        // предыдущее значение.
        let was_enabled = enabled.fetch_xor(true, Ordering::AcqRel);
        assert!(was_enabled);
        assert!(!enabled.load(Ordering::Acquire), "после переключения выключен");

        let was_enabled = enabled.fetch_xor(true, Ordering::AcqRel);
        assert!(!was_enabled);
        assert!(enabled.load(Ordering::Acquire), "после повторного переключения включён");
    }
}