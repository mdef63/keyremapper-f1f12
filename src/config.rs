use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::datetime;

pub const CONFIG_VERSION: u32 = 1;
pub const CONFIG_FILE_NAME: &str = "config.json";
pub const LOG_FILE_NAME: &str = "keyremapper.log";
pub const APP_DIR_NAME: &str = "KeyRemapper";
pub const PROFILE_PREFIX: &str = "config-";
pub const PROFILE_SUFFIX: &str = ".json";

/// Клавиши F1-F12. Порядок объявления задаёт порядок сериализации в JSON,
/// поэтому в файле ключи идут как F1, F2, ... F12, а не F1, F10, F11, F2.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum KeyId {
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

impl KeyId {
    pub const ALL: [KeyId; 12] = [
        KeyId::F1,
        KeyId::F2,
        KeyId::F3,
        KeyId::F4,
        KeyId::F5,
        KeyId::F6,
        KeyId::F7,
        KeyId::F8,
        KeyId::F9,
        KeyId::F10,
        KeyId::F11,
        KeyId::F12,
    ];

    pub fn from_index(index: usize) -> Option<KeyId> {
        KeyId::ALL.get(index).copied()
    }

    /// Номер клавиши от 1 до 12.
    pub fn number(self) -> u8 {
        (self as u8) + 1
    }
}

impl std::fmt::Display for KeyId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "F{}", self.number())
    }
}

impl std::str::FromStr for KeyId {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let normalized = s.trim().to_ascii_uppercase();
        match normalized.as_str() {
            "F1" | "1" => Ok(KeyId::F1),
            "F2" | "2" => Ok(KeyId::F2),
            "F3" | "3" => Ok(KeyId::F3),
            "F4" | "4" => Ok(KeyId::F4),
            "F5" | "5" => Ok(KeyId::F5),
            "F6" | "6" => Ok(KeyId::F6),
            "F7" | "7" => Ok(KeyId::F7),
            "F8" | "8" => Ok(KeyId::F8),
            "F9" | "9" => Ok(KeyId::F9),
            "F10" | "10" => Ok(KeyId::F10),
            "F11" | "11" => Ok(KeyId::F11),
            "F12" | "12" => Ok(KeyId::F12),
            other => Err(anyhow!("неизвестная клавиша: {other}")),
        }
    }
}

/// Клавиша внутри последовательности действий.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKey {
    Tab,
    Enter,
}

impl StepKey {
    pub fn title(self) -> &'static str {
        match self {
            StepKey::Tab => "Tab",
            StepKey::Enter => "Enter",
        }
    }
}

/// Один шаг последовательности: вставка текста или нажатие клавиши.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    /// Текст (поддерживает подстановки %DATE%, %TIME%, %CLIPBOARD%).
    Text { value: String },
    /// Спецсимвол.
    SpecialChar { value: String },
    /// Дата/время по формату.
    DateTime { format: String },
    /// Нажатие клавиши Tab или Enter.
    Key { key: StepKey },
    /// Пауза в миллисекундах.
    Delay { ms: u64 },
}

impl Step {
    /// Короткое описание для консоли и предпросмотра в GUI.
    pub fn describe(&self) -> String {
        match self {
            Step::Text { value } => format!("текст: {}", truncate(value, 40)),
            Step::SpecialChar { value } => format!("символ {value}"),
            Step::DateTime { format } => format!("дата/время: {format}"),
            Step::Key { key } => format!("клавиша {}", key.title()),
            Step::Delay { ms } => format!("пауза {ms} мс"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Remapping {
    #[serde(rename = "text")]
    Text { value: String },

    #[serde(rename = "special_char")]
    SpecialChar {
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },

    #[serde(rename = "datetime")]
    DateTime { format: String },

    #[serde(rename = "sequence")]
    Sequence { steps: Vec<Step> },
}

impl Remapping {
    /// Короткое описание для вывода в консоль.
    pub fn describe(&self) -> String {
        match self {
            Remapping::Text { value } => {
                let lines = value.lines().count();
                if lines <= 1 {
                    format!("текст: {}", truncate(value, 60))
                } else {
                    format!("текст (строк: {lines})")
                }
            }
            Remapping::SpecialChar { value, label } => match label {
                Some(l) if !l.is_empty() => format!("символ {value} ({l})"),
                _ => format!("символ {value}"),
            },
            Remapping::DateTime { format } => format!("дата/время: {format}"),
            Remapping::Sequence { steps } => {
                format!("последовательность (шагов: {})", steps.len())
            }
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

/// Максимальная допустимая пауза в шаге последовательности.
pub const MAX_DELAY_MS: u64 = 10_000;

fn validate_step(key: KeyId, index: usize, step: &Step, now: &chrono::DateTime<chrono::Local>) -> Result<()> {
    match step {
        Step::Text { value } => {
            if value.is_empty() {
                bail!("{key}: шаг {index} последовательности — пустой текст");
            }
        }
        Step::SpecialChar { value } => {
            if value.is_empty() {
                bail!("{key}: шаг {index} последовательности — пустой символ");
            }
        }
        Step::DateTime { format } => {
            if format.trim().is_empty() {
                bail!("{key}: шаг {index} последовательности — пустой формат даты/времени");
            }
            datetime::render_datetime(format, now).map_err(|e| {
                anyhow!("{key}: шаг {index}: неверный формат даты/времени {format:?}: {e}")
            })?;
        }
        Step::Key { .. } => {}
        Step::Delay { ms } => {
            if *ms > MAX_DELAY_MS {
                bail!("{key}: шаг {index}: пауза {ms} мс превышает максимум {MAX_DELAY_MS} мс");
            }
        }
    }
    Ok(())
}

/// Строка автозамены: при вводе триггера и разделителя (пробел, знак
/// препинания, Enter) триггер заменяется на значение.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotstring {
    /// Триггер, например `;договор`. Пробелы внутри не допускаются.
    pub trigger: String,
    /// Текст, который вставится вместо триггера.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetProcess {
    /// Имя процесса, например `notepad.exe`. Сравнение без учёта регистра.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// Полный путь к исполняемому файлу.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,

    /// Регулярное выражение к заголовку окна.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_regex: Option<String>,
}

impl TargetProcess {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            path: None,
            title_regex: None,
        }
    }

    /// Фильтр без единого заполненного поля совпал бы с любым процессом.
    pub fn is_empty(&self) -> bool {
        Self::field_is_empty(&self.name)
            && Self::field_is_empty(&self.path)
            && Self::field_is_empty(&self.title_regex)
    }

    fn field_is_empty(field: &Option<String>) -> bool {
        field.as_deref().map(str::trim).unwrap_or("").is_empty()
    }

    /// Человекочитаемое описание фильтра.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(n) = self.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(format!("имя: {n}"));
        }
        if let Some(p) = self.path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(format!("путь: {p}"));
        }
        if let Some(t) = self
            .title_regex
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(format!("заголовок: /{t}/"));
        }
        if parts.is_empty() {
            "пустой фильтр".to_string()
        } else {
            parts.join(", ")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub log_level: String,
    pub reload_config_on_change: bool,
    pub exclude_own_process: bool,
    /// Задержка между символами при вставке текста, в миллисекундах.
    /// 0 — без задержки (максимальная скорость).
    pub typing_delay_ms: u64,
    /// Формат даты для подстановки `%DATE%` в текстах и автозамене.
    pub date_format: String,
    /// Формат времени для подстановки `%TIME%` в текстах и автозамене.
    pub time_format: String,
    /// Тема оформления GUI-редактора.
    pub theme: Theme,
}

/// Вариант темы GUI-редактора.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Как в системных настройках Windows.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    #[cfg(feature = "gui")]
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    #[cfg(feature = "gui")]
    pub fn title(self) -> &'static str {
        match self {
            Theme::System => "Как в Windows",
            Theme::Light => "Светлая",
            Theme::Dark => "Тёмная",
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            log_level: "info".to_string(),
            reload_config_on_change: false,
            exclude_own_process: true,
            typing_delay_ms: 0,
            date_format: "%d.%m.%Y".to_string(),
            time_format: "%H:%M".to_string(),
            theme: Theme::default(),
        }
    }
}

impl Settings {
    pub const LEVELS: [&'static str; 5] = ["error", "warn", "info", "debug", "trace"];

    pub fn is_valid_level(level: &str) -> bool {
        Settings::LEVELS.contains(&level.trim().to_ascii_lowercase().as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub target_processes: Vec<TargetProcess>,
    #[serde(default)]
    pub remappings: BTreeMap<KeyId, Remapping>,
    #[serde(default)]
    pub hotstrings: Vec<Hotstring>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            settings: Settings::default(),
            target_processes: Vec::new(),
            remappings: BTreeMap::new(),
            hotstrings: Vec::new(),
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        if self.version != CONFIG_VERSION {
            bail!(
                "неподдерживаемая версия конфигурации: {} (ожидается {CONFIG_VERSION})",
                self.version
            );
        }

        for (i, filter) in self.target_processes.iter().enumerate() {
            if filter.is_empty() {
                bail!(
                    "target_processes[{i}]: фильтр пуст, укажите name, path или title_regex"
                );
            }
            if let Some(pattern) = filter
                .title_regex
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                regex::Regex::new(pattern)
                    .map_err(|e| anyhow!("target_processes[{i}]: неверное title_regex {pattern:?}: {e}"))?;
            }
        }

        let now = chrono::Local::now();
        for (key, remapping) in &self.remappings {
            match remapping {
                Remapping::Text { value } => {
                    if value.is_empty() {
                        bail!("{key}: текст не может быть пустым");
                    }
                }
                Remapping::SpecialChar { value, .. } => {
                    if value.is_empty() {
                        bail!("{key}: символ не может быть пустым");
                    }
                }
                Remapping::DateTime { format } => {
                    if format.trim().is_empty() {
                        bail!("{key}: формат даты/времени не может быть пустым");
                    }
                    datetime::render_datetime(format, &now).map_err(|e| {
                        anyhow!("{key}: неверный формат даты/времени {format:?}: {e}")
                    })?;
                }
                Remapping::Sequence { steps } => {
                    if steps.is_empty() {
                        bail!("{key}: последовательность не может быть пустой");
                    }
                    for (i, step) in steps.iter().enumerate() {
                        validate_step(*key, i, step, &now)?;
                    }
                }
            }
        }

        let mut seen_triggers: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (i, hotstring) in self.hotstrings.iter().enumerate() {
            let trigger = hotstring.trigger.trim();
            if trigger.is_empty() {
                bail!("hotstrings[{i}]: триггер не может быть пустым");
            }
            if trigger.chars().any(char::is_whitespace) {
                bail!("hotstrings[{i}]: триггер не должен содержать пробелы: {trigger:?}");
            }
            if hotstring.value.trim().is_empty() {
                bail!("hotstrings[{i}]: значение автозамены не может быть пустым");
            }
            if !seen_triggers.insert(trigger.to_lowercase()) {
                bail!("hotstrings[{i}]: повторяющийся триггер {trigger:?}");
            }
        }

        Ok(())
    }

    /// Путь к конфигурационному файлу по умолчанию.
    ///
    /// Рядом с исполняемым файлом, если каталог доступен для записи,
    /// иначе в `%APPDATA%\KeyRemapper\config.json`.
    pub fn default_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                if is_writable_dir(dir) {
                    return dir.join(CONFIG_FILE_NAME);
                }
            }
        }
        appdata_config_path()
    }

    /// Путь к файлу профиля с указанным именем.
    ///
    /// Профили лежат в том же каталоге, что и основной конфиг:
    /// `config-<name>.json` рядом с `config.json`.
    pub fn profile_path(name: &str) -> PathBuf {
        let dir = Config::default_path();
        let dir = dir.parent().unwrap_or(Path::new("."));
        dir.join(format!("{PROFILE_PREFIX}{name}{PROFILE_SUFFIX}"))
    }

    /// Список имён всех профилей в каталоге основного конфига.
    pub fn list_profiles() -> Vec<String> {
        let default = Config::default_path();
        let Some(dir) = default.parent() else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                name.strip_prefix(PROFILE_PREFIX)
                    .and_then(|s| s.strip_suffix(PROFILE_SUFFIX))
                    .map(String::from)
            })
            .collect();
        names.sort();
        names
    }

    pub fn load(path: &Path) -> Result<Config> {
        match Config::load_with_outcome(path)? {
            LoadOutcome::Loaded(config) => Ok(config),
            LoadOutcome::Missing => {
                let config = Config::default();
                config.validate()?;
                Config::save_atomic(path, &config)
                    .with_context(|| format!("не удалось создать конфигурацию {}", path.display()))?;
                log::info!("создан новый файл конфигурации: {}", path.display());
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
                Err(anyhow!(message))
            }
        }
    }

    pub fn load_with_outcome(path: &Path) -> Result<LoadOutcome> {
        let raw = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(LoadOutcome::Missing)
            }
            Err(err) => {
                return Err(anyhow!(
                    "не удалось прочитать {}: {err}",
                    path.display()
                ))
            }
        };
        let text = strip_bom(&raw);

        if text.trim().is_empty() {
            let backup = backup_corrupted_file(path);
            return Ok(LoadOutcome::Corrupted {
                error: "файл пуст".to_string(),
                backup,
            });
        }

        match serde_json::from_str::<Config>(text) {
            Ok(config) => match config.validate() {
                Ok(()) => Ok(LoadOutcome::Loaded(config)),
                Err(err) => {
                    let backup = backup_corrupted_file(path);
                    Ok(LoadOutcome::Corrupted {
                        error: err.to_string(),
                        backup,
                    })
                }
            },
            Err(err) => {
                let backup = backup_corrupted_file(path);
                Ok(LoadOutcome::Corrupted {
                    error: err.to_string(),
                    backup,
                })
            }
        }
    }

    /// Атомарная запись: временный файл, затем переименование.
    pub fn save_atomic(path: &Path, config: &Config) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("не удалось создать каталог {}", parent.display()))?;
            }
        }

        let json = serde_json::to_string_pretty(config)
            .context("не удалось сериализовать конфигурацию в JSON")?;

        let mut tmp_name = OsString::from(path.as_os_str());
        tmp_name.push(".tmp");
        let tmp_path = PathBuf::from(tmp_name);

        let mut file = File::create(&tmp_path)
            .with_context(|| format!("не удалось создать временный файл {}", tmp_path.display()))?;
        file.write_all(json.as_bytes())
            .with_context(|| format!("не удалось записать {}", tmp_path.display()))?;
        file.write_all(b"\n").context("не удалось завершить запись файла")?;
        file.sync_all()
            .context("не удалось сбросить данные файла на диск")?;
        drop(file);

        if fs::rename(&tmp_path, path).is_err() {
            // На Windows переименование поверх существующего файла может не сработать.
            let _ = fs::remove_file(path);
            fs::rename(&tmp_path, path).with_context(|| {
                format!("не удалось заменить файл {}", path.display())
            })?;
        }

        log::debug!("конфигурация сохранена: {}", path.display());
        Ok(())
    }

    pub fn is_global(&self) -> bool {
        self.target_processes.is_empty()
    }
}

pub enum LoadOutcome {
    Loaded(Config),
    Missing,
    Corrupted { error: String, backup: Option<PathBuf> },
}

/// Убирает BOM в начале файла: некоторые редакторы сохраняют UTF-8
/// с меткой порядка байтов, а serde_json на неё ругается.
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

fn backup_corrupted_file(path: &Path) -> Option<PathBuf> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let backup = path.with_file_name(format!(
        "{}.{stamp}.bak",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("config")
    ));
    match fs::rename(path, &backup) {
        Ok(()) => {
            log::warn!("повреждённый файл сохранён как {}", backup.display());
            Some(backup)
        }
        Err(err) => {
            log::error!(
                "не удалось создать резервную копию {}: {err}",
                path.display()
            );
            None
        }
    }
}

fn appdata_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()))
        });
    base.join(APP_DIR_NAME)
}

pub fn appdata_config_path() -> PathBuf {
    appdata_dir().join(CONFIG_FILE_NAME)
}

/// Путь к файлу журнала: рядом с исполняемым файлом, иначе в `%APPDATA%`.
///
/// Рядом с exe — чтобы журнал лежал там же, где конфигурация; в `%APPDATA%`
/// он уходит, когда каталог программы недоступен для записи.
pub fn default_log_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if is_writable_dir(dir) {
                return dir.join(LOG_FILE_NAME);
            }
        }
    }
    appdata_dir().join(LOG_FILE_NAME)
}

fn is_writable_dir(dir: &Path) -> bool {
    let probe = dir.join(".keyremapper-write-test");
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_ordering_is_natural() {
        let keys = vec![
            KeyId::F10,
            KeyId::F2,
            KeyId::F12,
            KeyId::F1,
            KeyId::F11,
        ];
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(
            sorted,
            vec![KeyId::F1, KeyId::F2, KeyId::F10, KeyId::F11, KeyId::F12]
        );
    }

    #[test]
    fn keyid_parses_from_string() {
        assert_eq!("F5".parse::<KeyId>().unwrap(), KeyId::F5);
        assert_eq!(" f7 ".parse::<KeyId>().unwrap(), KeyId::F7);
        assert_eq!("9".parse::<KeyId>().unwrap(), KeyId::F9);
        assert!("F13".parse::<KeyId>().is_err());
        assert!("".parse::<KeyId>().is_err());
    }

    #[test]
    fn roundtrip_json() {
        let mut config = Config::default();
        config.remappings.insert(
            KeyId::F5,
            Remapping::Text {
                value: "Первая строка\nВторая строка\nРусский текст".to_string(),
            },
        );
        config.remappings.insert(
            KeyId::F6,
            Remapping::SpecialChar {
                value: "₽".to_string(),
                label: Some("Российский рубль".to_string()),
            },
        );
        config.remappings.insert(
            KeyId::F7,
            Remapping::DateTime {
                format: "%d.%m.%Y %H:%M".to_string(),
            },
        );

        let json = serde_json::to_string_pretty(&config).unwrap();
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn serializes_with_expected_shape() {
        let mut config = Config::default();
        config
            .remappings
            .insert(KeyId::F2, Remapping::SpecialChar {
                value: "₽".to_string(),
                label: None,
            });

        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"version\":1"), "{json}");
        assert!(json.contains("\"type\":\"special_char\""), "{json}");
        assert!(json.contains("\"₽\""), "{json}");
        // label отсутствует, если не задан
        assert!(!json.contains("\"label\""), "{json}");
    }

    #[test]
    fn deserializes_documented_schema() {
        let json = r#"{
            "version": 1,
            "settings": {
                "log_level": "info",
                "reload_config_on_change": false,
                "exclude_own_process": true
            },
            "target_processes": [
                { "name": "notepad.exe", "path": "C:\\Windows\\System32\\notepad.exe", "title_regex": null }
            ],
            "remappings": {
                "F1": { "type": "text", "value": "Первая строка\nВторая строка\nРусский текст" },
                "F2": { "type": "special_char", "value": "₽", "label": "Российский рубль" },
                "F3": { "type": "datetime", "format": "%d.%m.%Y %H:%M" }
            }
        }"#;

        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.version, 1);
        assert_eq!(config.target_processes.len(), 1);
        assert_eq!(config.target_processes[0].name.as_deref(), Some("notepad.exe"));
        assert!(config.target_processes[0].title_regex.is_none());
        assert_eq!(config.remappings.len(), 3);
        assert!(matches!(
            config.remappings[&KeyId::F1],
            Remapping::Text { .. }
        ));
        assert!(matches!(
            config.remappings[&KeyId::F2],
            Remapping::SpecialChar { .. }
        ));
        assert!(matches!(
            config.remappings[&KeyId::F3],
            Remapping::DateTime { .. }
        ));
        assert!(config.validate().is_ok());
    }

    #[test]
    fn default_settings_are_used_when_missing() {
        let json = r#"{"version": 1}"#;
        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.settings, Settings::default());
        assert!(config.target_processes.is_empty());
        assert!(config.remappings.is_empty());
    }

    #[test]
    fn validation_rejects_empty_filter() {
        let mut config = Config::default();
        config.target_processes.push(TargetProcess {
            name: None,
            path: None,
            title_regex: None,
        });
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_rejects_bad_regex() {
        let mut config = Config::default();
        config.target_processes.push(TargetProcess {
            name: Some("notepad.exe".to_string()),
            path: None,
            title_regex: Some("([unclosed".to_string()),
        });
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("title_regex"), "{err}");
    }

    #[test]
    fn validation_rejects_bad_datetime_format() {
        let mut config = Config::default();
        config.remappings.insert(
            KeyId::F1,
            Remapping::DateTime {
                format: "%Q-not-a-format".to_string(),
            },
        );
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_rejects_unknown_version() {
        let config = Config {
            version: 99,
            ..Config::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_rejects_empty_text() {
        let mut config = Config::default();
        config.remappings.insert(
            KeyId::F1,
            Remapping::Text {
                value: String::new(),
            },
        );
        assert!(config.validate().is_err());
    }

    #[test]
    fn hotstrings_roundtrip_json() {
        let mut config = Config::default();
        config.hotstrings.push(Hotstring {
            trigger: ";договор".to_string(),
            value: "Здравствуйте!\n\nС уважением".to_string(),
        });

        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"hotstrings\""), "{json}");
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, config);
        assert!(parsed.validate().is_ok());
    }

    #[test]
    fn hotstrings_missing_field_is_empty() {
        let config: Config = serde_json::from_str(r#"{"version": 1}"#).unwrap();
        assert!(config.hotstrings.is_empty());
        assert!(config.validate().is_ok());
    }

    #[test]
    fn theme_defaults_to_system_and_roundtrips() {
        let config: Config = serde_json::from_str(r#"{"version": 1}"#).unwrap();
        assert_eq!(config.settings.theme, Theme::System);

        let mut config = Config::default();
        config.settings.theme = Theme::Dark;
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"theme\":\"dark\""), "{json}");
        let loaded: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.settings.theme, Theme::Dark);
        assert!(loaded.validate().is_ok());
    }

    #[test]
    fn sequence_remapping_roundtrip_and_validation() {
        let mut config = Config::default();
        config.remappings.insert(
            KeyId::F3,
            Remapping::Sequence {
                steps: vec![
                    Step::Text { value: "Иван".to_string() },
                    Step::Key { key: StepKey::Tab },
                    Step::Text { value: "иванов@example.com".to_string() },
                    Step::Delay { ms: 50 },
                ],
            },
        );
        assert!(config.validate().is_ok());

        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"sequence\""), "{json}");
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, config);

        // Пустая последовательность — ошибка.
        config.remappings.insert(KeyId::F4, Remapping::Sequence { steps: vec![] });
        assert!(config.validate().is_err());

        // Пауза выше максимума — ошибка.
        config.remappings.remove(&KeyId::F4);
        config.remappings.insert(
            KeyId::F4,
            Remapping::Sequence {
                steps: vec![Step::Delay { ms: MAX_DELAY_MS + 1 }],
            },
        );
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_rejects_bad_hotstrings() {
        // Пустой триггер.
        let mut config = Config::default();
        config.hotstrings.push(Hotstring { trigger: "  ".to_string(), value: "текст".to_string() });
        assert!(config.validate().is_err());

        // Пробел в триггере.
        let mut config = Config::default();
        config.hotstrings.push(Hotstring { trigger: ";д говор".to_string(), value: "текст".to_string() });
        assert!(config.validate().is_err());

        // Пустое значение.
        let mut config = Config::default();
        config.hotstrings.push(Hotstring { trigger: ";д".to_string(), value: " ".to_string() });
        assert!(config.validate().is_err());

        // Повторяющийся триггер (регистр не важен).
        let mut config = Config::default();
        config.hotstrings.push(Hotstring { trigger: ";Д".to_string(), value: "один".to_string() });
        config.hotstrings.push(Hotstring { trigger: ";д".to_string(), value: "два".to_string() });
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("триггер"), "{err}");
    }

    #[test]
    fn russian_text_survives_json_roundtrip() {
        let text = "Привет, мир! ЁЖЩЪ — «кавычки» ₽ ₴ ₸";
        let mut config = Config::default();
        config.remappings.insert(
            KeyId::F1,
            Remapping::Text {
                value: text.to_string(),
            },
        );

        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains('₽'), "UTF-8 должен сохраняться как есть: {json}");
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed.remappings[&KeyId::F1],
            Remapping::Text {
                value: text.to_string()
            }
        );
    }

    #[test]
    fn save_and_load_roundtrip_on_disk() {
        let dir = std::env::temp_dir().join(format!("kr-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.json");

        let mut config = Config::default();
        config.target_processes.push(TargetProcess::new("notepad.exe"));
        config.remappings.insert(
            KeyId::F5,
            Remapping::Text {
                value: "Русский\nтекст".to_string(),
            },
        );

        Config::save_atomic(&path, &config).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded, config);

        // Временный файл не остаётся
        assert!(!path.with_file_name("config.json.tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_file_is_backed_up() {
        let dir = std::env::temp_dir().join(format!("kr-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, "{ это не JSON").unwrap();

        let result = Config::load(&path);
        assert!(result.is_err());

        let backups: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
            .collect();
        assert_eq!(backups.len(), 1, "должна быть создана резервная копия");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn accepts_utf8_bom() {
        let dir = std::env::temp_dir().join(format!("kr-bom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");

        let mut config = Config::default();
        config.remappings.insert(
            KeyId::F1,
            Remapping::Text {
                value: "Русский текст".to_string(),
            },
        );
        let json = serde_json::to_string_pretty(&config).unwrap();

        // BOM + содержимое, как сохраняет некоторые редакторы
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(json.as_bytes());
        fs::write(&path, &bytes).unwrap();

        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded, config);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_writes_utf8_without_bom() {
        let dir = std::env::temp_dir().join(format!("kr-nobom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.json");

        Config::save_atomic(&path, &Config::default()).unwrap();

        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..1], b"{", "файл должен начинаться с открывающей скобки, без BOM");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_creates_default() {
        let dir = std::env::temp_dir().join(format!("kr-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.json");

        let config = Config::load(&path).unwrap();
        assert_eq!(config, Config::default());
        assert!(path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn example_json_is_valid() {
        let json = serde_json::to_string_pretty(&Config::default()).unwrap();
        let config: Config = serde_json::from_str(&json).unwrap();
        assert!(config.validate().is_ok());
    }
}
#[cfg(test)]
mod profile_tests {
    use super::*;

    #[test]
    fn profile_path_uses_prefix_and_suffix() {
        let path = Config::profile_path("work");
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert_eq!(name, "config-work.json");
    }

    #[test]
    fn list_profiles_does_not_panic() {
        let _ = Config::list_profiles();
    }

    #[test]
    fn profile_constants_are_consistent() {
        assert!(PROFILE_PREFIX.starts_with("config-"));
        assert!(PROFILE_SUFFIX.starts_with('.'));
    }
}
