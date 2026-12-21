use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use log::LevelFilter;

/// Максимальный размер журнала. При превышении файл усекается и запись
/// начинается заново, чтобы он не рос бесконечно. Лимит проверяется и при
/// старте, и при каждой записи (см. [`CappedLogWriter`]).
const MAX_LOG_SIZE: u64 = 2 * 1024 * 1024;

/// Писатель журнала, обрезающий файл при достижении лимита размера.
///
/// `env_logger` оборачивает писателя `Target::Pipe` в `Mutex`, поэтому вызовы
/// [`Write::write`] сериализуются — внутреннее изменяемое состояние (`size`,
/// дескриптор файла) не подвержено гонкам. Когда новая запись не помещается в
/// лимит, файл пересоздаётся (усекается), и журнал пишется заново с этой записи.
struct CappedLogWriter {
    file: File,
    path: PathBuf,
    size: u64,
    max: u64,
}

impl CappedLogWriter {
    fn new(path: PathBuf, max: u64) -> io::Result<Self> {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            file,
            path,
            size,
            max,
        })
    }

    /// Пересоздаёт файл с усечением, обнуляя счётчик байтов.
    fn reset(&mut self) -> io::Result<()> {
        self.file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)?;
        self.size = 0;
        Ok(())
    }
}

impl Write for CappedLogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Усекаем файл до записи, если лимит будет превышен.
        if self.size.saturating_add(buf.len() as u64) > self.max {
            self.reset()?;
        }
        let written = self.file.write(buf)?;
        self.size = self.size.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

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
    if let Some(writer) = open_log_writer() {
        builder.target(env_logger::Target::Pipe(Box::new(writer)));
    }

    builder.init();

    // До чтения конфигурации используем уровень по умолчанию.
    if from_env.is_none() {
        log::set_max_level(LevelFilter::Info);
    }
}

/// Открывает писатель журнала, обрезая файл при старте, если он уже слишком
/// большой. [`CappedLogWriter`] затем удерживает лимит и во время записи.
fn open_log_writer() -> Option<CappedLogWriter> {
    let path = crate::config::default_log_path();

    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > MAX_LOG_SIZE {
            let _ = std::fs::remove_file(&path);
        }
    }

    CappedLogWriter::new(path, MAX_LOG_SIZE).ok()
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

    /// Уникальный путь временного файла, чтобы тесты не мешали друг другу.
    fn unique_temp_path(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "keyremapper-log-{tag}-{}-{nanos}.log",
            std::process::id()
        ))
    }

    #[test]
    fn capped_writer_keeps_content_below_cap() {
        let path = unique_temp_path("below");
        let mut writer = CappedLogWriter::new(path.clone(), 100).unwrap();
        writer.write_all(b"hello").unwrap();
        writer.write_all(b" world").unwrap();
        writer.flush().unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content, "hello world");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn capped_writer_truncates_on_overflow() {
        let path = unique_temp_path("overflow");
        let max = 50;
        let mut writer = CappedLogWriter::new(path.clone(), max).unwrap();
        // Шесть записей по 10 байт: после пятой size==50, шестая (50+10>50)
        // вызывает усечение и начинает заново — остаётся 10 байт.
        for i in 0..6u8 {
            writer.write_all(&[b'a' + i; 10]).unwrap();
        }
        writer.flush().unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        assert_eq!(size, 10, "файл должен быть обрезан до последнего блока");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn capped_writer_respects_existing_size() {
        // Файл уже почти заполнен — следующая запись усекает его.
        let path = unique_temp_path("prefilled");
        std::fs::write(&path, vec![b'x'; 45]).unwrap();
        let mut writer = CappedLogWriter::new(path.clone(), 50).unwrap();
        // size стартует с 45; запись 10 байт (45+10>50) вызывает усечение.
        writer.write_all(&[b'y'; 10]).unwrap();
        writer.flush().unwrap();
        let content = std::fs::read(&path).unwrap();
        assert_eq!(content.len(), 10);
        assert!(content.iter().all(|&b| b == b'y'));
        let _ = std::fs::remove_file(&path);
    }
}