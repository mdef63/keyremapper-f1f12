use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context, Result};
#[cfg(not(windows))]
use rdev::{Event, EventType, Key};

use crate::config::{Config, KeyId, LoadOutcome, Remapping};
use crate::console;
use crate::datetime;
use crate::input::TextInjector;
use crate::matcher;
use crate::process_info::ForegroundProvider;

const WATCH_INTERVAL: Duration = Duration::from_millis(700);

/// Запускает глобальный перехват клавиш и обрабатывает нажатия до выхода.
///
/// При `minimized = true` сообщения в консоль не выводятся: программа
/// работает тихо (используется флагом `--minimized` и автозапуском).
pub fn run(
    config_path: &Path,
    watch_config: bool,
    minimized: bool,
    provider: Arc<dyn ForegroundProvider>,
) -> Result<()> {
    let config = load_config_or_report(config_path)?;
    crate::logging::apply(&config.settings.log_level);
    if !minimized {
        print_summary(config_path, &config);
    }

    let shared = Arc::new(RwLock::new(config));

    let watch_enabled = watch_config || snapshot_settings(&shared).reload_config_on_change;
    if watch_enabled {
        spawn_config_watcher(config_path.to_path_buf(), Arc::clone(&shared));
        log::info!("слежение за изменениями файла конфигурации включено");
    }

    let (sender, receiver) = mpsc::channel::<KeyId>();
    spawn_worker(Arc::clone(&shared), receiver, Arc::clone(&provider));

    if !minimized {
        console::print_line("");
        console::print_line("Перехват клавиш F1-F12 запущен.");
        console::print_line("Ctrl+Shift+F12 — включить/выключить перехват.");
        console::print_line("Ctrl+C игнорируется — программа продолжает работать.");
        console::print_line("Для выхода закройте окно или завершите процесс извне.");
        console::print_line(&format!(
            "Журнал: {}",
            crate::config::default_log_path().display()
        ));
    }
    log::info!(
        "перехват клавиш F1-F12 запущен{} (тихий режим)",
        if minimized { ", в фоне" } else { "" }
    );

    // Состояние перехвата: переключается горячей клавишей Ctrl+Shift+F12
    // прямо в колбэке хука. На не-Windows платформах не используется.
    let intercept_enabled = Arc::new(std::sync::atomic::AtomicBool::new(true));

    // На Windows перехватывает собственный low-level hook: он не только
    // наблюдает нажатие, но и подавляет его, чтобы активное окно не сработало
    // по собственной горячей клавише.
    #[cfg(windows)]
    {
        let config = Arc::clone(&shared);
        let provider = Arc::clone(&provider);
        return crate::kbdhook::run(
            move |key: KeyId| resolve_action(key, &config, provider.as_ref()).is_some(),
            sender,
            intercept_enabled,
        );
    }

    // На остальных платформах rdev только наблюдает и пропускает нажатия дальше;
    // переключение перехвата там недоступно.
    #[cfg(not(windows))]
    {
        let _ = intercept_enabled;
        rdev::listen(move |event: Event| {
            if let EventType::KeyPress(key) = event.event_type {
                if sender.send(key_id(key)).is_err() {
                    log::error!("рабочий поток обработки завершился, перехват остановлен");
                }
            }
        })
        .map_err(|err| anyhow::anyhow!("не удалось запустить перехват клавиш: {err:?}"))?;

        Ok(())
    }
}

/// Возвращает назначение, если нажатие должно быть обработано: клавише
/// назначено действие и активное окно подходит под фильтр целевых процессов.
fn resolve_action(
    key: KeyId,
    config: &RwLock<Config>,
    provider: &dyn ForegroundProvider,
) -> Option<Remapping> {
    let (remapping, settings, filters) = {
        // Защита от отравления блокировки: лучше работать с данными, чем падать.
        let guard = config.read().unwrap_or_else(|err| err.into_inner());
        (
            guard.remappings.get(&key).cloned(),
            guard.settings.clone(),
            guard.target_processes.clone(),
        )
    };

    let Some(remapping) = remapping else {
        log::debug!("{key}: действие не назначено");
        return None;
    };

    let foreground = match provider.foreground() {
        Ok(value) => value,
        Err(err) => {
            log::error!("{key}: не удалось определить активное окно: {err:#}");
            return None;
        }
    };
    log::debug!("{key}: активное окно — {}", foreground.describe());

    if settings.exclude_own_process && foreground.pid == std::process::id() {
        log::debug!("{key}: пропущено, активное окно принадлежит этой программе");
        return None;
    }

    if !matcher::any_matches(&filters, &foreground) {
        log::debug!("{key}: пропущено, процесс не входит в список целевых");
        return None;
    }

    Some(remapping)
}

/// Обработка одного нажатия. Ошибки только логируются, паники не происходит.
fn handle_keypress(
    key: KeyId,
    config: &RwLock<Config>,
    injector: &mut Option<TextInjector>,
    provider: &dyn ForegroundProvider,
) {
    let result = try_handle_keypress(key, config, injector, provider);
    if let Err(err) = result {
        log::error!("{key}: {err:#}");
    }
}

fn try_handle_keypress(
    key: KeyId,
    config: &RwLock<Config>,
    injector: &mut Option<TextInjector>,
    provider: &dyn ForegroundProvider,
) -> Result<()> {
    let Some(remapping) = resolve_action(key, config, provider) else {
        return Ok(());
    };

    let text = render_action(&remapping)?;

    if injector.is_none() {
        let delay_ms = {
            let guard = config.read().unwrap_or_else(|err| err.into_inner());
            guard.settings.typing_delay_ms
        };
        let delay = std::time::Duration::from_millis(delay_ms);
        match TextInjector::with_delay(delay) {
            Ok(value) => *injector = Some(value),
            Err(err) => {
                log::error!("ввод недоступен: {err:#}");
                return Ok(());
            }
        }
    }

    let Some(injector) = injector.as_mut() else {
        return Ok(());
    };

    injector.insert(&text)?;
    log::info!("{key}: вставлено — {}", shorten(&text, 60));
    Ok(())
}

fn render_action(remapping: &Remapping) -> Result<String> {
    match remapping {
        Remapping::Text { value } => Ok(value.clone()),
        Remapping::SpecialChar { value, .. } => Ok(value.clone()),
        Remapping::DateTime { format } => datetime::format_now(format),
    }
}

fn spawn_worker(
    shared: Arc<RwLock<Config>>,
    receiver: mpsc::Receiver<KeyId>,
    provider: Arc<dyn ForegroundProvider>,
) {
    std::thread::spawn(move || {
        let mut injector: Option<TextInjector> = None;
        for key in receiver {
            handle_keypress(key, &shared, &mut injector, provider.as_ref());
        }
        log::debug!("рабочий поток обработки клавиш завершён");
    });
}

fn spawn_config_watcher(config_path: PathBuf, shared: Arc<RwLock<Config>>) {
    std::thread::spawn(move || {
        let mut last_content = read_file_content(&config_path);
        loop {
            std::thread::sleep(WATCH_INTERVAL);

            let current = read_file_content(&config_path);
            if current == last_content {
                continue;
            }
            last_content = current;

            match Config::load_with_outcome(&config_path) {
                Ok(LoadOutcome::Loaded(config)) => {
                    match shared.write() {
                        Ok(mut guard) => *guard = config,
                        Err(err) => log::error!("не удалось обновить конфигурацию: {err}"),
                    }
                    log::info!("конфигурация перезагружена");
                }
                Ok(LoadOutcome::Missing) => {
                    log::warn!("файл конфигурации исчез, изменения пропущены");
                }
                Ok(LoadOutcome::Corrupted { error, backup }) => {
                    log::error!("конфигурация повреждена: {error}");
                    if let Some(path) = backup {
                        log::warn!("резервная копия сохранена: {}", path.display());
                    }
                }
                Err(err) => log::error!("не удалось прочитать конфигурацию: {err:#}"),
            }
        }
    });
}

fn read_file_content(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn snapshot_settings(shared: &RwLock<Config>) -> crate::config::Settings {
    shared
        .read()
        .map(|guard| guard.settings.clone())
        .unwrap_or_default()
}

fn load_config_or_report(config_path: &Path) -> Result<Config> {
    match Config::load_with_outcome(config_path)? {
        LoadOutcome::Loaded(config) => Ok(config),
        LoadOutcome::Missing => {
            let config = Config::default();
            Config::save_atomic(config_path, &config).with_context(|| {
                format!("не удалось создать конфигурацию {}", config_path.display())
            })?;
            log::info!("создан новый файл конфигурации: {}", config_path.display());
            Ok(config)
        }
        LoadOutcome::Corrupted { error, backup } => {
            let mut message = format!("файл конфигурации повреждён: {error}");
            match backup {
                Some(path) => {
                    message.push_str(&format!("\nРезервная копия сохранена: {}", path.display()));
                }
                None => message.push_str("\nРезервную копию создать не удалось."),
            }
            Err(anyhow::anyhow!(message))
        }
    }
}

fn print_summary(config_path: &Path, config: &Config) {
    console::print_line(&format!("Конфигурация: {}", config_path.display()));

    if config.is_global() {
        console::print_line("Целевые процессы: не заданы — срабатывает глобально.");
    } else {
        console::print_line("Целевые процессы:");
        for filter in &config.target_processes {
            console::print_line(&format!("  • {}", filter.describe()));
        }
    }

    if config.remappings.is_empty() {
        console::print_line(
            "Клавиши не настроены. Откройте настройку: пункт 1 в меню или `keyremapper configure`.",
        );
    } else {
        console::print_line("Назначенные клавиши:");
        for (key, remapping) in &config.remappings {
            console::print_line(&format!("  {key} — {}", remapping.describe()));
        }
    }
}

#[cfg(not(windows))]
fn key_id(key: Key) -> Option<KeyId> {
    match key {
        Key::F1 => Some(KeyId::F1),
        Key::F2 => Some(KeyId::F2),
        Key::F3 => Some(KeyId::F3),
        Key::F4 => Some(KeyId::F4),
        Key::F5 => Some(KeyId::F5),
        Key::F6 => Some(KeyId::F6),
        Key::F7 => Some(KeyId::F7),
        Key::F8 => Some(KeyId::F8),
        Key::F9 => Some(KeyId::F9),
        Key::F10 => Some(KeyId::F10),
        Key::F11 => Some(KeyId::F11),
        Key::F12 => Some(KeyId::F12),
        _ => None,
    }
}

fn shorten(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.replace('\n', "\\n");
    }
    let head: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head.replace('\n', "\\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn maps_all_function_keys() {
        for key in KeyId::ALL {
            let rdev_key = match key {
                KeyId::F1 => Key::F1,
                KeyId::F2 => Key::F2,
                KeyId::F3 => Key::F3,
                KeyId::F4 => Key::F4,
                KeyId::F5 => Key::F5,
                KeyId::F6 => Key::F6,
                KeyId::F7 => Key::F7,
                KeyId::F8 => Key::F8,
                KeyId::F9 => Key::F9,
                KeyId::F10 => Key::F10,
                KeyId::F11 => Key::F11,
                KeyId::F12 => Key::F12,
            };
            assert_eq!(key_id(rdev_key), Some(key));
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn ignores_non_function_keys() {
        assert_eq!(key_id(Key::Escape), None);
        assert_eq!(key_id(Key::Return), None);
        assert_eq!(key_id(Key::Space), None);
    }

    #[test]
    fn renders_text_and_special_char() {
        assert_eq!(
            render_action(&Remapping::Text {
                value: "раз\nдва".to_string()
            })
            .unwrap(),
            "раз\nдва"
        );
        assert_eq!(
            render_action(&Remapping::SpecialChar {
                value: "₽".to_string(),
                label: None,
            })
            .unwrap(),
            "₽"
        );
    }

    #[test]
    fn renders_datetime() {
        let rendered = render_action(&Remapping::DateTime {
            format: "%Y-%m-%d".to_string(),
        })
        .unwrap();
        assert_eq!(rendered.len(), 10);
    }

    #[test]
    fn invalid_datetime_format_returns_error() {
        let result = render_action(&Remapping::DateTime {
            format: "%Q".to_string(),
        });
        assert!(result.is_err(), "неверный формат должен возвращать ошибку");
    }

    #[test]
    fn shortens_long_text() {
        let long = "а".repeat(100);
        assert_eq!(shorten(&long, 10).chars().count(), 10);
        assert_eq!(shorten("abc", 10), "abc");
        assert_eq!(shorten("a\nb", 10), "a\\nb");
    }
}