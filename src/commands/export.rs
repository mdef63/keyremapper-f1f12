use std::path::Path;

use anyhow::{Result, bail};

use crate::config::{Config, LoadOutcome};
use crate::console;

use super::resolve_config_path;

/// Выгружает конфигурацию (основную или профиль) в указанный файл.
pub fn execute(config: Option<&Path>, profile: Option<&str>, to: &Path) -> Result<()> {
    let path = resolve_config_path(config, profile);

    let cfg = match Config::load_with_outcome(&path)? {
        LoadOutcome::Loaded(cfg) => cfg,
        LoadOutcome::Missing => bail!("конфигурация не найдена: {}", path.display()),
        LoadOutcome::Invalid { error } => {
            bail!("конфигурация не прошла проверку: {error}");
        }
        LoadOutcome::Corrupted { error, backup } => {
            let mut message = format!("конфигурация повреждена: {error}");
            if let Some(backup) = backup {
                message.push_str(&format!("\nРезервная копия: {}", backup.display()));
            }
            bail!(message);
        }
    };

    Config::save_atomic(to, &cfg)?;
    console::print_line(&format!(
        "Конфигурация {} выгружена в: {}",
        describe_source(profile),
        to.display()
    ));
    Ok(())
}

fn describe_source(profile: Option<&str>) -> String {
    match profile {
        Some(name) => format!("профиль {name:?}"),
        None => "файл".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_missing_config_returns_error() {
        let dir = std::env::temp_dir().join(format!("kr-export-test-{}-a", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let missing = dir.join("no-such-config.json");
        let target = dir.join("export.json");
        let result = execute(Some(&missing), None, &target);
        assert!(result.is_err());
        assert!(!target.exists(), "целевой файл не должен создаваться");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_writes_copy_of_config() {
        let dir = std::env::temp_dir().join(format!("kr-export-test-{}-b", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let source = dir.join("config.json");
        let mut config = Config::default();
        config.hotstrings.push(crate::config::Hotstring {
            trigger: ";д".to_string(),
            value: "договор".to_string(),
        });
        Config::save_atomic(&source, &config).unwrap();

        let target = dir.join("export.json");
        execute(Some(&source), None, &target).unwrap();

        let loaded = Config::load(&target).unwrap();
        assert_eq!(loaded, config);

        let _ = std::fs::remove_dir_all(&dir);
    }
}