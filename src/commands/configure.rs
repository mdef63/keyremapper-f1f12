use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::config::{Config, KeyId, LoadOutcome, Remapping, TargetProcess};
use crate::console;
use crate::datetime::FORMATS;
use crate::process_info;
use crate::special_chars::{self, CATALOG};

use super::list_processes::print_processes;
use super::resolve_config_path;

const MAIN_MENU_SIZE: usize = 6;
const TARGETS_MENU_SIZE: usize = 5;
const SETTINGS_MENU_SIZE: usize = 3;

/// Результат одного шага меню.
enum Flow {
    Continue,
    Stop,
}

struct Session {
    path: PathBuf,
    config: Config,
    dirty: bool,
}

impl Session {
    fn load(path: PathBuf) -> Result<Self> {
        let config = match Config::load_with_outcome(&path)? {
            LoadOutcome::Loaded(config) => config,
            LoadOutcome::Missing => {
                console::print_line("Файл конфигурации не найден, будет создан новый.");
                Config::default()
            }
            LoadOutcome::Invalid { error } => {
                // Файл не повреждён и не переименовывается — можно исправить вручную.
                console::print_line(&format!(
                    "Файл конфигурации не прошёл проверку: {error}"
                ));

                let create = console::confirm("Создать новый конфигурационный файл?", true)
                    .unwrap_or(false);
                if !create {
                    console::print_line("Начинаем с конфигурации по умолчанию.");
                }
                Config::default()
            }
            LoadOutcome::Corrupted { error, backup } => {
                console::print_line(&format!("Файл конфигурации повреждён: {error}"));
                match backup {
                    Some(backup_path) => console::print_line(&format!(
                        "Резервная копия сохранена: {}",
                        backup_path.display()
                    )),
                    None => console::print_line("Резервную копию создать не удалось."),
                }

                let create = console::confirm("Создать новый конфигурационный файл?", true)
                    .unwrap_or(false);
                if !create {
                    console::print_line("Начинаем с конфигурации по умолчанию.");
                }
                Config::default()
            }
        };

        Ok(Self {
            path,
            config,
            dirty: false,
        })
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
    }
}

pub fn execute(config_path: Option<&Path>, profile: Option<&str>) -> Result<()> {
    let path = resolve_config_path(config_path, profile);
    let mut session = Session::load(path)?;
    crate::logging::apply(&session.config.settings.log_level);

    console::print_line("=== Настройка клавиш F1-F12 ===");
    console::print_line(&format!("Файл конфигурации: {}", session.path.display()));

    loop {
        print_main_menu(&session);
        let Some(choice) = console::read_number_in_range("Выбор: ", 0, MAIN_MENU_SIZE) else {
            console::print_line("Ввод завершён, выходим.");
            return Ok(());
        };

        let flow = match choice {
            1 => configure_key(&mut session)?,
            2 => manage_targets(&mut session)?,
            3 => manage_settings(&mut session)?,
            4 => {
                show_config(&session);
                Flow::Continue
            }
            5 => {
                reload_config(&mut session)?;
                Flow::Continue
            }
            6 => {
                save_config(&mut session)?;
                Flow::Continue
            }
            _ => {
                leave_session(&mut session)?;
                return Ok(());
            }
        };

        if matches!(flow, Flow::Stop) {
            console::print_line("Ввод завершён, выходим.");
            return Ok(());
        }
    }
}

fn print_main_menu(session: &Session) {
    console::print_line("");
    console::print_line("=== Главное меню ===");
    console::print_line("  1. Назначить действие клавише");
    console::print_line("  2. Управление целевыми процессами");
    console::print_line("  3. Параметры");
    console::print_line("  4. Показать конфигурацию");
    console::print_line("  5. Перечитать конфигурацию из файла");
    console::print_line("  6. Сохранить конфигурацию");
    console::print_line("  0. Выход");

    if session.dirty {
        console::print_line("");
        console::print_line("Есть несохранённые изменения.");
    }
}

// --- Назначение клавиш ---------------------------------------------------

fn configure_key(session: &mut Session) -> Result<Flow> {
    print_key_list(&session.config);
    let Some(number) = console::read_number_in_range("Клавиша: ", 1, 12) else {
        return Ok(Flow::Stop);
    };
    let Some(key) = KeyId::from_index(number - 1) else {
        console::print_line("Некорректный номер клавиши.");
        return Ok(Flow::Continue);
    };

    console::print_line("");
    console::print_line(&format!("Клавиша {key}. Выберите действие:"));
    console::print_line("  1. Многострочный текст");
    console::print_line("  2. Спецсимвол из списка");
    console::print_line("  3. Спецсимвол по коду ASCII/Unicode");
    console::print_line("  4. Дата/время из списка форматов");
    console::print_line("  5. Удалить назначение");
    console::print_line("  0. Назад");

    let Some(action) = console::read_number_in_range("Выбор: ", 0, 5) else {
        return Ok(Flow::Stop);
    };

    match action {
        1 => set_text(session, key),
        2 => set_char_from_list(session, key),
        3 => set_char_by_code(session, key),
        4 => set_datetime(session, key),
        5 => remove_mapping(session, key),
        _ => Ok(Flow::Continue),
    }
}

fn print_key_list(config: &Config) {
    console::print_line("");
    console::print_line("=== Назначения клавиш ===");
    for key in KeyId::ALL {
        match config.remappings.get(&key) {
            Some(remapping) => console::print_line(&format!("  {key:>3} — {}", remapping.describe())),
            None => console::print_line(&format!("  {key:>3} — не назначено")),
        }
    }
}

fn set_text(session: &mut Session, key: KeyId) -> Result<Flow> {
    console::print_line("Вводите текст по строкам. Пустая строка завершает ввод.");
    let mut lines: Vec<String> = Vec::new();

    loop {
        let Some(line) = console::read_line() else {
            return Ok(Flow::Stop);
        };
        if line.trim().is_empty() {
            break;
        }
        lines.push(line);
    }

    if lines.is_empty() {
        console::print_line("Текст не введён, действие отменено.");
        return Ok(Flow::Continue);
    }

    session.config.remappings.insert(
        key,
        Remapping::Text {
            value: lines.join("\n"),
        },
    );
    session.mark_dirty();
    console::print_line(&format!(
        "Клавише {key} назначен текст (строк: {}). Не забудьте сохранить.",
        lines.len()
    ));
    Ok(Flow::Continue)
}

fn set_char_from_list(session: &mut Session, key: KeyId) -> Result<Flow> {
    print_catalog();
    let Some(number) = console::read_number_in_range("Номер символа: ", 1, CATALOG.len()) else {
        return Ok(Flow::Stop);
    };

    let Some(entry) = CATALOG.get(number - 1) else {
        console::print_line("Символ с таким номером не найден.");
        return Ok(Flow::Continue);
    };

    session.config.remappings.insert(
        key,
        Remapping::SpecialChar {
            value: entry.value.to_string(),
            label: Some(entry.name.to_string()),
        },
    );
    session.mark_dirty();
    console::print_line(&format!(
        "Клавише {key} назначен символ {} ({}). Не забудьте сохранить.",
        entry.value, entry.name
    ));
    Ok(Flow::Continue)
}

fn set_char_by_code(session: &mut Session, key: KeyId) -> Result<Flow> {
    console::print_line("Примеры ввода: 0x20BD, U+20BD, \\u20BD, 8364 или сам символ.");
    let Some(raw) = console::read_text(
        "Код или символ: ",
        false,
    ) else {
        return Ok(Flow::Stop);
    };

    match special_chars::parse_char_input(&raw) {
        Ok(character) => {
            session.config.remappings.insert(
                key,
                Remapping::SpecialChar {
                    value: character.to_string(),
                    label: None,
                },
            );
            session.mark_dirty();
            console::print_line(&format!(
                "Клавише {key} назначен символ {character} (U+{:04X}). Не забудьте сохранить.",
                character as u32
            ));
        }
        Err(err) => console::print_line(&format!("Не удалось разобрать ввод: {err}")),
    }

    Ok(Flow::Continue)
}

fn set_datetime(session: &mut Session, key: KeyId) -> Result<Flow> {
    print_formats();
    let Some(number) = console::read_number_in_range("Номер формата: ", 1, FORMATS.len()) else {
        return Ok(Flow::Stop);
    };

    let Some(preset) = FORMATS.get(number - 1) else {
        console::print_line("Формат с таким номером не найден.");
        return Ok(Flow::Continue);
    };

    session.config.remappings.insert(
        key,
        Remapping::DateTime {
            format: preset.format.to_string(),
        },
    );
    session.mark_dirty();
    console::print_line(&format!(
        "Клавише {key} назначрован формат даты/времени {} ({}). Не забудьте сохранить.",
        preset.format, preset.description
    ));
    Ok(Flow::Continue)
}

fn remove_mapping(session: &mut Session, key: KeyId) -> Result<Flow> {
    if session.config.remappings.remove(&key).is_none() {
        console::print_line(&format!("Для клавиши {key} назначение не задано."));
        return Ok(Flow::Continue);
    }

    session.mark_dirty();
    console::print_line(&format!("Назначение для клавиши {key} удалено. Не забудьте сохранить."));
    Ok(Flow::Continue)
}

fn print_catalog() {
    console::print_line("");
    console::print_line("=== Спецсимволы ===");
    for (index, entry) in CATALOG.iter().enumerate() {
        console::print_line(&format!(
            "{:>3}. {}  {:<9} {}",
            index + 1,
            entry.value,
            entry.code,
            entry.name
        ));
    }
}

fn print_formats() {
    console::print_line("");
    console::print_line("=== Форматы даты и времени ===");
    for (index, preset) in FORMATS.iter().enumerate() {
        console::print_line(&format!("{:>3}. {:<28} {}", index + 1, preset.format, preset.description));
    }
}

// --- Целевые процессы ----------------------------------------------------

fn manage_targets(session: &mut Session) -> Result<Flow> {
    loop {
        console::print_line("");
        console::print_line("=== Целевые процессы ===");
        if session.config.target_processes.is_empty() {
            console::print_line("Сейчас список пуст — перехват работает глобально.");
        } else {
            for (index, filter) in session.config.target_processes.iter().enumerate() {
                console::print_line(&format!("  {}. {}", index + 1, filter.describe()));
            }
        }
        console::print_line("");
        console::print_line("  1. Показать список");
        console::print_line("  2. Добавить процесс вручную");
        console::print_line("  3. Выбрать из запущенных процессов");
        console::print_line("  4. Удалить фильтр");
        console::print_line("  5. Очистить список (работать глобально)");
        console::print_line("  0. Назад");

        let Some(choice) = console::read_number_in_range("Выбор: ", 0, TARGETS_MENU_SIZE) else {
            return Ok(Flow::Stop);
        };

        match choice {
            1 => {
                show_targets(&session.config);
                Flow::Continue
            }
            2 => add_target_manually(session)?,
            3 => add_target_from_running(session)?,
            4 => remove_target(session)?,
            5 => clear_targets(session)?,
            _ => return Ok(Flow::Continue),
        };
    }
}

fn show_targets(config: &Config) {
    console::print_line("");
    if config.target_processes.is_empty() {
        console::print_line("Список целевых процессов пуст — перехват глобальный.");
    } else {
        for (index, filter) in config.target_processes.iter().enumerate() {
            console::print_line(&format!("  {}. {}", index + 1, filter.describe()));
        }
    }
}

fn add_target_manually(session: &mut Session) -> Result<Flow> {
    let name = console::read_text(
        "Имя процесса (например notepad.exe), пусто чтобы пропустить: ",
        true,
    );
    let Some(name) = name else {
        return Ok(Flow::Stop);
    };

    let path = console::read_text("Полный путь к файлу, пусто чтобы пропустить: ", true);
    let Some(path) = path else {
        return Ok(Flow::Stop);
    };

    let title_regex = console::read_text(
        "Регулярное выражение к заголовку окна, пусто чтобы пропустить: ",
        true,
    );
    let Some(title_regex) = title_regex else {
        return Ok(Flow::Stop);
    };

    let filter = TargetProcess {
        name: clean(&name),
        path: clean(&path),
        title_regex: clean(&title_regex),
    };

    if filter.is_empty() {
        console::print_line("Не заполнено ни одно поле, фильтр не добавлен.");
        return Ok(Flow::Continue);
    }

    if let Some(pattern) = filter.title_regex.as_deref() {
        if let Err(err) = regex::Regex::new(pattern) {
            console::print_line(&format!("Некорректное регулярное выражение: {err}"));
            return Ok(Flow::Continue);
        }
    }

    session.config.target_processes.push(filter);
    session.mark_dirty();
    console::print_line("Фильтр добавлен. Не забудьте сохранить.");
    Ok(Flow::Continue)
}

fn add_target_from_running(session: &mut Session) -> Result<Flow> {
    let processes = match process_info::default_provider().running_processes() {
        Ok(processes) => processes,
        Err(err) => {
            console::print_line(&format!("Не удалось получить список процессов: {err:#}"));
            return Ok(Flow::Continue);
        }
    };

    if processes.is_empty() {
        console::print_line("Запущенные процессы не найдены.");
        return Ok(Flow::Continue);
    }

    print_processes(&processes);
    let Some(number) = console::read_number_in_range("Номер процесса: ", 1, processes.len()) else {
        return Ok(Flow::Stop);
    };

    let Some(entry) = processes.get(number - 1) else {
        console::print_line("Процесс с таким номером не найден.");
        return Ok(Flow::Continue);
    };

    let title_regex = console::read_text(
        "Регулярное выражение к заголовку окна (пусто чтобы пропустить): ",
        true,
    );
    let Some(title_regex) = title_regex else {
        return Ok(Flow::Stop);
    };

    if let Some(pattern) = clean(&title_regex) {
        if let Err(err) = regex::Regex::new(&pattern) {
            console::print_line(&format!("Некорректное регулярное выражение: {err}"));
            return Ok(Flow::Continue);
        }
    }

    let already_present = session.config.target_processes.iter().any(|filter| {
        filter.name.as_deref().is_some_and(|name| {
            name.trim().eq_ignore_ascii_case(entry.name.trim())
        })
    });
    if already_present {
        console::print_line(&format!("Процесс {} уже есть в списке.", entry.name));
        return Ok(Flow::Continue);
    }

    let mut filter = TargetProcess::new(entry.name.clone());
    filter.path = entry.path.clone();
    filter.title_regex = clean(&title_regex);

    session.config.target_processes.push(filter);
    session.mark_dirty();
    console::print_line(&format!(
        "Добавлен процесс {} (PID {}). Не забудьте сохранить.",
        entry.name, entry.pid
    ));
    Ok(Flow::Continue)
}

fn remove_target(session: &mut Session) -> Result<Flow> {
    if session.config.target_processes.is_empty() {
        console::print_line("Список целевых процессов пуст.");
        return Ok(Flow::Continue);
    }

    show_targets(&session.config);
    let Some(number) =
        console::read_number_in_range("Номер фильтра для удаления: ", 1, session.config.target_processes.len())
    else {
        return Ok(Flow::Stop);
    };

    if number > session.config.target_processes.len() {
        console::print_line("Фильтр с таким номером не найден.");
        return Ok(Flow::Continue);
    }

    let removed = session.config.target_processes.remove(number - 1);
    session.mark_dirty();
    console::print_line(&format!("Фильтр удалён: {}", removed.describe()));
    console::print_line("Не забудьте сохранить.");
    Ok(Flow::Continue)
}

fn clear_targets(session: &mut Session) -> Result<Flow> {
    if session.config.target_processes.is_empty() {
        console::print_line("Список и так пуст.");
        return Ok(Flow::Continue);
    }

    let confirmed = console::confirm(
        "Удалить все фильтры? Перехват будет работать глобально.",
        false,
    );
    match confirmed {
        Some(true) => {
            session.config.target_processes.clear();
            session.mark_dirty();
            console::print_line("Список очищен. Перехват работает глобально. Не забудьте сохранить.");
        }
        _ => console::print_line("Отменено."),
    }

    Ok(Flow::Continue)
}

// --- Параметры -----------------------------------------------------------

fn manage_settings(session: &mut Session) -> Result<Flow> {
    loop {
        console::print_line("");
        console::print_line("=== Параметры ===");
        console::print_line(&format!(
            "  1. Уровень журнала: {}",
            session.config.settings.log_level
        ));
        console::print_line(&format!(
            "  2. Перечитывать конфигурацию при изменении файла: {}",
            on_off(session.config.settings.reload_config_on_change)
        ));
        console::print_line(&format!(
            "  3. Исключать собственное окно: {}",
            on_off(session.config.settings.exclude_own_process)
        ));
        console::print_line("  0. Назад");

        let Some(choice) = console::read_number_in_range("Выбор: ", 0, SETTINGS_MENU_SIZE) else {
            return Ok(Flow::Stop);
        };

        match choice {
            1 => {
                console::print_line(&format!(
                    "Уровни: {}",
                    crate::config::Settings::LEVELS.join(", ")
                ));
                let Some(level) = console::read_text("Уровень журнала: ", false) else {
                    return Ok(Flow::Stop);
                };
                let normalized = level.trim().to_ascii_lowercase();
                if crate::config::Settings::is_valid_level(&normalized) {
                    session.config.settings.log_level = normalized;
                    session.mark_dirty();
                    console::print_line("Уровень журнала изменён. Не забудьте сохранить.");
                } else {
                    console::print_line("Неизвестный уровень журнала.");
                }
            }
            2 => {
                session.config.settings.reload_config_on_change =
                    !session.config.settings.reload_config_on_change;
                session.mark_dirty();
                console::print_line(&format!(
                    "Перечитывание конфигурации: {}",
                    on_off(session.config.settings.reload_config_on_change)
                ));
            }
            3 => {
                session.config.settings.exclude_own_process =
                    !session.config.settings.exclude_own_process;
                session.mark_dirty();
                console::print_line(&format!(
                    "Исключение собственного окна: {}",
                    on_off(session.config.settings.exclude_own_process)
                ));
            }
            _ => return Ok(Flow::Continue),
        }
    }
}

fn on_off(value: bool) -> &'static str {
    if value {
        "включено"
    } else {
        "выключено"
    }
}

// --- Просмотр, сохранение, выход ----------------------------------------

fn show_config(session: &Session) {
    console::print_line("");
    console::print_line("=== Конфигурация ===");
    console::print_line(&format!("Файл: {}", session.path.display()));
    console::print_line(&format!("Версия схемы: {}", session.config.version));
    console::print_line(&format!("Уровень журнала: {}", session.config.settings.log_level));
    console::print_line(&format!(
        "Перечитывать при изменении: {}",
        on_off(session.config.settings.reload_config_on_change)
    ));
    console::print_line(&format!(
        "Исключать своё окно: {}",
        on_off(session.config.settings.exclude_own_process)
    ));

    console::print_line("");
    if session.config.target_processes.is_empty() {
        console::print_line("Целевые процессы: не заданы (глобально)");
    } else {
        console::print_line("Целевые процессы:");
        for filter in &session.config.target_processes {
            console::print_line(&format!("  • {}", filter.describe()));
        }
    }

    console::print_line("");
    if session.config.remappings.is_empty() {
        console::print_line("Назначения клавиш отсутствуют.");
    } else {
        console::print_line("Назначения клавиш:");
        for (key, remapping) in &session.config.remappings {
            console::print_line(&format!("  {key} — {}", remapping.describe()));
        }
    }

    if session.dirty {
        console::print_line("");
        console::print_line("Есть несохранённые изменения.");
    }
}

fn reload_config(session: &mut Session) -> Result<()> {
    if session.dirty {
        let discard = console::confirm(
            "Есть несохранённые изменения. Перечитать файл и отбросить изменения?",
            false,
        );
        if discard != Some(true) {
            return Ok(());
        }
    }

    match Config::load_with_outcome(&session.path)? {
        LoadOutcome::Loaded(config) => {
            session.config = config;
            session.dirty = false;
            console::print_line("Конфигурация перечитана.");
        }
        LoadOutcome::Missing => {
            session.config = Config::default();
            session.dirty = false;
            console::print_line("Файл не найден, загружена конфигурация по умолчанию.");
        }
        LoadOutcome::Invalid { error } => {
            console::print_line(&format!("Файл не прошёл проверку: {error}"));
            session.config = Config::default();
            session.dirty = false;
            console::print_line("Загружена конфигурация по умолчанию.");
        }
        LoadOutcome::Corrupted { error, backup } => {
            console::print_line(&format!("Файл повреждён: {error}"));
            if let Some(backup_path) = backup {
                console::print_line(&format!(
                    "Резервная копия сохранена: {}",
                    backup_path.display()
                ));
            }
            session.config = Config::default();
            session.dirty = false;
            console::print_line("Загружена конфигурация по умолчанию.");
        }
    }

    Ok(())
}

fn save_config(session: &mut Session) -> Result<()> {
    if let Err(err) = session.config.validate() {
        console::print_line(&format!("Конфигурация не проходит проверку: {err:#}"));
        return Ok(());
    }

    match Config::save_atomic(&session.path, &session.config) {
        Ok(()) => {
            session.dirty = false;
            console::print_line(&format!(
                "Конфигурация сохранена: {}",
                session.path.display()
            ));
        }
        Err(err) => console::print_line(&format!("Не удалось сохранить: {err:#}")),
    }

    Ok(())
}

fn leave_session(session: &mut Session) -> Result<()> {
    if !session.dirty {
        return Ok(());
    }

    let save = console::confirm("Есть несохранённые изменения. Сохранить?", true);
    if save == Some(true) {
        save_config(session)?;
    }

    Ok(())
}

fn clean(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}