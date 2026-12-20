use std::path::{Path, PathBuf};

use crate::config::Config;

pub mod configure;
pub mod export;
pub mod import;
pub mod list_processes;
pub mod run;

/// Определяет путь к конфигурации: явный путь, профиль или путь по умолчанию.
///
/// Приоритет: явный `--config` > `--profile` > `config.json` по умолчанию.
pub fn resolve_config_path(explicit: Option<&Path>, profile: Option<&str>) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    if let Some(name) = profile {
        return Config::profile_path(name);
    }
    Config::default_path()
}