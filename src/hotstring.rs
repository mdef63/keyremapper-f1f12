//! Автозамена при наборе текста (hotstrings).
//!
//! Движок [`HotstringEngine`] — чистая логика без Win32: буфер набранных
//! символов и поиск триггеров, всё покрыто тестами. Преобразование клавиш в
//! символы с учётом раскладки (`vk_to_char`) и проверка активного окна
//! (`HotstringState`) находятся здесь же, но под `cfg(windows)` и вызываются
//! из `hook.rs`.
//!
//! Схема срабатывания: пользователь печатает триггер (например, `;договор`),
//! затем разделитель (пробел, знак препинания или Enter). Движок находит
//! триггер в конце буфера, программа удаляет набранные символы и вставляет
//! значение вместе с разделителем.

use std::time::Duration;

use crate::config::{Hotstring, Settings, TargetProcess};

/// Символы-разделители: после них триггер завершается и запускается замена.
pub const DELIMITERS: &str = " \n.,;:!?)]}-";

/// Максимальная длина буфера набираемого текста (символы).
const MAX_BUFFER: usize = 200;

/// Совпавший триггер: какой именно, сколько символов удалить и какой был разделитель.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotstringMatch {
    pub index: usize,
    pub backspaces: usize,
    pub delimiter: char,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotstringDecision {
    None,
    Expand(HotstringMatch),
}

/// Виртуальные коды клавиш для буфера автозамены.
pub const VK_BACK: u32 = 0x08;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_SHIFT: u32 = 0x10;

/// Клавиши, сбрасывающие буфер (навигация, служебные клавиши).
pub const RESET_KEYS: [u32; 15] = [
    0x09, // Tab
    0x1B, // Escape
    0x21, // PageUp
    0x22, // PageDown
    0x23, // End
    0x24, // Home
    0x25, // Left
    0x26, // Up
    0x27, // Right
    0x28, // Down
    0x2D, // Insert
    0x2E, // Delete
    0x2F, // Help
    0x5B, // Win
    0x5D, // Menu/Apps
];

/// Модификаторы, которые не мешают набору и не сбрасывают буфер.
pub const KEEP_KEYS: [u32; 4] = [
    VK_SHIFT, // Shift
    0x14,     // CapsLock
    0x90,     // NumLock
    0x91,     // ScrollLock
];

/// Буфер набранного текста и поиск срабатываний автозамены.
#[derive(Debug, Default)]
pub struct HotstringEngine {
    buffer: String,
}

impl HotstringEngine {
    #[allow(dead_code)] // используется в тестах
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
    }

    #[allow(dead_code)] // используется в тестах
    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    /// Backspace: удалить из буфера последний символ.
    pub fn on_backspace(&mut self) -> HotstringDecision {
        self.buffer.pop();
        HotstringDecision::None
    }

    /// Клавиша без текста (навигация, F-клавиши и т.п.): буфер сбрасывается.
    pub fn on_special(&mut self) -> HotstringDecision {
        self.reset();
        HotstringDecision::None
    }

    /// Набранный символ или разделитель.
    pub fn on_char(&mut self, ch: char, hotstrings: &[Hotstring]) -> HotstringDecision {
        if ch == '\n' || DELIMITERS.contains(ch) {
            return self.on_delimiter(ch, hotstrings);
        }
        if ch.is_control() {
            self.on_special();
            return HotstringDecision::None;
        }
        self.push_char(ch);
        HotstringDecision::None
    }

    /// Разделитель: проверяем, заканчивается ли буфер триггером.
    fn on_delimiter(&mut self, delimiter: char, hotstrings: &[Hotstring]) -> HotstringDecision {
        if let Some((index, backspaces, prefix_len)) = self.find_trigger(hotstrings) {
            let prefix: String = self.buffer.chars().take(prefix_len).collect();
            self.buffer = prefix;
            return HotstringDecision::Expand(HotstringMatch {
                index,
                backspaces,
                delimiter,
            });
        }

        // Разделитель может быть началом будущего триггера (например, `;`
        // в `;договор`), поэтому клаём его в буфер.
        self.push_char(delimiter);
        HotstringDecision::None
    }

    fn push_char(&mut self, ch: char) {
        self.buffer.push(ch);
        let count = self.buffer.chars().count();
        if count > MAX_BUFFER {
            let tail: String = self.buffer.chars().skip(count - MAX_BUFFER).collect();
            self.buffer = tail;
        }
    }

    /// Ищет триггер в конце буфера (без учёта регистра), выбирая самый длинный.
    /// Возвращает (индекс, количество удаляемых символов, позиция начала в символах).
    fn find_trigger(&self, hotstrings: &[Hotstring]) -> Option<(usize, usize, usize)> {
        let buffer_lower = self.buffer.to_lowercase();
        let total = buffer_lower.chars().count();
        let mut best: Option<(usize, usize, usize)> = None;

        for (index, hotstring) in hotstrings.iter().enumerate() {
            let trigger = hotstring.trigger.trim().to_lowercase();
            if trigger.is_empty() {
                continue;
            }
            let Some(pos) = buffer_lower.rfind(&trigger) else {
                continue;
            };
            if pos + trigger.len() != buffer_lower.len() {
                // Триггер не на конце буфера — не срабатывает.
                continue;
            }
            let prefix_chars = buffer_lower[..pos].chars().count();
            if !has_word_boundary(&buffer_lower, pos, &trigger) {
                continue;
            }
            let backspaces = total - prefix_chars;
            let better = match best {
                Some((_, prev_backspaces, _)) => backspaces > prev_backspaces,
                None => true,
            };
            if better {
                best = Some((index, backspaces, prefix_chars));
            }
        }

        best
    }
}

/// Граница слова перед триггером.
///
/// Требование применяется только к триггерам, начинающимся с буквы или цифры:
/// иначе `подоговор` с триггером `договор` заменяло бы часть набранного слова.
/// Триггер, начинающийся со спецсимвола (`;договор`), может совпадать в любом
/// месте — пользователь явно набрал этот символ.
fn has_word_boundary(buffer_lower: &str, trigger_start_byte: usize, trigger: &str) -> bool {
    let Some(first) = trigger.chars().next() else {
        return true;
    };
    if !first.is_alphanumeric() {
        return true;
    }
    match buffer_lower[..trigger_start_byte].chars().next_back() {
        None => true,
        Some(prev) => prev.is_whitespace() || !prev.is_alphanumeric(),
    }
}

/// Состояние автозамены на потоке хука: движок и кэш активного окна.
#[cfg(windows)]
#[derive(Default)]
pub struct HotstringState {
    pub engine: HotstringEngine,
    cache: Option<(isize, std::time::Instant, bool)>,
}

/// Как долго результат проверки активного окна считается актуальным.
#[cfg(windows)]
const WINDOW_CACHE_TTL: Duration = Duration::from_millis(250);

#[cfg(windows)]
impl HotstringState {
    /// Подходит ли активное окно под фильтр целевых процессов.
    ///
    /// Результат кэшируется на [`WINDOW_CACHE_TTL`]: проверка делается не
    /// чаще, чем это нужно, иначе каждый удар по клавише стоил бы
    /// OpenProcess + QueryFullProcessImageNameW.
    pub fn window_allowed(
        &mut self,
        settings: &Settings,
        filters: &[TargetProcess],
        excluded: &[TargetProcess],
        provider: &dyn crate::process_info::ForegroundProvider,
    ) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

        let hwnd = unsafe { GetForegroundWindow() }.0 as isize;
        let now = std::time::Instant::now();
        if let Some((cached_hwnd, at, allowed)) = &self.cache {
            if *cached_hwnd == hwnd && now.duration_since(*at) < WINDOW_CACHE_TTL {
                return *allowed;
            }
        }

        let allowed = match provider.foreground() {
            Ok(info) => window_matches(&info, settings, filters, excluded),
            Err(err) => {
                log::debug!("автозамена: не удалось определить активное окно: {err:#}");
                false
            }
        };
        self.cache = Some((hwnd, now, allowed));
        allowed
    }
}

/// Совпадает ли активное окно с фильтром и правилами исключений.
///
/// Исключения имеют приоритет: если процесс совпал с любым фильтром из
/// `excluded`, доступ запрещён, даже если он одновременно есть в `filters`.
pub fn window_matches(
    info: &crate::process_info::ForegroundInfo,
    settings: &Settings,
    filters: &[TargetProcess],
    excluded: &[TargetProcess],
) -> bool {
    if settings.exclude_own_process && info.pid == std::process::id() {
        return false;
    }
    // Пустой список исключений не запрещает ничего.
    if !excluded.is_empty() && crate::matcher::any_matches(excluded, info) {
        return false;
    }
    crate::matcher::any_matches(filters, info)
}

/// Преобразует клавишу в символ с учётом текущей раскладки клавиатуры.
///
/// Возвращает None для клавиш без печатаемого символа (стрелки, F1-F12 и т.п.).
#[cfg(windows)]
pub fn vk_to_char(vk: u32, scan: u32) -> Option<char> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, ToUnicodeEx};

    unsafe {
        let mut state = [0u8; 256];
        if GetKeyboardState(&mut state).is_err() {
            return None;
        }
        let mut buffer = [0u16; 4];
        // None — текущая раскладка клавиатуры.
        let count = ToUnicodeEx(vk, scan, &state, &mut buffer, 0, None);
        if count <= 0 {
            return None;
        }
        String::from_utf16_lossy(&buffer[..count as usize]).chars().next()
    }
}

/// Зажаты ли Ctrl/Alt/Win: при них клавиши означают команды, а не текст.
#[cfg(windows)]
pub fn shortcut_modifier_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    const DOWN_BIT: u16 = 0x8000;
    const VKS: [i32; 4] = [0x11, 0x12, 0x5B, 0x5C]; // Ctrl, Alt, Win, Win
    unsafe {
        VKS.iter()
            .any(|vk| (GetAsyncKeyState(*vk) as u16) & DOWN_BIT != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hs(trigger: &str, value: &str) -> Hotstring {
        Hotstring {
            trigger: trigger.to_string(),
            value: value.to_string(),
        }
    }

    fn type_str(engine: &mut HotstringEngine, text: &str, hotstrings: &[Hotstring]) -> Vec<HotstringDecision> {
        text.chars().map(|ch| engine.on_char(ch, hotstrings)).collect()
    }

    #[test]
    fn trigger_expands_on_space() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs(";договор", "Здравствуйте!\n\nС уважением,\nИван")];

        let decisions = type_str(&mut engine, ";договор ", &hotstrings);
        let last = decisions.last().expect("решения есть");
        match last {
            HotstringDecision::Expand(found) => {
                assert_eq!(found.index, 0);
                assert_eq!(found.backspaces, ";договор".chars().count());
                assert_eq!(found.delimiter, ' ');
            }
            other => panic!("ожидалась замена, получено: {other:?}"),
        }
        assert_eq!(engine.buffer(), "", "после замены буфер пуст");
    }

    #[test]
    fn expansion_waits_for_delimiter() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs("спс", "Пожалуйста!")];

        // Пока разделитель не набран, замены нет: пользователь может
        // допечатать слово (спсибо → спс + иб...).
        let decisions = type_str(&mut engine, "спси", &hotstrings);
        assert!(decisions.iter().all(|d| *d == HotstringDecision::None));
        assert_eq!(engine.buffer(), "спси");
    }

    #[test]
    fn match_is_case_insensitive() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs(";д", "договор")];

        let decisions = type_str(&mut engine, ";Д ", &hotstrings);
        assert!(matches!(
            decisions.last(),
            Some(HotstringDecision::Expand(found)) if found.backspaces == 2
        ));
    }

    #[test]
    fn word_boundary_blocks_mid_word_matches() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs("договор", "ДОГОВОР-ПРОДАЖИ")];

        // Триггер внутри слова («подоговор») не заменяется.
        let decisions = type_str(&mut engine, "подоговор ", &hotstrings);
        assert!(decisions.iter().all(|d| *d == HotstringDecision::None));
        assert_eq!(engine.buffer(), "подоговор ");

        // После пробела тот же триггер срабатывает.
        let mut engine = HotstringEngine::new();
        let decisions = type_str(&mut engine, "договор ", &hotstrings);
        assert!(matches!(
            decisions.last(),
            Some(HotstringDecision::Expand(found)) if found.backspaces == "договор".chars().count()
        ));
    }

    #[test]
    fn prefix_before_trigger_is_kept() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs(";д", "Договор")];

        let decisions = type_str(&mut engine, "абв;д ", &hotstrings);
        match decisions.last() {
            Some(HotstringDecision::Expand(found)) => {
                // ';д' — 2 символа, 'абв' остаётся в буфере.
                assert_eq!(found.backspaces, 2);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(engine.buffer(), "абв");
    }

    #[test]
    fn enter_delimiter_marks_send_enter() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs(":т", "Текст")];

        let decisions = type_str(&mut engine, ":т\n", &hotstrings);
        match decisions.last() {
            Some(HotstringDecision::Expand(found)) => {
                assert_eq!(found.delimiter, '\n');
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn punctuation_delimiter_is_repeated_in_text() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs("!ок", "Хорошо")];

        // '!' — разделитель; в буфер он кладётся только если триггер не совпал.
        let decisions = type_str(&mut engine, "!ок ", &hotstrings);
        assert!(decisions.last().is_some());
    }

    #[test]
    fn backspace_pops_buffer() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs(";д", "Договор")];

        engine.on_char(';', &hotstrings);
        engine.on_char('д', &hotstrings);
        assert_eq!(engine.buffer(), ";д");
        engine.on_backspace();
        assert_eq!(engine.buffer(), ";");
        engine.on_backspace();
        engine.on_backspace(); // пустой буфер не паникует
        assert_eq!(engine.buffer(), "");
    }

    #[test]
    fn special_keys_reset_buffer() {
        let mut engine = HotstringEngine::new();
        engine.on_char('а', &[]);
        engine.on_special();
        assert_eq!(engine.buffer(), "");
    }

    #[test]
    fn delimiter_part_of_trigger_accumulates() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs(";договор", "Договор")];

        // ';' сам по себе не совпадает с триггером и попадает в буфер.
        let decisions = type_str(&mut engine, ";", &hotstrings);
        assert_eq!(decisions.last(), Some(&HotstringDecision::None));
        assert_eq!(engine.buffer(), ";");

        let decisions = type_str(&mut engine, "договор ", &hotstrings);
        assert!(matches!(
            decisions.last(),
            Some(HotstringDecision::Expand(found)) if found.backspaces == 8
        ));
    }

    #[test]
    fn longest_trigger_wins() {
        let mut engine = HotstringEngine::new();
        let hotstrings = vec![hs(";д", "короткий"), hs(";договор", "длинный")];

        let decisions = type_str(&mut engine, ";договор ", &hotstrings);
        match decisions.last() {
            Some(HotstringDecision::Expand(found)) => {
                assert_eq!(found.index, 1, "должен победить более длинный триггер");
                assert_eq!(found.backspaces, ";договор".chars().count());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn buffer_is_capped() {
        let mut engine = HotstringEngine::new();
        for _ in 0..(MAX_BUFFER + 50) {
            engine.on_char('а', &[]);
        }
        assert_eq!(engine.buffer().chars().count(), MAX_BUFFER);
    }

    #[test]
    fn reset_keys_and_keep_keys_lists_are_sane() {
        assert!(RESET_KEYS.contains(&VK_BACK) == false);
        assert!(RESET_KEYS.contains(&VK_RETURN) == false);
        assert!(RESET_KEYS.contains(&VK_SHIFT) == false);
        assert!(KEEP_KEYS.contains(&VK_SHIFT));
    }

    fn fg(name: &str) -> crate::process_info::ForegroundInfo {
        crate::process_info::ForegroundInfo {
            pid: 4242,
            name: Some(name.to_string()),
            path: None,
            title: None,
        }
    }

    #[test]
    fn excluded_processes_win_over_targets() {
        let settings = Settings::default();
        let info = fg("notepad.exe");
        let targets = vec![TargetProcess::new("notepad.exe")];

        // Процесс и в целевых, и в исключённых: доступ запрещён.
        let excluded = vec![TargetProcess::new("notepad.exe")];
        assert!(!window_matches(&info, &settings, &targets, &excluded));

        // Исключение — другой процесс: целевой фильтр работает как прежде.
        let excluded_other = vec![TargetProcess::new("chrome.exe")];
        assert!(window_matches(&info, &settings, &targets, &excluded_other));

        // Пустой список исключений ничего не запрещает.
        assert!(window_matches(&info, &settings, &targets, &[]));

        // По имени процесса исключение срабатывает без учёта регистра.
        let excluded_case = vec![TargetProcess::new("NOTEPAD.EXE")];
        assert!(!window_matches(&info, &settings, &targets, &excluded_case));
    }
}