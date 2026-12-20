use std::path::Path;

use anyhow::Result;

use crate::config::{Config, TargetProcess};
use crate::console;
use crate::process_info::{self, ProcessEntry};

use super::resolve_config_path;

pub fn execute(config_path: Option<&Path>, profile: Option<&str>) -> Result<()> {
    let path = resolve_config_path(config_path, profile);

    let mut config = match Config::load(&path) {
        Ok(config) => {
            crate::logging::apply(&config.settings.log_level);
            config
        }
        Err(err) => {
            console::print_line(&format!("Ошибка: {err:#}"));
            return Ok(());
        }
    };

    print_current_filters(&config);

    let processes = match process_info::default_provider().running_processes() {
        Ok(processes) => processes,
        Err(err) => {
            console::print_line(&format!("Не удалось получить список процессов: {err:#}"));
            return Ok(());
        }
    };

    if processes.is_empty() {
        console::print_line("Запущенные процессы не найдены.");
        return Ok(());
    }

    loop {
        print_processes(&processes);
        console::print_line("");
        console::print_line("Введите номер процесса, чтобы добавить его в целевые.");
        console::print_line("Введите 0, чтобы выйти.");

        let Some(choice) = console::read_number_in_range(
            "Номер: ",
            0,
            processes.len(),
        ) else {
            console::print_line("Ввод завершён, выходим.");
            return Ok(());
        };

        if choice == 0 {
            break;
        }

        let Some(entry) = processes.get(choice - 1) else {
            console::print_line("Процесс с таким номером не найден.");
            continue;
        };

        add_process(&mut config, entry, &path);
        print_current_filters(&config);
    }

    console::print_line("Готово.");
    Ok(())
}

fn add_process(config: &mut Config, entry: &ProcessEntry, path: &Path) {
    let already_present = config.target_processes.iter().any(|filter| {
        filter.name.as_deref().is_some_and(|name| {
            name.trim().eq_ignore_ascii_case(entry.name.trim())
        })
    });

    if already_present {
        console::print_line(&format!(
            "Процесс {} уже есть в списке целевых.",
            entry.name
        ));
        return;
    }

    let mut filter = TargetProcess::new(entry.name.clone());
    filter.path = entry.path.clone();

    config.target_processes.push(filter);
    console::print_line(&format!("Добавлен процесс: {} (PID {})", entry.name, entry.pid));

    if let Err(err) = Config::save_atomic(path, config) {
        console::print_line(&format!("Не удалось сохранить конфигурацию: {err:#}"));
        config.target_processes.pop();
    } else {
        console::print_line("Конфигурация сохранена.");
    }
}

fn print_current_filters(config: &Config) {
    console::print_line("");
    console::print_line("=== Текущие целевые процессы ===");
    if config.target_processes.is_empty() {
        console::print_line("Список пуст — перехват работает глобально.");
    } else {
        for (index, filter) in config.target_processes.iter().enumerate() {
            console::print_line(&format!("  {}. {}", index + 1, filter.describe()));
        }
    }
}

pub(crate) fn print_processes(processes: &[ProcessEntry]) {
    console::print_line("");
    console::print_line("=== Запущенные процессы ===");
    console::print_line(&format!(
        "{:<4} {:<8} {:<32} {}",
        "№", "PID", "Имя", "Путь"
    ));
    console::print_line(&"-".repeat(100));

    for (index, entry) in processes.iter().enumerate() {
        let path = entry
            .path
            .as_deref()
            .map(shorten_path)
            .unwrap_or_else(|| "—".to_string());
        console::print_line(&format!(
            "{:<4} {:<8} {:<32} {}",
            index + 1,
            entry.pid,
            truncate(&entry.name, 32),
            path
        ));
    }

    console::print_line("");
    console::print_line(&format!("Всего процессов: {}", processes.len()));
}

fn shorten_path(path: &str) -> String {
    let count = path.chars().count();
    if count <= 60 {
        return path.to_string();
    }
    let tail: String = path.chars().skip(count.saturating_sub(59)).collect();
    format!("…{tail}")
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}