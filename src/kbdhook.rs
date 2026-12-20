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
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW,
    TranslateMessage, HC_ACTION, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use crate::hook::{HookEvent, RawDecision, RawKeyDown};

/// Виртуальные коды клавиш F12 и модификаторов горячей клавиши переключения.
const VK_F12: u32 = 0x7B;
const VK_CONTROL: u32 = 0x11;
const VK_SHIFT: u32 = 0x10;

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
    /// Включён ли перехват. Переключается горячей клавишей Ctrl+Shift+F12
    /// и значком в трее.
    enabled: Arc<AtomicBool>,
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

    // Нас интересуют только нажатия; отпускание клавиши пропускаем как есть.
    let message = wparam.0 as u32;
    if message != WM_KEYDOWN && message != WM_SYSKEYDOWN {
        return pass();
    }

    let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);

    // Горячая клавиша переключения перехвата: Ctrl+Shift+F12. Проверяем до
    // остальной логики и подавляем нажатие, чтобы DevTools не открылся.
    if info.vkCode == VK_F12 && key_is_down(VK_CONTROL) && key_is_down(VK_SHIFT) {
        let context = CONTEXT.load(Ordering::Acquire);
        if !context.is_null() {
            let enabled = &(*context).enabled;
            let now_enabled = enabled.fetch_xor(true, Ordering::AcqRel);
            if now_enabled {
                log::info!("перехват клавиш выключен");
            } else {
                log::info!("перехват клавиш включён");
            }
        }
        return LRESULT(1);
    }

    // Наши собственные нажатия (вставка текста, Backspace при автозамене).
    if info.flags.0 & LLKHF_INJECTED != 0 {
        return pass();
    }

    let context = CONTEXT.load(Ordering::Acquire);
    if context.is_null() {
        return pass();
    }
    let context = &*context;

    // Перехват выключен: пропускаем все нажатия как есть.
    if !context.enabled.load(Ordering::Acquire) {
        return pass();
    }

    let raw = RawKeyDown {
        vk: info.vkCode,
        scan: info.scanCode,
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
/// состояние перехвата (горячая клавиша Ctrl+Shift+F12 и значок в трее).
pub fn run(
    handler: impl Fn(RawKeyDown) -> RawDecision + Send + Sync + 'static,
    sender: mpsc::Sender<HookEvent>,
    enabled: Arc<AtomicBool>,
) -> Result<()> {
    let context = Box::new(HookContext {
        handler: Box::new(handler),
        sender,
        enabled: Arc::clone(&enabled),
    });
    CONTEXT.store(Box::into_raw(context), Ordering::Release);

    unsafe {
        // Значок трея обслуживается message loop'ом этого же потока,
        // поэтому создаётся до цикла разбора сообщений.
        if let Err(err) = crate::tray::install(Arc::clone(&enabled)) {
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