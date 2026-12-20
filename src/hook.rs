use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result};
#[cfg(not(windows))]
use rdev::{Event, EventType, Key};

use crate::config::{Config, KeyId, LoadOutcome, Remapping, Step, StepKey};
use crate::console;
use crate::datetime;
use crate::hotstring::HotstringDecision;
use crate::input::{Action, TextInjector};
use crate::process_info::ForegroundProvider;

const WATCH_INTERVAL: Duration = Duration::from_millis(700);

/// Виртуальные коды клавиш VK_F1..VK_F12.
const VK_F1: u32 = 0x70;
const VK_F12: u32 = 0x7B;

/// Событие нажатия клавиши, доставляемое обработчику хука.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKeyDown {
    pub vk: u32,
    pub scan: u32,
}

/// Решение обработчика по нажатию клавиши.
pub enum RawDecision {
    /// Пропустить клавишу в активное окно.
    Pass,
    /// Подавить нажатие и обработать клавишу как переназначенную.
    Key(KeyId),
    /// Автозамена: удалить `backspaces` набранных символов и вставить `text`.
    Expand {
        backspaces: usize,
        text: String,
        send_enter: bool,
    },
}

/// Событие рабочего потока обработки.
pub enum HookEvent {
    /// Нажата клавиша F1-F12 с назначением.
    Key(KeyId),
    /// Сработала автозамена: стереть триггер и вставить текст.
    Hotstring {
        backspaces: usize,
        text: String,
        send_enter: bool,
    },
}

/// Сопоставляет виртуальный код клавиши с [`KeyId`].
fn vk_to_key_id(vk: u32) -> Option<KeyId> {
    if vk < VK_F1 || vk > VK_F12 {
        return None;
    }
    KeyId::from_index((vk - VK_F1) as usize)
}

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

    let (sender, receiver) = mpsc::channel::<HookEvent>();
    spawn_worker(Arc::clone(&shared), receiver, Arc::clone(&provider));

    if !minimized {
        console::print_line("");
        console::print_line("Перехват клавиш F1-F12 запущен.");
        console::print_line("Ctrl+Shift+F12 — включить/выключить перехват.");
        console::print_line("Значок в трее: правый клик — меню, двойной клик — переключить перехват.");
        console::print_line("Ctrl+C игнорируется — программа продолжает работать.");
        console::print_line("Для выхода используйте меню значка в трее или завершите процесс извне.");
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
    // в колбэке хука и значком в трее. На не-Windows платформах не используется.
    let intercept_enabled = Arc::new(std::sync::atomic::AtomicBool::new(true));

    // На Windows перехватывает собственный low-level hook: он не только
    // наблюдает нажатие, но и подавляет его, чтобы активное окно не сработало
    // по собственной горячей клавише. Решения по клавишам принимает
    // `raw_key_handler`: переназначение F1-F12 и автозамена (hotstrings).
    #[cfg(windows)]
    {
        let config = Arc::clone(&shared);
        let provider = Arc::clone(&provider);
        let hotstring_state = Arc::new(Mutex::new(crate::hotstring::HotstringState::default()));
        return crate::kbdhook::run(
            move |raw: RawKeyDown| -> RawDecision {
                raw_key_handler(raw, &hotstring_state, &config, provider.as_ref())
            },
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
                if let Some(key) = key_id(key) {
                    if sender.send(HookEvent::Key(key)).is_err() {
                        log::error!("рабочий поток обработки завершился, перехват остановлен");
                    }
                }
            }
        })
        .map_err(|err| anyhow::anyhow!("не удалось запустить перехват клавиш: {err:?}"))?;

        Ok(())
    }
}

/// Решение по одному нажатию: F1-F12 (переназначение) и автозамена.
#[cfg(windows)]
fn raw_key_handler(
    raw: RawKeyDown,
    hotstring_state: &Mutex<crate::hotstring::HotstringState>,
    config: &RwLock<Config>,
    provider: &dyn ForegroundProvider,
) -> RawDecision {
    let mut hs = hotstring_state
        .lock()
        .unwrap_or_else(|err| err.into_inner());

    // F1-F12: существующая логика переназначения.
    if let Some(key) = vk_to_key_id(raw.vk) {
        hs.engine.reset();
        drop(hs);
        return match resolve_action(key, config, provider) {
            Some(_) => RawDecision::Key(key),
            None => RawDecision::Pass,
        };
    }

    let guard = config.read().unwrap_or_else(|err| err.into_inner());
    if guard.hotstrings.is_empty() {
        hs.engine.reset();
        return RawDecision::Pass;
    }

    // Зажаты Ctrl/Alt/Win — это команда, а не текст.
    if crate::hotstring::shortcut_modifier_down() {
        hs.engine.on_special();
        return RawDecision::Pass;
    }

    if crate::hotstring::RESET_KEYS.contains(&raw.vk) {
        hs.engine.on_special();
        return RawDecision::Pass;
    }
    if crate::hotstring::KEEP_KEYS.contains(&raw.vk) {
        return RawDecision::Pass;
    }
    if raw.vk == crate::hotstring::VK_BACK {
        hs.engine.on_backspace();
        return RawDecision::Pass;
    }

    // Enter — разделитель, запускающий замену.
    let ch = if raw.vk == crate::hotstring::VK_RETURN {
        Some('\n')
    } else {
        crate::hotstring::vk_to_char(raw.vk, raw.scan)
    };
    let Some(ch) = ch else {
        hs.engine.on_special();
        return RawDecision::Pass;
    };

    // Автозамена работает только в целевых окнах.
    if !hs.window_allowed(&guard.settings, &guard.target_processes, provider) {
        hs.engine.reset();
        return RawDecision::Pass;
    }

    match hs.engine.on_char(ch, &guard.hotstrings) {
        HotstringDecision::None => RawDecision::Pass,
        HotstringDecision::Expand(found) => {
            let Some(hotstring) = guard.hotstrings.get(found.index) else {
                return RawDecision::Pass;
            };
            let base = crate::placeholders::expand(&hotstring.value, &guard.settings);
            let (text, send_enter) = if found.delimiter == '\n' {
                (base, true)
            } else {
                (format!("{base}{}", found.delimiter), false)
            };
            log::info!("автозамена: {} → {}", hotstring.trigger, shorten(&text, 40));
            RawDecision::Expand {
                backspaces: found.backspaces,
                text,
                send_enter,
            }
        }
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

    if !crate::hotstring::window_matches(&foreground, &settings, &filters) {
        log::debug!("{key}: пропущено, активное окно не подходит (фильтр процессов или своё окно)");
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

    let settings = snapshot_settings(config);
    let actions = render_actions(&remapping, &settings)?;

    if !ensure_injector(injector, config) {
        return Ok(());
    }
    let injector = injector.as_mut().expect("инжектор создан в ensure_injector");

    injector.execute(&actions)?;
    log::info!("{key}: выполнено — {}", shorten(&describe_actions(&actions), 60));
    Ok(())
}

/// Превращает назначение клавиши в последовательность действий ввода.
/// Текст проходит через подстановки %DATE%/%TIME%/%CLIPBOARD%.
fn render_actions(remapping: &Remapping, settings: &crate::config::Settings) -> Result<Vec<Action>> {
    match remapping {
        Remapping::Text { value } => Ok(vec![Action::Text(crate::placeholders::expand(value, settings))]),
        Remapping::SpecialChar { value, .. } => {
            Ok(vec![Action::Text(crate::placeholders::expand(value, settings))])
        }
        Remapping::DateTime { format } => Ok(vec![Action::Text(datetime::format_now(format)?)]),
        Remapping::Sequence { steps } => steps
            .iter()
            .map(|step| render_step(step, settings))
            .collect(),
    }
}

fn render_step(step: &Step, settings: &crate::config::Settings) -> Result<Action> {
    match step {
        Step::Text { value } => Ok(Action::Text(crate::placeholders::expand(value, settings))),
        Step::SpecialChar { value } => Ok(Action::Text(value.clone())),
        Step::DateTime { format } => Ok(Action::Text(datetime::format_now(format)?)),
        Step::Key { key } => Ok(Action::Key(match key {
            StepKey::Tab => enigo::Key::Tab,
            StepKey::Enter => enigo::Key::Return,
        })),
        Step::Delay { ms } => Ok(Action::Delay(Duration::from_millis(*ms))),
    }
}

/// Короткое описание выполненных действий для журнала.
fn describe_actions(actions: &[Action]) -> String {
    let joined: Vec<String> = actions
        .iter()
        .map(|action| match action {
            Action::Text(text) => text.replace('\n', "\\n"),
            Action::Key(key) => match *key {
                enigo::Key::Tab => "[Tab]".to_string(),
                enigo::Key::Return => "[Enter]".to_string(),
                _ => "[клавиша]".to_string(),
            },
            Action::Delay(duration) => format!("[пауза {} мс]", duration.as_millis()),
        })
        .collect();
    joined.join(" + ")
}

/// Лениво создаёт инжектор ввода с задержкой из настроек.
/// Возвращает false, если ввод недоступен (ошибка уже залогирована).
fn ensure_injector(injector: &mut Option<TextInjector>, config: &RwLock<Config>) -> bool {
    if injector.is_some() {
        return true;
    }
    let delay_ms = {
        let guard = config.read().unwrap_or_else(|err| err.into_inner());
        guard.settings.typing_delay_ms
    };
    match TextInjector::with_delay(Duration::from_millis(delay_ms)) {
        Ok(value) => {
            *injector = Some(value);
            true
        }
        Err(err) => {
            log::error!("ввод недоступен: {err:#}");
            false
        }
    }
}

fn spawn_worker(
    shared: Arc<RwLock<Config>>,
    receiver: mpsc::Receiver<HookEvent>,
    provider: Arc<dyn ForegroundProvider>,
) {
    std::thread::spawn(move || {
        let mut injector: Option<TextInjector> = None;
        for event in receiver {
            match event {
                HookEvent::Key(key) => {
                    handle_keypress(key, &shared, &mut injector, provider.as_ref());
                }
                HookEvent::Hotstring {
                    backspaces,
                    text,
                    send_enter,
                } => {
                    handle_hotstring(backspaces, &text, send_enter, &shared, &mut injector);
                }
            }
        }
        log::debug!("рабочий поток обработки клавиш завершён");
    });
}

/// Выполняет автозамену: стирает набранный триггер и вставляет текст.
fn handle_hotstring(
    backspaces: usize,
    text: &str,
    send_enter: bool,
    config: &RwLock<Config>,
    injector: &mut Option<TextInjector>,
) {
    let result = (|| -> Result<()> {
        if !ensure_injector(injector, config) {
            return Ok(());
        }
        let injector = injector.as_mut().expect("инжектор создан в ensure_injector");

        let mut actions: Vec<Action> = Vec::with_capacity(backspaces + 2);
        for _ in 0..backspaces {
            actions.push(Action::Key(enigo::Key::Backspace));
        }
        actions.push(Action::Text(text.to_string()));
        if send_enter {
            actions.push(Action::Key(enigo::Key::Return));
        }
        injector.execute(&actions)
    })();

    if let Err(err) = result {
        log::error!("автозамена: {err:#}");
    }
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
            if let Remapping::Sequence { steps } = remapping {
                console::print_line(&format!("  {key} — последовательность (шагов: {}):", steps.len()));
                for (i, step) in steps.iter().enumerate() {
                    console::print_line(&format!("    {}. {}", i + 1, step.describe()));
                }
            } else {
                console::print_line(&format!("  {key} — {}", remapping.describe()));
            }
        }
    }

    if config.hotstrings.is_empty() {
        console::print_line("Автозамена (hotstrings) не настроена.");
    } else {
        console::print_line(&format!(
            "Строк автозамены: {} (триггер + разделитель → вставка).",
            config.hotstrings.len()
        ));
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

    #[test]
    fn maps_function_key_codes() {
        for (index, key) in KeyId::ALL.iter().enumerate() {
            assert_eq!(vk_to_key_id(VK_F1 + index as u32), Some(*key));
        }
    }

    #[test]
    fn ignores_other_codes() {
        assert_eq!(vk_to_key_id(VK_F1 - 1), None);
        assert_eq!(vk_to_key_id(VK_F12 + 1), None);
        // VK_ESCAPE и прочие клавиши вне диапазона F1-F12.
        assert_eq!(vk_to_key_id(0x1B), None);
        assert_eq!(vk_to_key_id(0x41), None);
    }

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

    fn settings() -> crate::config::Settings {
        crate::config::Settings::default()
    }

    fn text_of(actions: &[Action]) -> String {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("+")
    }

    #[test]
    fn renders_text_and_special_char() {
        let actions = render_actions(
            &Remapping::Text {
                value: "раз\nдва".to_string(),
            },
            &settings(),
        )
        .unwrap();
        assert_eq!(text_of(&actions), "раз\nдва");

        let actions = render_actions(
            &Remapping::SpecialChar {
                value: "₽".to_string(),
                label: None,
            },
            &settings(),
        )
        .unwrap();
        assert_eq!(text_of(&actions), "₽");
    }

    #[test]
    fn renders_datetime() {
        let actions = render_actions(
            &Remapping::DateTime {
                format: "%Y-%m-%d".to_string(),
            },
            &settings(),
        )
        .unwrap();
        assert_eq!(text_of(&actions).len(), 10);
    }

    #[test]
    fn invalid_datetime_format_returns_error() {
        let result = render_actions(
            &Remapping::DateTime {
                format: "%Q".to_string(),
            },
            &settings(),
        );
        assert!(result.is_err(), "неверный формат должен возвращать ошибку");
    }

    #[test]
    fn renders_sequence_with_keys_and_delays() {
        let actions = render_actions(
            &Remapping::Sequence {
                steps: vec![
                    Step::Text { value: "Иван".to_string() },
                    Step::Key { key: StepKey::Tab },
                    Step::Text { value: "иванов@example.com".to_string() },
                    Step::Key { key: StepKey::Enter },
                    Step::Delay { ms: 50 },
                ],
            },
            &settings(),
        )
        .unwrap();

        assert_eq!(actions.len(), 5);
        assert_eq!(text_of(&actions), "Иван+иванов@example.com");
        assert!(matches!(actions[1], Action::Key(k) if k == enigo::Key::Tab));
        assert!(matches!(actions[3], Action::Key(k) if k == enigo::Key::Return));
        assert!(matches!(actions[4], Action::Delay(d) if d == std::time::Duration::from_millis(50)));
    }

    #[test]
    fn sequence_text_gets_placeholders() {
        let actions = render_actions(
            &Remapping::Sequence {
                steps: vec![Step::Text { value: "Отчёт за %DATE%".to_string() }],
            },
            &settings(),
        )
        .unwrap();
        assert!(!text_of(&actions).contains("%DATE%"));
    }

    #[test]
    fn describes_actions_for_log() {
        let actions = vec![
            Action::Text("Иван".to_string()),
            Action::Key(enigo::Key::Tab),
            Action::Delay(std::time::Duration::from_millis(50)),
        ];
        let described = describe_actions(&actions);
        assert!(described.contains("Иван"), "{described}");
        assert!(described.contains("[Tab]"), "{described}");
        assert!(described.contains("пауза 50 мс"), "{described}");
    }

    #[test]
    fn shortens_long_text() {
        let long = "а".repeat(100);
        assert_eq!(shorten(&long, 10).chars().count(), 10);
        assert_eq!(shorten("abc", 10), "abc");
        assert_eq!(shorten("a\nb", 10), "a\\nb");
    }
}