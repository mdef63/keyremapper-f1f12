use anyhow::{Context, Result};
use enigo::{Direction, Enigo, Keyboard, Key, Settings};
use std::time::Duration;

/// Одно действие при вставке: текст, нажатие клавиши, сочетание
/// клавиш с модификаторами или пауза.
pub enum Action {
    Text(String),
    Key(Key),
    /// Сочетание: модификаторы зажимаются, клавиша нажимается,
    /// модификаторы отпускаются в обратном порядке.
    Hotkey(Vec<Key>, Key),
    Delay(Duration),
}

/// Ввод текста в активное окно приложения.
///
/// Основной способ — прямая печать через `enigo` (KEYEVENTF_UNICODE, поэтому
/// кириллица и прочие символы Unicode вводятся корректно). Если прямая печать
/// не удалась, используется буфер обмена как запасной вариант.
pub struct TextInjector {
    enigo: Enigo,
    delay: Duration,
}

impl TextInjector {
    /// Создаёт инжектор без задержки (максимальная скорость печати).
    #[allow(dead_code)]
    pub fn new() -> Result<Self> {
        Self::with_delay(Duration::ZERO)
    }

    pub fn with_delay(delay: Duration) -> Result<Self> {
        let enigo = Enigo::new(&Settings::default())
            .context("не удалось инициализировать ввод с клавиатуры (enigo)")?;
        Ok(Self { enigo, delay })
    }

    /// Вставляет текст. Многострочный текст разбивается на строки: между
    /// строками отправляется Enter.
    ///
    /// Разбиение обязательно: `enigo` на Windows прерывает ввод при встрече
    /// символа перевода строки или табуляции, поэтому их нужно отправлять
    /// отдельными нажатиями, а не в составе строки.
    pub fn insert(&mut self, text: &str) -> Result<()> {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");

        let result = self.insert_direct(&normalized);
        if result.is_err() {
            log::warn!("прямой ввод не удался, пробуем буфер обмена");
            return self.insert_via_clipboard(&normalized);
        }
        Ok(())
    }

    fn insert_direct(&mut self, text: &str) -> Result<()> {
        let mut buffer = String::new();

        for ch in text.chars() {
            match ch {
                '\n' => {
                    self.flush(&mut buffer)?;
                    self.tap(Key::Return)?;
                    self.sleep_if_needed();
                }
                '\t' => {
                    self.flush(&mut buffer)?;
                    self.tap(Key::Tab)?;
                    self.sleep_if_needed();
                }
                '\0' => {
                    // Нулевой байт не может быть введён как текст.
                }
                _ => buffer.push(ch),
            }
        }

        self.flush(&mut buffer)?;
        Ok(())
    }

    fn sleep_if_needed(&mut self) {
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
    }

    fn flush(&mut self, buffer: &mut String) -> Result<()> {
        if buffer.is_empty() {
            return Ok(());
        }
        let chunk = std::mem::take(buffer);
        self.enigo
            .text(&chunk)
            .with_context(|| "не удалось ввести текст в активное окно")?;
        Ok(())
    }

    fn tap(&mut self, key: Key) -> Result<()> {
        self.enigo
            .key(key, Direction::Click)
            .with_context(|| "не удалось отправить нажатие клавиши")?;
        Ok(())
    }

    /// Отправляет одиночное нажатие клавиши (Backspace, Enter и т.п.).
    pub fn press_key(&mut self, key: Key) -> Result<()> {
        self.tap(key)?;
        self.sleep_if_needed();
        Ok(())
    }

    /// Выполняет последовательность действий: текст печатается, клавиши
    /// нажимаются, паузы выдерживаются — по порядку.
    pub fn execute(&mut self, actions: &[Action]) -> Result<()> {
        for action in actions {
            match action {
                Action::Text(text) => self.insert(text)?,
                Action::Key(key) => self.press_key(*key)?,
                Action::Hotkey(modifiers, key) => self.press_hotkey(modifiers, *key)?,
                Action::Delay(duration) => std::thread::sleep(*duration),
            }
        }
        Ok(())
    }

    /// Отправляет сочетание клавиш: модификаторы зажимаются по порядку,
    /// клавиша нажимается, модификаторы отпускаются в обратном порядке.
    fn press_hotkey(&mut self, modifiers: &[Key], key: Key) -> Result<()> {
        for modifier in modifiers {
            self.enigo
                .key(*modifier, Direction::Press)
                .with_context(|| format!("не удалось зажать модификатор {modifier:?}"))?;
        }
        let result = self.tap(key);
        for modifier in modifiers.iter().rev() {
            // Отпускаем модификаторы даже после ошибки: иначе клавиша
            // осталась бы зажатой в активном окне.
            let _ = self.enigo.key(*modifier, Direction::Release);
        }
        result.with_context(|| format!("не удалось отправить {modifiers:?}+{key:?}"))?;
        self.sleep_if_needed();
        Ok(())
    }

    /// Копирует выделение в активном окне (Ctrl+C) и возвращает текст из
    /// буфера обмена, восстановив прежнее содержимое буфера.
    ///
    /// Ошибка копирования или чтения — `Err`: вызывающий код решает,
    /// что показывать (пустая строка и запись в журнал).
    pub fn copy_selection(&mut self) -> Result<String> {
        let mut clipboard = arboard::Clipboard::new()
            .context("не удалось получить доступ к буферу обмена")?;
        let saved: Option<String> = match clipboard.get_text() {
            Ok(prev) => Some(prev),
            Err(err) => {
                log::warn!("не удалось сохранить прежнее содержимое буфера обмена: {err}");
                None
            }
        };

        self.enigo
            .key(Key::Control, Direction::Press)
            .context("не удалось зажать Ctrl для копирования")?;
        self.enigo
            .key(Key::C, Direction::Click)
            .context("не удалось отправить Ctrl+C")?;
        self.enigo
            .key(Key::Control, Direction::Release)
            .context("не удалось отпустить Ctrl")?;

        // Пауза, чтобы целевое приложение успело записать выделение в буфер
        // (спецификация: 80–120 мс).
        std::thread::sleep(Duration::from_millis(100));

        let text = clipboard
            .get_text()
            .context("не удалось прочитать выделенный текст из буфера обмена")?;

        if let Some(prev) = saved {
            if let Err(err) = clipboard.set_text(prev) {
                log::warn!("не удалось восстановить прежнее содержимое буфера обмена: {err}");
            }
        }
        Ok(text)
    }

    /// Запасной вариант: записать текст в буфер обмена и отправить Ctrl+V.
    ///
    /// Прежнее содержимое буфера обмена сохраняется и восстанавливается после
    /// вставки. Если сохранить его не удалось (буфер пуст или недоступен для
    /// чтения), вставка всё равно выполняется, а потеря прежнего содержимого
    /// только логируется.
    fn insert_via_clipboard(&mut self, text: &str) -> Result<()> {
        let mut clipboard = arboard::Clipboard::new()
            .context("не удалось получить доступ к буферу обмена")?;

        // Пытаемся сохранить прежнее содержимое буфера обмена.
        let saved: Option<String> = match clipboard.get_text() {
            Ok(prev) => Some(prev),
            Err(err) => {
                log::warn!("не удалось сохранить прежнее содержимое буфера обмена: {err}");
                None
            }
        };

        clipboard
            .set_text(text.to_string())
            .context("не удалось записать текст в буфер обмена")?;

        self.enigo
            .key(Key::Control, Direction::Press)
            .context("не удалось зажать Ctrl")?;
        self.enigo
            .key(Key::V, Direction::Click)
            .context("не удалось отправить Ctrl+V")?;
        self.enigo
            .key(Key::Control, Direction::Release)
            .context("не удалось отпустить Ctrl")?;

        // Небольшая задержка, чтобы целевое приложение успело обработать вставку.
        std::thread::sleep(Duration::from_millis(100));

        // Восстанавливаем прежнее содержимое буфера, если оно было сохранено.
        let mut restored = false;
        if let Some(prev) = saved {
            match clipboard.set_text(prev) {
                Ok(()) => restored = true,
                Err(err) => {
                    log::warn!("не удалось восстановить прежнее содержимое буфера обмена: {err}");
                }
            }
        }

        if restored {
            log::warn!("текст вставлен через буфер обмена; прежнее содержимое восстановлено");
        } else {
            log::warn!("текст вставлен через буфер обмена");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_line_endings() {
        // Проверка самой нормализации без обращения к вводу.
        let raw = "первая\r\nвторая\rтретья";
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        assert_eq!(normalized, "первая\nвторая\nтретья");
    }

    #[test]
    fn injector_can_be_constructed() {
        // Конструктор не должен паниковать; в срезах без интерактивной
        // сессии он может вернуть ошибку, и это нормально.
        let _ = TextInjector::new();
    }

    #[test]
    fn clipboard_save_restore_logic_does_not_panic() {
        // Логика сохранения/восстановления буфера обмена не должна паниковать:
        // чтение и запись буфера могут завершаться ошибкой, но не паникой.
        let saved: Option<String> = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok());
        if let Some(prev) = saved {
            if let Ok(mut c) = arboard::Clipboard::new() {
                let _ = c.set_text(prev);
            }
        }
        // Конструктор не должен паниковать; в срезах без интерактивной
        // сессии он может вернуть ошибку, и это нормально.
        let _ = TextInjector::new();
    }
}