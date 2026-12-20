use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "keyremapper",
    version,
    about = "Переназначение клавиш F1-F12: вставка текста, спецсимволов и даты/времени",
    long_about = "Программа перехватывает клавиши F1-F12 и вставляет вместо них настраиваемый \
                  текст, специальный символ или текущие дату/время.\n\n\
                  Перехват срабатывает только в выбранных приложениях, либо глобально, если \
                  список процессов пуст."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Интерактивная настройка на русском языке
    Configure {
        /// Путь к файлу конфигурации
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Имя профиля (config-<name>.json рядом с основным конфигом)
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
        /// Запустить GUI-редактор вместо консольного мастера.
        /// В сборке без фичи `gui` флаг принимается, но отклоняется в `main`.
        #[arg(long)]
        gui: bool,
    },
    /// Запуск перехвата клавиш F1-F12
    Run {
        /// Путь к файлу конфигурации
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Имя профиля (config-<name>.json рядом с основным конфигом)
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
        /// Перечитывать конфигурацию при изменении файла
        #[arg(long)]
        watch_config: bool,
        /// Тихий режим: не выводить сообщения в консоль, работать в фоне
        #[arg(long)]
        minimized: bool,
        /// Зарегистрировать автозапуск вместе с Windows и запустить перехват
        #[arg(long)]
        autostart: bool,
    },
    /// Показать запущенные процессы и добавить их в фильтр
    ListProcesses {
        /// Путь к файлу конфигурации
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
    },
    /// Управление автозапуском программы вместе с Windows
    Autostart {
        /// Зарегистрировать автозапуск
        #[arg(long, conflicts_with = "disable")]
        enable: bool,
        /// Убрать программу из автозапуска
        #[arg(long, conflicts_with = "enable")]
        disable: bool,
    },
    /// Список профилей конфигурации
    Profiles,
    /// Выгрузить конфигурацию в файл (для переноса и резервных копий)
    Export {
        /// Путь к файлу конфигурации
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Имя профиля (config-<name>.json рядом с основным конфигом)
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
        /// Файл назначения
        #[arg(long, short, value_name = "FILE")]
        to: PathBuf,
    },
    /// Загрузить конфигурацию из файла
    Import {
        /// Файл с конфигурацией
        file: PathBuf,
        /// Путь к файлу конфигурации назначения
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Имя профиля назначения (config-<name>.json рядом с основным конфигом)
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
    },
}