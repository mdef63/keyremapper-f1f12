use std::fs::{File, OpenOptions};

use log::LevelFilter;

/// Максимальный размер журнала. При превышении файл начинается заново,
/// чтобы он не рос бесконечно.
const MAX_LOG_SIZE: u64 = 2 * 1024 * 1024;

/// Инициализирует логирование.
///
/// Записи идут в файл журнала, а не в консоль: окно программы остаётся
/// чистым, но диагностика при этом сохраняется. Путь берётся из
/// [`crate::config::default_log_path`].
///
/// Внутренний фильтр env_logger делается всеобъемлющим, а реальный уровень
/// задаётся позже через [`apply`] по значению `log_level` из конфигурации.
/// Иначе env_logger навсегда остаётся на уровне `info` и более подробные
/// записи из конфига просто не проходят.
///
/// Уровень можно переопределить переменной окружения `RUST_LOG`.
pub fn init() {
    let from_env = std::env::var("RUST_LOG")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    let mut builder = env_logger::Builder::new();
    match &from_env {
        Some(filter) => {
            builder.parse_filters(filter);
        }
        None => {
            builder.filter_level(LevelFilter::Trace);
        }
    }

    // Если файл журнала открыть не удалось, записи останутся в консоли:
    // так лучше, чем потерять диагностику совсем.
    if let Some(file) = open_log_file() {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }

    builder.init();

    // До чтения конфигурации используем уровень по умолчанию.
    if from_env.is_none() {
        log::set_max_level(LevelFilter::Info);
    }
}

/// Открывает файл журнала на дозапись, обрезая его, если он слишком большой.
fn open_log_file() -> Option<File> {
    let path = crate::config::default_log_path();

    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > MAX_LOG_SIZE {
            let _ = std::fs::remove_file(&path);
        }
    }

    OpenOptions::new().create(true).append(true).open(&path).ok()
}

pub fn level_filter(level: &str) -> LevelFilter {
    match level.trim().to_ascii_lowercase().as_str() {
        "error" => LevelFilter::Error,
        "warn" => LevelFilter::Warn,
        "debug" => LevelFilter::Debug,
        "trace" => LevelFilter::Trace,
        _ => LevelFilter::Info,
    }
}

/// Применяет уровень журнала из конфигурации после её чтения.
pub fn apply(level: &str) {
    log::set_max_level(level_filter(level));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_level_names() {
        assert_eq!(level_filter("error"), LevelFilter::Error);
        assert_eq!(level_filter("WARN"), LevelFilter::Warn);
        assert_eq!(level_filter(" debug "), LevelFilter::Debug);
        assert_eq!(level_filter("trace"), LevelFilter::Trace);
        assert_eq!(level_filter(" nonsense "), LevelFilter::Info);
    }
}