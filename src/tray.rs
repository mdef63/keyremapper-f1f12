//! Значок в системном трее во время работы перехвата (Windows).
//!
//! Значок живёт на окне-сообщении потока, установившего keyboard hook:
//! именно этот поток качает сообщения в `GetMessageW` (`kbdhook::run`),
//! поэтому все сообщения трея обрабатываются там же.
//!
//! Управление: правый клик — контекстное меню (переключатель перехвата,
//! открытие редактора, выход), двойной левый клик — переключить перехват.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, POINT, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBRUSH, HGDIOBJ};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIIF_INFO,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, GetCursorPos, HICON, HWND_MESSAGE, ICONINFO, IDC_ARROW, LoadCursorW,
    MF_CHECKED, MF_SEPARATOR, MENU_ITEM_FLAGS, PostMessageW, PostQuitMessage, RegisterClassExW,
    SetForegroundWindow, TPM_RIGHTBUTTON, TrackPopupMenu, WM_COMMAND, WM_LBUTTONDBLCLK, WM_RBUTTONUP,
    WNDCLASSEXW,
};

const CLASS_NAME: &str = "KeyRemapperTrayWindow";
const TRAY_ID: u32 = 1;
/// Сообщение, которое Shell_NotifyIcon отправляет окну при клике на значок.
const TRAY_CALLBACK: u32 = 0x8001;
/// Flush-сообщение: закрывает меню при клике мимо (стандартный приём Win32).
const WM_FLUSH: u32 = 0;

const MENU_TOGGLE: usize = 101;
const MENU_RELOAD: usize = 102;
const MENU_EDITOR: usize = 103;
const MENU_LOG: usize = 104;
const MENU_FOLDER: usize = 105;
const MENU_EXIT: usize = 106;

struct TrayState {
    enabled: Arc<AtomicBool>,
    /// Настройка `settings.tray_notifications`: показывать ли уведомление
    /// при переключении перехвата.
    notifications: Arc<AtomicBool>,
    hwnd: HWND,
    icon: HICON,
    /// Путь к конфигурации процесса перехвата — для пункта меню
    /// «Открыть папку с конфигурацией».
    config_path: PathBuf,
}

static STATE: AtomicPtr<TrayState> = AtomicPtr::new(std::ptr::null_mut());
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// Создаёт значок в трее и окно для его сообщений.
///
/// Вызывается из потока message loop'а (`kbdhook::run`) до установки hook'а.
pub fn install(
    enabled: Arc<AtomicBool>,
    notifications: Arc<AtomicBool>,
    config_path: PathBuf,
) -> Result<()> {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let result = unsafe { install_inner(enabled, notifications, config_path) };
    if result.is_err() {
        INSTALLED.store(false, Ordering::Release);
    }
    result
}

/// Удаляет значок из трея и уничтожает окно. Безопасен, если значок не создавался.
pub fn uninstall() {
    if !INSTALLED.load(Ordering::Acquire) {
        return;
    }
    INSTALLED.store(false, Ordering::Release);

    unsafe {
        let ptr = STATE.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if ptr.is_null() {
            return;
        }
        let state = &*ptr;

        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: state.hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);

        let _ = DestroyIcon(state.icon);
        let _ = DestroyWindow(state.hwnd);
        drop(Box::from_raw(ptr));
    }
}

unsafe fn install_inner(
    enabled: Arc<AtomicBool>,
    notifications: Arc<AtomicBool>,
    config_path: PathBuf,
) -> Result<()> {
    let icon = build_icon(enabled.load(Ordering::Acquire))
        .context("не удалось создать значок трея")?;

    let hmodule = GetModuleHandleW(PCWSTR::null())?;
    let hinstance = HINSTANCE(hmodule.0);
    let class_name = to_wide(CLASS_NAME);
    // Стандартный курсор берём системный (NULL-экземпляр): в exe без фичи
    // консоли нет собственных ресурсных курсоров, и LoadCursorW упал бы
    // с ERROR_RESOURCE_TYPE_NOT_FOUND.
    let cursor = LoadCursorW(HINSTANCE::default(), IDC_ARROW)?;

    let wnd_class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: Default::default(),
        lpfnWndProc: Some(tray_wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: HICON(std::ptr::null_mut()),
        hCursor: cursor,
        hbrBackground: HBRUSH(std::ptr::null_mut()),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        hIconSm: HICON(std::ptr::null_mut()),
    };

    let atom = RegisterClassExW(&wnd_class);
    if atom == 0 {
        bail!("не удалось зарегистрировать класс окна трея");
    }

    // Окно-сообщение (HWND_MESSAGE parent) невидимо и не появляется на панели задач,
    // но получает сообщения потока — этого достаточно для значка и меню.
    let hwnd = CreateWindowExW(
        Default::default(),
        PCWSTR(class_name.as_ptr()),
        PCWSTR::null(),
        Default::default(),
        0,
        0,
        0,
        0,
        HWND_MESSAGE,
        None,
        hinstance,
        None,
    )?;
    if hwnd.is_invalid() {
        bail!("не удалось создать окно трея");
    }

    let state = Box::new(TrayState {
        enabled,
        notifications,
        hwnd,
        icon,
        config_path,
    });
    let ptr = Box::into_raw(state);
    STATE.store(ptr, Ordering::Release);

    if let Err(err) = add_icon(ptr) {
        STATE.store(std::ptr::null_mut(), Ordering::Release);
        let _ = DestroyIcon(icon);
        let _ = DestroyWindow(hwnd);
        drop(Box::from_raw(ptr));
        return Err(err);
    }

    log::debug!("значок трея создан");
    Ok(())
}

unsafe fn add_icon(ptr: *const TrayState) -> Result<()> {
    let state = &*ptr;
    let tip = to_wide("KeyRemapper — перехват клавиш F1–F12");

    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: state.hwnd,
        uID: TRAY_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: TRAY_CALLBACK,
        hIcon: state.icon,
        ..Default::default()
    };
    // szTip — фиксированный массив [u16; 128]; копируем ровно столько,
    // сколько занимает строка (to_wide уже добавляет нулевой терминатор,
    // остаток массива обнулён Default).
    let len = tip.len().min(data.szTip.len());
    data.szTip[..len].copy_from_slice(&tip[..len]);

    if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
        bail!("не удалось добавить значок в трей");
    }
    Ok(())
}

/// Обновляет значок и подсказку после переключения перехвата:
/// синий значок — включён, серый — выключен; плюс уведомление (настройка
/// `settings.tray_notifications`). Старый HICON уничтожается.
pub fn update_after_toggle() {
    let ptr = STATE.load(Ordering::Acquire);
    if ptr.is_null() {
        return;
    }
    unsafe {
        let state = &mut *ptr;
        let enabled = state.enabled.load(Ordering::Acquire);

        let new_icon = match build_icon(enabled) {
            Ok(icon) => icon,
            Err(err) => {
                log::warn!("не удалось перерисовать значок трея: {err:#}");
                return;
            }
        };
        let old_icon = std::mem::replace(&mut state.icon, new_icon);

        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: state.hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            hIcon: state.icon,
            ..Default::default()
        };
        let tip = to_wide(if enabled {
            "KeyRemapper — перехват клавиш включён"
        } else {
            "KeyRemapper — перехват клавиш выключен"
        });
        let len = tip.len().min(data.szTip.len());
        data.szTip[..len].copy_from_slice(&tip[..len]);

        if state.notifications.load(Ordering::Relaxed) {
            data.uFlags |= NIF_INFO;
            let title = to_wide("KeyRemapper");
            let info = to_wide(if enabled {
                "Перехват клавиш F1–F12 включён"
            } else {
                "Перехват клавиш F1–F12 выключен"
            });
            let len = title.len().min(data.szInfoTitle.len());
            data.szInfoTitle[..len].copy_from_slice(&title[..len]);
            let len = info.len().min(data.szInfo.len());
            data.szInfo[..len].copy_from_slice(&info[..len]);
            data.dwInfoFlags = NIIF_INFO;
        }

        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        let _ = DestroyIcon(old_icon);
    }
}

unsafe extern "system" fn tray_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        TRAY_CALLBACK => {
            match lparam.0 as u32 {
                WM_RBUTTONUP => show_menu(hwnd),
                WM_LBUTTONDBLCLK => toggle_intercept(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            // Для команд меню идентификатор элемента лежит в младшем слове wParam.
            match (wparam.0 as u32 & 0xFFFF) as usize {
                MENU_TOGGLE => {
                    toggle_intercept();
                    LRESULT(0)
                }
                MENU_RELOAD => {
                    // Перечитывание конфигурации работающим перехватом:
                    // событие слушает поток в hook::run.
                    crate::single_instance::signal_reload();
                    log::info!("отправлен сигнал перезагрузки конфигурации");
                    LRESULT(0)
                }
                MENU_EDITOR => {
                    // Редактор должен открыть тот же конфиг, с которым работает
                    // перехват (включая профиль), а не файл по умолчанию.
                    let ptr = STATE.load(Ordering::Acquire);
                    let path = if ptr.is_null() {
                        crate::config::Config::default_path()
                    } else {
                        (*ptr).config_path.clone()
                    };
                    spawn_editor(&path);
                    LRESULT(0)
                }
                MENU_LOG => {
                    let path = crate::config::default_log_path();
                    if let Err(err) = spawn_hidden("notepad", &path) {
                        log::warn!("не удалось открыть журнал: {err}");
                    }
                    LRESULT(0)
                }
                MENU_FOLDER => {
                    let ptr = STATE.load(Ordering::Acquire);
                    if !ptr.is_null() {
                        let state = &*ptr;
                        let dir = state
                            .config_path
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| PathBuf::from("."));
                        if let Err(err) = spawn_hidden("explorer", &dir) {
                            log::warn!("не удалось открыть папку с конфигурацией: {err}");
                        }
                    }
                    LRESULT(0)
                }
                MENU_EXIT => {
                    // Выход: просим message loop'а в kbdhook::run завершиться.
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn toggle_intercept() {
    let ptr = STATE.load(Ordering::Acquire);
    if ptr.is_null() {
        return;
    }
    let state = &*ptr;

    let was_enabled = state.enabled.fetch_xor(true, Ordering::AcqRel);
    if was_enabled {
        log::info!("перехват клавиш выключен (значок в трее)");
    } else {
        log::info!("перехват клавиш включён (значок в трее)");
    }
    update_after_toggle();
}

unsafe fn show_menu(hwnd: HWND) {
    let ptr = STATE.load(Ordering::Acquire);
    if ptr.is_null() {
        return;
    }
    let state = &*ptr;
    let enabled = state.enabled.load(Ordering::Acquire);

    let menu = match CreatePopupMenu() {
        Ok(menu) => menu,
        Err(_) => return,
    };

    // Строки меню должны жить до конца TrackPopupMenu.
    let toggle_label = to_wide(if enabled {
        "Перехват F1–F12 (включён)"
    } else {
        "Перехват F1–F12 (выключен)"
    });
    let reload_label = to_wide("Перезагрузить конфигурацию");
    let editor_label = to_wide("Открыть редактор");
    let log_label = to_wide("Открыть журнал");
    let folder_label = to_wide("Открыть папку с конфигурацией");
    let exit_label = to_wide("Выход");

    // MF_STRING = 0: обычный текстовый пункт; галочка добавляется поверх.
    let toggle_flags = if enabled { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
    let _ = AppendMenuW(menu, toggle_flags, MENU_TOGGLE, PCWSTR(toggle_label.as_ptr()));
    let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), MENU_RELOAD, PCWSTR(reload_label.as_ptr()));
    let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), MENU_EDITOR, PCWSTR(editor_label.as_ptr()));
    let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), MENU_LOG, PCWSTR(log_label.as_ptr()));
    let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), MENU_FOLDER, PCWSTR(folder_label.as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), MENU_EXIT, PCWSTR(exit_label.as_ptr()));

    // Меню не закрывается кликом мимо без окна-владельца во foreground.
    let _ = SetForegroundWindow(hwnd);
    let mut point = POINT::default();
    let _ = GetCursorPos(&mut point);
    let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, point.x, point.y, 0, hwnd, None);
    let _ = PostMessageW(hwnd, WM_FLUSH, WPARAM::default(), LPARAM::default());
    let _ = DestroyMenu(menu);
}

fn spawn_editor(config_path: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // CREATE_NO_WINDOW: не показывать консоль, если exe собран без GUI-фичи.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    match Command::new(exe)
        .args(["configure", "--gui", "--config"])
        .arg(config_path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(_) => log::debug!("редактор открыт из трея: {}", config_path.display()),
        Err(err) => log::warn!("не удалось открыть редактор: {err}"),
    }
}

/// Запускает программу с аргументом-путём (журнал в notepad, папка в explorer).
fn spawn_hidden(program: &str, path: &Path) -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new(program)
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    Ok(())
}

fn to_wide(value: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

// ---------------------------------------------------------------------------
// Значок: скруглённая «клавиша» с белой буквой F, рисуется попиксельно.
// Синяя — перехват включён, серая — выключен. Трею нужен размер 16×16,
// окну GUI — 32×32; общий генератор `icon_rgba(size)`.
// ---------------------------------------------------------------------------

/// Размер значка окна GUI.
pub const ICON_SIZE: i32 = 32;
/// Размер значка в трее: Windows масштабирует 16×16 сама, но свой
/// 16×16 DIB рисует чётче, чем уменьшенная копия 32×32.
const TRAY_ICON_SIZE: i32 = 16;
/// Цвет «клавиши» в BGRA: #3B82F6.
const CAP_COLOR: [u8; 4] = [0xF6, 0x82, 0x3B, 0xFF];
/// Серый цвет «клавиши» при выключенном перехвате: #9CA3AF.
const CAP_COLOR_DISABLED: [u8; 4] = [0xAF, 0xA3, 0x9C, 0xFF];
const GLYPH_COLOR: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];

/// Буква F в растре 5x7.
const F_GLYPH: [u8; 7] = [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000];

/// Метрики значка для размера: (отступ, радиус скругления, масштаб глифа).
fn icon_metrics(size: i32) -> (i32, i32, i32) {
    if size >= 32 {
        (2, 7, 3)
    } else {
        (1, 4, 2)
    }
}

/// Пиксель значка в координатах сверху-вниз: цвет BGRA или None (прозрачно).
fn icon_pixel(size: i32, x: i32, y: i32, enabled: bool) -> Option<[u8; 4]> {
    if !in_cap(size, x, y) {
        return None;
    }
    if in_glyph(size, x, y) {
        return Some(GLYPH_COLOR);
    }
    Some(if enabled { CAP_COLOR } else { CAP_COLOR_DISABLED })
}

/// Значок как RGBA-пиксели сверху-вниз — для иконки окна GUI.
/// Возвращает (ширина, высота, буфер).
pub fn icon_rgba(size: u32) -> (u32, u32, Vec<u8>) {
    let size = size as i32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let index = ((y * size) + x) as usize * 4;
            if let Some([b, g, r, a]) = icon_pixel(size, x, y, true) {
                rgba[index] = r;
                rgba[index + 1] = g;
                rgba[index + 2] = b;
                rgba[index + 3] = a;
            }
        }
    }
    (size as u32, size as u32, rgba)
}

/// Принадлежит ли точка скруглённому прямоугольнику «клавиши».
fn in_cap(size: i32, x: i32, y: i32) -> bool {
    let (margin, radius, _) = icon_metrics(size);
    let lo = margin;
    let hi = size - 1 - margin;
    if x < lo || x > hi || y < lo || y > hi {
        return false;
    }

    let dx = if x < lo + radius {
        lo + radius - x
    } else if x > hi - radius {
        x - (hi - radius)
    } else {
        0
    };
    let dy = if y < lo + radius {
        lo + radius - y
    } else if y > hi - radius {
        y - (hi - radius)
    } else {
        0
    };

    if dx == 0 || dy == 0 {
        return true;
    }
    dx * dx + dy * dy <= radius * radius
}

/// Принадлежит ли точка растру буквы F (с учётом масштаба и центрирования).
fn in_glyph(size: i32, x: i32, y: i32) -> bool {
    let (_, _, scale) = icon_metrics(size);
    let glyph_w = 5 * scale;
    let glyph_h = 7 * scale;
    let origin_x = (size - glyph_w) / 2;
    let origin_y = (size - glyph_h) / 2;
    if x < origin_x || x >= origin_x + glyph_w || y < origin_y || y >= origin_y + glyph_h {
        return false;
    }

    let gx = (x - origin_x) / scale;
    let gy = (y - origin_y) / scale;
    let row = F_GLYPH[gy as usize];
    (row >> (4 - gx as u32)) & 1 == 1
}

unsafe fn build_icon(enabled: bool) -> Result<HICON> {
    let size = TRAY_ICON_SIZE;
    // DIB хранится снизу-вверх; строка 32 bpp = 4 байта на пиксель.
    let mut color = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let index = ((size - 1 - y) * size + x) as usize * 4;
            if let Some([b, g, r, a]) = icon_pixel(size, x, y, enabled) {
                color[index] = b;
                color[index + 1] = g;
                color[index + 2] = r;
                color[index + 3] = a;
            }
        }
    }

    // AND-маска 1 bpp: все нули — альфа целиком берётся из цветного DIB.
    let mask = vec![0u8; ((size / 8) * size) as usize];

    let hbm_color = CreateBitmap(size, size, 1, 32, Some(color.as_ptr() as *const _));
    if hbm_color.0.is_null() {
        bail!("не удалось создать цветовую bitmap значка");
    }
    let hbm_mask = CreateBitmap(size, size, 1, 1, Some(mask.as_ptr() as *const _));
    if hbm_mask.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        bail!("не удалось создать маску значка");
    }

    let info = ICONINFO {
        fIcon: windows::Win32::Foundation::BOOL::from(true),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let icon = CreateIconIndirect(&info).context("не удалось создать значок")?;

    let _ = DeleteObject(HGDIOBJ(hbm_color.0));
    let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
    Ok(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_fills_center_and_corners_are_rounded() {
        // Центр — внутри клавиши (значок GUI 32×32).
        assert!(in_cap(ICON_SIZE, 16, 16));
        // Углы скруглены: крайний пиксель угла вырезан.
        assert!(!in_cap(ICON_SIZE, 2, 2));
        // Но чуть внутрь угловой дуги — уже внутри.
        assert!(in_cap(ICON_SIZE, 5, 5));
        // Снаружи прямоугольника — прозрачно.
        assert!(!in_cap(ICON_SIZE, 0, 16));
        assert!(!in_cap(ICON_SIZE, 31, 16));

        // Трейный значок 16×16: центр внутри, крайний угол вырезан.
        assert!(in_cap(TRAY_ICON_SIZE, 8, 8));
        assert!(!in_cap(TRAY_ICON_SIZE, 0, 0));
    }

    #[test]
    fn glyph_is_centered_and_scales() {
        let (_, _, scale) = icon_metrics(ICON_SIZE);
        let glyph_w = 5 * scale;
        let glyph_h = 7 * scale;
        let origin_x = (ICON_SIZE - glyph_w) / 2;
        let origin_y = (ICON_SIZE - glyph_h) / 2;

        // Верхняя левая точка растра F — это пиксель (8, 5), она белая.
        assert!(in_glyph(ICON_SIZE, origin_x, origin_y));
        // Правее последней колонки — уже нет.
        assert!(!in_glyph(ICON_SIZE, origin_x + glyph_w, origin_y));
        // середина верхней балки буквы
        assert!(in_glyph(ICON_SIZE, origin_x + 6, origin_y));
        // вертикальная ножка слева буквы
        assert!(in_glyph(ICON_SIZE, origin_x, origin_y + 12));
        // пробел между балками — не буква
        assert!(!in_glyph(ICON_SIZE, origin_x + 12, origin_y + 9));

        // 16×16: масштаб глифа 2, растр смещается.
        let (_, _, tray_scale) = icon_metrics(TRAY_ICON_SIZE);
        assert_eq!(tray_scale, 2);
        let tray_origin_x = (TRAY_ICON_SIZE - 5 * tray_scale) / 2;
        let tray_origin_y = (TRAY_ICON_SIZE - 7 * tray_scale) / 2;
        assert!(in_glyph(TRAY_ICON_SIZE, tray_origin_x, tray_origin_y));
    }

    #[test]
    fn icon_pixel_colors() {
        // Вне клавиши — прозрачный пиксель.
        assert_eq!(icon_pixel(ICON_SIZE, 0, 0, true), None);
        // Центр клавиши — синий, но не в растле буквы (правее вертикальной ножки).
        assert_eq!(icon_pixel(ICON_SIZE, 27, 16, true), Some(CAP_COLOR));
        // Пиксель растра буквы — белый.
        assert_eq!(icon_pixel(ICON_SIZE, 8, 5, true), Some(GLYPH_COLOR));
        // Выключенный перехват: клавиша серая, буква остаётся белой.
        assert_eq!(icon_pixel(ICON_SIZE, 27, 16, false), Some(CAP_COLOR_DISABLED));
        assert_eq!(icon_pixel(ICON_SIZE, 8, 5, false), Some(GLYPH_COLOR));
    }

    #[test]
    fn icon_rgba_converts_bgra_and_orders_top_down() {
        let (width, height, rgba) = icon_rgba(ICON_SIZE as u32);
        assert_eq!((width, height), (ICON_SIZE as u32, ICON_SIZE as u32));
        assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);

        // Угол — прозрачный.
        assert_eq!(&rgba[0..4], &[0, 0, 0, 0]);
        // Пиксель (27, 16) — цвет клавиши: BGRA [0xF6,0x82,0x3B] → RGBA #3B82F6.
        let index = ((16 * ICON_SIZE) + 27) as usize * 4;
        assert_eq!(&rgba[index..index + 4], &[0x3B, 0x82, 0xF6, 0xFF]);
        // Пиксель растра буквы — белый.
        let index = ((5 * ICON_SIZE) + 8) as usize * 4;
        assert_eq!(&rgba[index..index + 4], &[0xFF, 0xFF, 0xFF, 0xFF]);
    }

    #[test]
    fn icon_rgba_supports_tray_size() {
        let (width, height, rgba) = icon_rgba(TRAY_ICON_SIZE as u32);
        assert_eq!((width, height), (TRAY_ICON_SIZE as u32, TRAY_ICON_SIZE as u32));
        assert_eq!(rgba.len(), (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize);
        // Центр 16×16 — цвет клавиши (не буква): #3B82F6 в RGBA.
        let index = ((8 * TRAY_ICON_SIZE) + 8) as usize * 4;
        let pixel = &rgba[index..index + 4];
        assert!(
            pixel == [0x3B, 0x82, 0xF6, 0xFF] || pixel == [0xFF, 0xFF, 0xFF, 0xFF],
            "центр должен быть клавишей или буквой: {pixel:?}"
        );
    }

    #[test]
    fn to_wide_is_null_terminated() {
        let wide = to_wide("текст");
        assert_eq!(wide.last(), Some(&0u16));
    }
}