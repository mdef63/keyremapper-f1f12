use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
#[cfg(not(windows))]
use rdev::{Event, EventType, Key};

use crate::config::{Config, KeyId, LoadOutcome, ProfileRule, Remapping, Step};
use crate::console;
use crate::datetime;
use crate::hotkey::{HotkeySpec, parse_hotkey};
use crate::hotstring::HotstringDecision;
use crate::input::{Action, TextInjector};
use crate::process_info::{ForegroundInfo, ForegroundProvider};

const WATCH_INTERVAL: Duration = Duration::from_millis(700);

/// Виртуальные коды клавиш VK_F1..VK_F12.
const VK_F1: u32 = 0x70;
const VK_F12: u32 = 0x7B;

/// Событие нажатия клавиши, доставляемое обработчику хука.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKeyDown {
    pub vk: u32,
    pub scan: u32,
    /// Автоповтор: клавиша удерживается (система досылает нажатия).
    pub repeat: bool,
}

/// Учёт зажатых клавиш для распознавания автоповтора (чистая логика).
#[derive(Debug, Default)]
pub struct PressedKeys {
    keys: std::collections::HashSet<u32>,
}

impl PressedKeys {
    /// Клавиша нажата. Возвращает true, если она уже была зажата —
    /// значит, это автоповтор, а не новое нажатие.
    pub fn on_down(&mut self, vk: u32) -> bool {
        !self.keys.insert(vk)
    }

    /// Клавиша отпущена: убираем из учёта.
    pub fn on_up(&mut self, vk: u32) {
        self.keys.remove(&vk);
    }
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

    // Горячая клавиша переключения перехвата: разбирается при старте и
    // обновляется при каждой перезагрузке конфигурации.
    let settings_snapshot = snapshot_settings(&shared);
    let hotkey_spec = Arc::new(RwLock::new(parse_hotkey_spec(
        &settings_snapshot.toggle_hotkey,
    )));
    let tray_notifications = Arc::new(std::sync::atomic::AtomicBool::new(
        settings_snapshot.tray_notifications,
    ));
    drop(settings_snapshot);

    let watch_enabled = watch_config || snapshot_settings(&shared).reload_config_on_change;
    if watch_enabled {
        spawn_config_watcher(
            config_path.to_path_buf(),
            Arc::clone(&shared),
            Arc::clone(&hotkey_spec),
            Arc::clone(&tray_notifications),
        );
        log::info!("слежение за изменениями файла конфигурации включено");
    }

    #[cfg(windows)]
    spawn_reload_listener(
        config_path.to_path_buf(),
        Arc::clone(&shared),
        Arc::clone(&hotkey_spec),
        Arc::clone(&tray_notifications),
    );

    // Привязка профилей к приложениям: при смене активного окна
    // конфигурация переключается на профиль из `settings.profile_rules`.
    spawn_profile_watcher(
        config_path.to_path_buf(),
        Arc::clone(&shared),
        Arc::clone(&hotkey_spec),
        Arc::clone(&tray_notifications),
        Arc::clone(&provider),
    );

    let (sender, receiver) = mpsc::channel::<HookEvent>();
    spawn_worker(Arc::clone(&shared), receiver, Arc::clone(&provider));

    if !minimized {
        console::print_line("");
        console::print_line("Перехват клавиш F1-F12 запущен.");
        console::print_line(&format!(
            "{} — включить/выключить перехват.",
            hotkey_spec
                .read()
                .map(|spec| spec.label())
                .unwrap_or_else(|err| err.into_inner().label())
        ));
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
            Arc::clone(&hotkey_spec),
            Arc::clone(&tray_notifications),
            config_path.to_path_buf(),
        );
    }

    // На остальных платформах rdev только наблюдает и пропускает нажатия дальше;
    // переключение перехвата там недоступно.
    #[cfg(not(windows))]
    {
        let _ = intercept_enabled;
        let _ = hotkey_spec;
        let _ = tray_notifications;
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

/// Разбирает строку горячей клавиши; при ошибке возвращается клавиша
/// по умолчанию (конфиг при этом не проходит валидацию, но запуск
/// перехвата не должен падать).
fn parse_hotkey_spec(value: &str) -> HotkeySpec {
    parse_hotkey(value).unwrap_or_else(|err| {
        log::warn!(
            "не удалось разобрать горячую клавишу {value:?}: {err}; используется {}",
            crate::hotkey::DEFAULT_TOGGLE_HOTKEY
        );
        parse_hotkey(crate::hotkey::DEFAULT_TOGGLE_HOTKEY)
            .expect("клавиша по умолчанию заведомо корректна")
    })
}

/// Перечитывает конфигурацию и обновляет горячую клавишу переключения.
fn reload_config(
    config_path: &Path,
    shared: &RwLock<Config>,
    hotkey_spec: &RwLock<HotkeySpec>,
    tray_notifications: &std::sync::atomic::AtomicBool,
) {
    match Config::load_with_outcome(config_path) {
        Ok(LoadOutcome::Loaded(config)) => {
            let notifications = config.settings.tray_notifications;
            let toggle_hotkey = config.settings.toggle_hotkey.clone();
            match shared.write() {
                Ok(mut guard) => *guard = config,
                Err(err) => {
                    log::error!("не удалось обновить конфигурацию: {err}");
                }
            }
            let parsed = parse_hotkey_spec(&toggle_hotkey);
            *hotkey_spec
                .write()
                .unwrap_or_else(|err| err.into_inner()) = parsed;
            tray_notifications.store(notifications, std::sync::atomic::Ordering::Relaxed);
            log::info!("конфигурация перезагружена");
        }
        Ok(LoadOutcome::Missing) => {
            log::warn!("файл конфигурации исчез, изменения пропущены");
        }
        Ok(LoadOutcome::Invalid { error }) => {
            // Файл не переименовываем: текущая конфигурация остаётся.
            log::error!("конфигурация не прошла проверку: {error}");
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

/// Поток, ожидающий событие перезагрузки из GUI (сохранение без перезапуска).
#[cfg(windows)]
fn spawn_reload_listener(
    config_path: PathBuf,
    shared: Arc<RwLock<Config>>,
    hotkey_spec: Arc<RwLock<HotkeySpec>>,
    tray_notifications: Arc<std::sync::atomic::AtomicBool>,
) {
    let Some(handle) = crate::single_instance::create_reload_event() else {
        log::warn!("событие перезагрузки конфигурации не создано, перезапуск только через watcher");
        return;
    };
    // HANDLE не `Send` (сырой указатель), поэтому обёрнут в локальную обёртку:
    // дескриптор принадлежит процессу, поток только ждёт сигнала.
    // Метод `raw()` важен: прямой доступ к полю `handle.0` заставил бы
    // замыкание захватить само поле (а не обёртку) — снова не-Send.
    struct SendHandle(windows::Win32::Foundation::HANDLE);
    unsafe impl Send for SendHandle {}
    impl SendHandle {
        fn raw(&self) -> windows::Win32::Foundation::HANDLE {
            self.0
        }
    }
    let handle = SendHandle(handle);
    std::thread::spawn(move || {
        log::debug!("поток ожидания события перезагрузки запущен");
        while crate::single_instance::wait_reload(handle.raw()) {
            reload_config(
                &config_path,
                &shared,
                &hotkey_spec,
                &tray_notifications,
            );
        }
        log::warn!("ожидание события перезагрузки завершилось с ошибкой, поток остановлен");
    });
}

/// Выбирает профиль для активного окна: побеждает первое правило, фильтр
/// которого совпал с окном. `None` — совпадений нет (базовая конфигурация).
/// Чистая функция: без Win32, тестируется напрямую.
pub fn select_profile(info: &ForegroundInfo, rules: &[ProfileRule]) -> Option<String> {
    for rule in rules {
        if crate::matcher::any_matches(std::slice::from_ref(&rule.process), info) {
            return Some(rule.profile.clone());
        }
    }
    None
}

/// Профиль наследует правила привязки из базовой конфигурации,
/// чтобы после его применения `profile_rules` не исчезали.
fn inherit_base_rules(is_profile: bool, mut config: Config, base_rules: &[ProfileRule]) -> Config {
    if is_profile {
        config.settings.profile_rules = base_rules.to_vec();
    }
    config
}

/// Применяет загруженную конфигурацию к работающему перехвату: заменяет
/// общий конфиг и обновляет горячую клавишу с уведомлениями трея.
fn apply_config(
    config: Config,
    shared: &RwLock<Config>,
    hotkey_spec: &RwLock<HotkeySpec>,
    tray_notifications: &std::sync::atomic::AtomicBool,
) {
    let notifications = config.settings.tray_notifications;
    let toggle_hotkey = config.settings.toggle_hotkey.clone();
    match shared.write() {
        Ok(mut guard) => *guard = config,
        Err(err) => log::error!("не удалось обновить конфигурацию: {err}"),
    }
    let parsed = parse_hotkey_spec(&toggle_hotkey);
    *hotkey_spec.write().unwrap_or_else(|err| err.into_inner()) = parsed;
    tray_notifications.store(notifications, std::sync::atomic::Ordering::Relaxed);
}

/// Читает базовый файл конфигурации; ошибки — текстом для журнала потока.
fn load_base(config_path: &Path) -> Result<Config> {
    match Config::load_with_outcome(config_path) {
        Ok(LoadOutcome::Loaded(config)) => Ok(config),
        Ok(LoadOutcome::Missing) => Err(anyhow::anyhow!("файл конфигурации исчез")),
        Ok(LoadOutcome::Invalid { error }) => {
            Err(anyhow::anyhow!("конфигурация не прошла проверку: {error}"))
        }
        Ok(LoadOutcome::Corrupted { error, .. }) => {
            Err(anyhow::anyhow!("конфигурация повреждена: {error}"))
        }
        Err(err) => Err(anyhow::anyhow!("не удалось прочитать конфигурацию: {err:#}")),
    }
}

/// Читает профиль с кэшем по времени изменения файла: пока файл не менялся,
/// повторное чтение не выполняется.
fn load_profile_cached(
    config_path: &Path,
    name: &str,
    cache: &mut HashMap<String, (SystemTime, Config)>,
) -> Result<Config> {
    let path = Config::profile_path_near(config_path, name);
    let mtime = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok();
    if let (Some(mtime), Some((cached_mtime, cached))) = (mtime, cache.get(name)) {
        if *cached_mtime == mtime {
            return Ok(cached.clone());
        }
    }
    let config = match Config::load_with_outcome(&path) {
        Ok(LoadOutcome::Loaded(config)) => config,
        Ok(LoadOutcome::Missing) => {
            cache.remove(name);
            return Err(anyhow::anyhow!("файл профиля {name:?} не найден"));
        }
        Ok(LoadOutcome::Invalid { error }) => {
            cache.remove(name);
            return Err(anyhow::anyhow!(
                "профиль {name:?} не прошёл проверку: {error}"
            ));
        }
        Ok(LoadOutcome::Corrupted { error, .. }) => {
            cache.remove(name);
            return Err(anyhow::anyhow!("профиль {name:?} повреждён: {error}"));
        }
        Err(err) => {
            cache.remove(name);
            return Err(anyhow::anyhow!("не удалось прочитать профиль {name:?}: {err:#}"));
        }
    };
    if let Some(mtime) = mtime {
        cache.insert(name.to_string(), (mtime, config.clone()));
    }
    Ok(config)
}

/// Поток, наблюдающий за сменой активного окна и переключающий конфигурацию
/// по правилам `settings.profile_rules`.
///
/// Защита от циклов: переключение только при смене выбранного профиля;
/// неудачная загрузка не повторяется, пока выбор не изменится; серия
/// переключений без смены активного окна за пределом останавливает поток.
fn spawn_profile_watcher(
    config_path: PathBuf,
    shared: Arc<RwLock<Config>>,
    hotkey_spec: Arc<RwLock<HotkeySpec>>,
    tray_notifications: Arc<std::sync::atomic::AtomicBool>,
    provider: Arc<dyn ForegroundProvider>,
) {
    const POLL_INTERVAL: Duration = Duration::from_millis(500);
    /// Переключений без смены активного окна до остановки как цикла.
    const MAX_SAME_WINDOW_SWITCHES: u32 = 3;

    std::thread::spawn(move || {
        log::debug!("поток наблюдения за профилями запущен");
        // Применяемый профиль: `None` — базовая конфигурация.
        let mut current: Option<String> = None;
        // Последний неудачный выбор: не повторяем, пока он не изменится.
        let mut last_failed: Option<Option<String>> = None;
        // Кэш профилей: имя → (время изменения, конфигурация).
        let mut cache: HashMap<String, (SystemTime, Config)> = HashMap::new();
        let mut last_info: Option<ForegroundInfo> = None;
        let mut same_window_switches: u32 = 0;

        loop {
            std::thread::sleep(POLL_INTERVAL);

            let rules = match shared.read() {
                Ok(guard) => guard.settings.profile_rules.clone(),
                Err(err) => {
                    log::error!("не удалось прочитать правила профилей: {err}");
                    continue;
                }
            };
            if rules.is_empty() && current.is_none() {
                continue;
            }

            let info = match provider.foreground() {
                Ok(info) => info,
                // Активное окно недоступно (экран блокировки и т. п.):
                // пропускаем опрос, текущая конфигурация остаётся.
                Err(_) => continue,
            };
            let info_changed = last_info.as_ref() != Some(&info);
            let selected = select_profile(&info, &rules);
            last_info = Some(info.clone());

            if selected == current {
                last_failed = None;
                continue;
            }
            if last_failed.as_ref() == Some(&selected) {
                continue;
            }

            let loaded = match &selected {
                None => load_base(&config_path),
                Some(name) => load_profile_cached(&config_path, name, &mut cache),
            };
            match loaded {
                Ok(config) => {
                    let describe = info.describe();
                    // Профиль наследует правила из базовой конфигурации
                    // (сейчас в `shared` она), иначе после применения правила
                    // исчезли бы и переключение зациклилось бы база ↔ профиль.
                    let config = match &selected {
                        Some(_) => {
                            let base_rules = match shared.read() {
                                Ok(guard) => guard.settings.profile_rules.clone(),
                                Err(err) => err.into_inner().settings.profile_rules.clone(),
                            };
                            inherit_base_rules(true, config, &base_rules)
                        }
                        None => config,
                    };
                    apply_config(config, &shared, &hotkey_spec, &tray_notifications);
                    match &selected {
                        None => log::info!("переключено на базовую конфигурацию (окно: {describe})"),
                        Some(name) => log::info!("переключено на профиль {name:?} (окно: {describe})"),
                    }
                    current = selected;
                    last_failed = None;
                    if info_changed {
                        same_window_switches = 0;
                    } else {
                        same_window_switches += 1;
                        if same_window_switches > MAX_SAME_WINDOW_SWITCHES {
                            log::error!(
                                "обнаружен цикл переключения профилей, автосмена остановлена до перезапуска"
                            );
                            break;
                        }
                    }
                }
                Err(err) => {
                    log::warn!("{err}; текущая конфигурация сохранена");
                    last_failed = Some(selected);
                }
            }
        }
        log::debug!("поток наблюдения за профилями остановлен");
    });
}

/// Решение по одному нажатию: F1-F12 (переназначение) и автозамена.
#[cfg(windows)]
fn raw_key_handler(
    raw: RawKeyDown,
    hotstring_state: &Mutex<crate::hotstring::HotstringState>,
    config: &RwLock<Config>,
    provider: &dyn ForegroundProvider,
) -> RawDecision {
    // Автоповтор: удержание клавиши не должно повторно выполнять
    // назначение (если это не отключено в настройках).
    if raw.repeat && snapshot_settings(config).ignore_repeat {
        return RawDecision::Pass;
    }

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

    // Автозамена работает только в целевых окнах (исключённые — никогда).
    if !hs.window_allowed(
        &guard.settings,
        &guard.target_processes,
        &guard.excluded_processes,
        provider,
    ) {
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
    let (remapping, settings, filters, excluded) = {
        // Защита от отравления блокировки: лучше работать с данными, чем падать.
        let guard = config.read().unwrap_or_else(|err| err.into_inner());
        (
            guard.remappings.get(&key).cloned(),
            guard.settings.clone(),
            guard.target_processes.clone(),
            guard.excluded_processes.clone(),
        )
    };

    // Клавиша из списка отключённых: назначение сохраняется, но не срабатывает.
    if !crate::config::is_key_enabled(key, &settings.disabled_keys) {
        log::debug!("{key}: клавиша отключена в настройках");
        return None;
    }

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

    if !crate::hotstring::window_matches(&foreground, &settings, &filters, &excluded) {
        log::debug!("{key}: пропущено, активное окно не подходит (фильтр процессов, исключение или своё окно)");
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

    if !ensure_injector(injector, config) {
        return Ok(());
    }
    let injector = injector.as_mut().expect("инжектор создан в ensure_injector");

    // %SELECTION%: до вставки копируем выделение и читаем его из буфера.
    let selection = if template_needs_selection(&remapping) {
        match injector.copy_selection() {
            Ok(text) => Some(text),
            Err(err) => {
                log::warn!("{key}: не удалось прочитать выделение: {err:#}; %SELECTION% останется пустым");
                None
            }
        }
    } else {
        None
    };

    let actions = render_actions_with(&remapping, &settings, selection.as_deref())?;

    // Пауза перед вставкой: активное окно успевает получить фокус.
    if settings.pre_insert_delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(settings.pre_insert_delay_ms));
    }

    injector.execute(&actions)?;
    log::info!("{key}: выполнено — {}", shorten(&describe_actions(&actions), 60));
    Ok(())
}

/// Содержит ли назначение шаблон с `%SELECTION%`.
fn template_needs_selection(remapping: &Remapping) -> bool {
    let texts: Vec<&str> = match remapping {
        Remapping::Text { value } | Remapping::SpecialChar { value, .. } => {
            vec![value.as_str()]
        }
        Remapping::Sequence { steps } => steps
            .iter()
            .filter_map(|step| match step {
                Step::Text { value } | Step::SpecialChar { value } => Some(value.as_str()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    texts
        .iter()
        .any(|text| text.contains(crate::placeholders::SELECTION_TOKEN))
}

/// Превращает назначение клавиши в последовательность действий ввода.
/// Текст проходит через подстановки %DATE%/%TIME%/%CLIPBOARD%/%SELECTION%.
pub(crate) fn render_actions(
    remapping: &Remapping,
    settings: &crate::config::Settings,
) -> Result<Vec<Action>> {
    render_actions_with(remapping, settings, None)
}

/// Тот же рендеринг с выделенным текстом для `%SELECTION%`.
fn render_actions_with(
    remapping: &Remapping,
    settings: &crate::config::Settings,
    selection: Option<&str>,
) -> Result<Vec<Action>> {
    match remapping {
        Remapping::Text { value } => Ok(vec![Action::Text(crate::placeholders::expand_with(
            value, settings, selection,
        ))]),
        Remapping::SpecialChar { value, .. } => {
            Ok(vec![Action::Text(crate::placeholders::expand_with(
                value, settings, selection,
            ))])
        }
        Remapping::DateTime { format } => Ok(vec![Action::Text(datetime::format_now(format)?)]),
        Remapping::Hotkey { modifiers, key } => Ok(vec![Action::Hotkey(
            modifiers.iter().map(|modifier| modifier.to_enigo()).collect(),
            key.to_enigo(),
        )]),
        Remapping::Sequence { steps } => steps
            .iter()
            .map(|step| render_step(step, settings, selection))
            .collect(),
    }
}

fn render_step(
    step: &Step,
    settings: &crate::config::Settings,
    selection: Option<&str>,
) -> Result<Action> {
    match step {
        Step::Text { value } => Ok(Action::Text(crate::placeholders::expand_with(
            value, settings, selection,
        ))),
        Step::SpecialChar { value } => Ok(Action::Text(value.clone())),
        Step::DateTime { format } => Ok(Action::Text(datetime::format_now(format)?)),
        Step::Key { key } => Ok(Action::Key(key.to_enigo())),
        Step::Hotkey { modifiers, key } => Ok(Action::Hotkey(
            modifiers.iter().map(|modifier| modifier.to_enigo()).collect(),
            key.to_enigo(),
        )),
        Step::Delay { ms } => Ok(Action::Delay(Duration::from_millis(*ms))),
    }
}

/// Короткое описание выполненных действий для журнала.
pub(crate) fn describe_actions(actions: &[Action]) -> String {
    let joined: Vec<String> = actions
        .iter()
        .map(|action| match action {
            Action::Text(text) => text.replace('\n', "\\n"),
            Action::Key(key) => match *key {
                enigo::Key::Tab => "[Tab]".to_string(),
                enigo::Key::Return => "[Enter]".to_string(),
                _ => "[клавиша]".to_string(),
            },
            Action::Hotkey(_, _) => "[сочетание клавиш]".to_string(),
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

fn spawn_config_watcher(
    config_path: PathBuf,
    shared: Arc<RwLock<Config>>,
    hotkey_spec: Arc<RwLock<HotkeySpec>>,
    tray_notifications: Arc<std::sync::atomic::AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut last_content = read_file_content(&config_path);
        loop {
            std::thread::sleep(WATCH_INTERVAL);

            let current = read_file_content(&config_path);
            if current == last_content {
                continue;
            }
            last_content = current;

            reload_config(&config_path, &shared, &hotkey_spec, &tray_notifications);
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
        LoadOutcome::Invalid { error } => {
            Err(anyhow::anyhow!("файл конфигурации не прошёл проверку: {error}"))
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
    use crate::config::{Modifier, StepKey, TargetProcess};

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

    #[test]
    fn select_profile_picks_first_matching_rule() {
        let notepad = ForegroundInfo {
            pid: 100,
            name: Some("notepad.exe".to_string()),
            path: Some("C:\\Tools\\notepad.exe".to_string()),
            title: None,
        };
        let rules = vec![
            ProfileRule {
                process: TargetProcess::new("notepad.exe"),
                profile: "notes".to_string(),
            },
            ProfileRule {
                process: TargetProcess {
                    name: None,
                    path: Some("C:\\Tools\\notepad.exe".to_string()),
                    title_regex: None,
                },
                profile: "tools".to_string(),
            },
        ];
        // Совпало несколько правил — побеждает первое.
        assert_eq!(select_profile(&notepad, &rules).as_deref(), Some("notes"));

        // Нет совпадений — базовая конфигурация.
        let calc = ForegroundInfo {
            pid: 200,
            name: Some("calc.exe".to_string()),
            ..ForegroundInfo::default()
        };
        assert_eq!(select_profile(&calc, &rules), None);
        assert_eq!(select_profile(&notepad, &[]), None);
    }

    #[test]
    fn profile_inherits_base_rules() {
        let base_rules = vec![ProfileRule {
            process: TargetProcess::new("notepad.exe"),
            profile: "game".to_string(),
        }];

        // Профиль без своих правил получает правила базы.
        let profile_config = Config::default();
        let inherited = inherit_base_rules(true, profile_config.clone(), &base_rules);
        assert_eq!(inherited.settings.profile_rules, base_rules);

        // База сохраняет свои правила.
        let mut base_config = Config::default();
        base_config.settings.profile_rules = vec![ProfileRule {
            process: TargetProcess::new("other.exe"),
            profile: "other".to_string(),
        }];
        let kept = inherit_base_rules(false, base_config.clone(), &base_rules);
        assert_eq!(kept.settings.profile_rules, base_config.settings.profile_rules);
    }

    #[test]
    fn profile_switch_does_not_loop_after_inheritance() {
        // Регрессия цикла: правило базы «notepad.exe → game», профиль
        // «game» пустой. После наследования тот же выбор должен давать
        // тот же профиль (а не переключение туда-сюда).
        let base_rules = vec![ProfileRule {
            process: TargetProcess::new("notepad.exe"),
            profile: "game".to_string(),
        }];
        let notepad = ForegroundInfo {
            pid: 100,
            name: Some("notepad.exe".to_string()),
            path: None,
            title: None,
        };
        assert_eq!(select_profile(&notepad, &base_rules).as_deref(), Some("game"));

        let profile_config = inherit_base_rules(true, Config::default(), &base_rules);
        assert_eq!(
            select_profile(&notepad, &profile_config.settings.profile_rules).as_deref(),
            Some("game")
        );
    }

    #[test]
    fn pressed_keys_detects_repeats() {
        let mut keys = PressedKeys::default();
        // Первое нажатие — не повтор.
        assert!(!keys.on_down(0x74));
        // Клавиша всё ещё зажата — следующее нажатие это автоповтор.
        assert!(keys.on_down(0x74));
        // Отпускание убирает клавишу из учёта: нажатие снова новое.
        keys.on_up(0x74);
        assert!(!keys.on_down(0x74));
        // Разные клавиши не путаются: каждая отслеживается отдельно.
        assert!(!keys.on_down(0x70));
        assert!(!keys.on_down(0x71));
        assert!(keys.on_down(0x70), "зажатая клавиша — автоповтор");
        assert!(keys.on_down(0x71), "зажатая клавиша — автоповтор");
        keys.on_up(0x70);
        assert!(!keys.on_down(0x70), "после отпускания нажатие снова новое");
    }

    #[test]
    fn renders_hotkey_remapping() {
        let actions = render_actions(
            &Remapping::Hotkey {
                modifiers: vec![Modifier::Ctrl, Modifier::Shift],
                key: crate::config::HotkeyKey::S,
            },
            &settings(),
        )
        .unwrap();
        assert_eq!(actions.len(), 1);
        match &actions[0] {
            Action::Hotkey(modifiers, key) => {
                assert_eq!(modifiers.len(), 2);
                assert_eq!(*key, enigo::Key::S);
            }
            _ => panic!("ожидалось действие Hotkey"),
        }
        assert!(describe_actions(&actions).contains("сочетание"));
    }

    #[test]
    fn renders_hotkey_step_in_sequence() {
        let actions = render_actions(
            &Remapping::Sequence {
                steps: vec![Step::Hotkey {
                    modifiers: vec![Modifier::Ctrl],
                    key: crate::config::HotkeyKey::C,
                }],
            },
            &settings(),
        )
        .unwrap();
        assert!(matches!(actions[0], Action::Hotkey(_, k) if k == enigo::Key::C));
    }
}