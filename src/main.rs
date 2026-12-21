mod autostart;
mod cli;
mod commands;
mod config;
mod console;
mod ctrlc;
mod datetime;
#[cfg(feature = "gui")]
mod gui;
mod hook;
mod hotkey;
#[cfg(windows)]
mod hotstring;
#[cfg(windows)]
mod kbdhook;
mod input;
mod logging;
mod matcher;
mod placeholders;
mod process_info;
mod single_instance;
mod special_chars;
#[cfg(feature = "gui")]
mod theme;
#[cfg(windows)]
mod tray;
#[cfg(feature = "gui")]
mod ui_style;

use clap::Parser;

use cli::{Cli, Command};

fn main() {
    // Устанавливаем обработчик Ctrl+C ДО инициализации логирования,
    // чтобы env_logger не успел перехватить сигнал и завершить процесс.
    ctrlc::install();

    console::init();
    logging::init();

    let cli = Cli::parse();

    let result: anyhow::Result<()> = match cli.command {
        Some(Command::Configure { config, profile, gui }) => {
            #[cfg(feature = "gui")]
            if gui {
                if let Err(err) = run_gui(config.as_deref(), profile.as_deref()) {
                    eprintln!("Ошибка: {err:#}");
                    std::process::exit(1);
                }
                return;
            }
            if gui {
                eprintln!("GUI-редактор недоступен: программа собрана без фичи `gui`.");
                eprintln!("Пересоберите командой: cargo build --release --features gui");
                std::process::exit(1);
            }
            commands::configure::execute(config.as_deref(), profile.as_deref())
        }
        Some(Command::Run {
            config,
            profile,
            watch_config,
            minimized,
            autostart,
        }) => {
            if autostart {
                if let Err(err) = autostart::register() {
                    eprintln!("Ошибка: {err:#}");
                    std::process::exit(1);
                }
            }
            commands::run::execute(config.as_deref(), profile.as_deref(), watch_config, minimized)
        }
        Some(Command::ListProcesses { config }) => {
            commands::list_processes::execute(config.as_deref(), None)
        }
        Some(Command::Autostart { enable, disable }) => autostart_command(enable, disable),
        Some(Command::Export { config, profile, to }) => {
            commands::export::execute(config.as_deref(), profile.as_deref(), &to)
        }
        Some(Command::Import { file, config, profile }) => {
            commands::import::execute(&file, config.as_deref(), profile.as_deref())
        }
        Some(Command::Profiles) => {
            let profiles = config::Config::list_profiles();
            if profiles.is_empty() {
                console::print_line("Профили не найдены.");
                console::print_line("Создайте профиль: `keyremapper configure --profile <name>`.");
            } else {
                console::print_line("Доступные профили:");
                for name in &profiles {
                    console::print_line(&format!("  {name}"));
                }
            }
            Ok(())
        }
        None => {
            #[cfg(feature = "gui")]
            {
                run_gui(None, None)
            }
            #[cfg(not(feature = "gui"))]
            {
                run_launcher()
            }
        }
    };

    if let Err(err) = result {
        eprintln!("Ошибка: {err:#}");
        std::process::exit(1);
    }
}

/// Обработка подкоманды `autostart`: включение, отключение или показ статуса.
fn autostart_command(enable: bool, disable: bool) -> anyhow::Result<()> {
    if enable {
        autostart::register()?;
        console::print_line("Автозапуск вместе с Windows включён.");
    } else if disable {
        autostart::unregister()?;
        console::print_line("Автозапуск вместе с Windows отключён.");
    } else {
        match autostart::is_registered() {
            Ok(true) => console::print_line("Автозапуск вместе с Windows включён."),
            Ok(false) => console::print_line("Автозапуск вместе с Windows выключен."),
            Err(err) => console::print_line(&format!("Не удалось проверить автозапуск: {err:#}")),
        }
        console::print_line("Использование: `keyremapper autostart --enable` или `--disable`.");
    }
    Ok(())
}

/// Стартовое меню для запуска без аргументов (двойной клик по exe).
///
/// Используется только в сборке без фичи `gui`: при включённом GUI
/// двойной клик открывает окно редактора сразу.
#[cfg(not(feature = "gui"))]
fn run_launcher() -> anyhow::Result<()> {
    loop {
        console::print_line("");
        console::print_line("=== KeyRemapper ===");
        console::print_line("  1. Настроить клавиши и параметры");
        console::print_line("  2. Запустить перехват клавиш");
        console::print_line("  0. Выход");

        let Some(choice) = console::read_number_in_range("Выбор: ", 0, 2) else {
            return Ok(());
        };

        match choice {
            1 => {
                if let Err(err) = commands::configure::execute(None, None) {
                    console::print_line(&format!("Ошибка настройки: {err:#}"));
                }
            }
            2 => {
                // Перехват блокирует поток до закрытия окна или Ctrl+C.
                if let Err(err) = commands::run::execute(None, None, false, false) {
                    console::print_line(&format!("Ошибка: {err:#}"));
                }
            }
            _ => return Ok(()),
        }
    }
}

#[cfg(feature = "gui")]
fn run_gui(config_path: Option<&std::path::Path>, profile: Option<&str>) -> anyhow::Result<()> {
    let path = commands::resolve_config_path(config_path, profile);
    let config = match config::Config::load_with_outcome(&path)? {
        config::LoadOutcome::Loaded(cfg) => cfg,
        // Невалидный конфиг не «повреждён»: файл остаётся на месте,
        // сообщаем причину и завершаемся с ошибкой.
        config::LoadOutcome::Invalid { error } => {
            eprintln!("Файл конфигурации не прошёл проверку: {error}");
            return Err(anyhow::anyhow!(
                "конфигурация не прошла проверку: {error}"
            ));
        }
        _ => {
            eprintln!("Файл конфигурации не найден или повреждён. Создаю новый.");
            config::Config::default()
        }
    };

    gui::run(config, path).map_err(|err| anyhow::anyhow!("Ошибка GUI: {err}"))
}