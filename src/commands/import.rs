use std::path::Path;

use anyhow::{Context, Result};

use crate::config::Config;
use crate::console;

use super::resolve_config_path;

/// Импортирует конфигурацию из файла: проверяет её и сохраняет в целеной путь
/// (основной конфиг, профиль или явный `--config`).
pub fn execute(file: &Path, config: Option<&Path>, profile: Option<&str>) -> Result<()> {
    let raw = std::fs::read_to_string(file)
        .with_context(|| format!("не удалось прочитать {}", file.display()))?;
    let raw = raw.trim_start_matches('\u{FEFF}');

    let imported: Config = serde_json::from_str(raw)
        .with_context(|| format!("{} не похож на конфигурацию KeyRemapper", file.display()))?;
    imported.validate()?;

    let target = resolve_config_path(config, profile);
    Config::save_atomic(&target, &imported)?;

    let target_name = match profile {
        Some(name) => format!("профиль {name:?}"),
        None => "конфигурация".to_string(),
    };
    console::print_line(&format!(
        "{target_name} импортирована из {} и сохранена в: {}",
        file.display(),
        target.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_writes_validated_config() {
        let dir = std::env::temp_dir().join(format!("kr-import-test-{}-a", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut config = Config::default();
        config.hotstrings.push(crate::config::Hotstring {
            trigger: ";привет".to_string(),
            value: "Здравствуйте!".to_string(),
        });
        let source = dir.join("import-source.json");
        std::fs::write(&source, serde_json::to_string_pretty(&config).unwrap()).unwrap();

        let target = dir.join("target.json");
        execute(&source, Some(&target), None).unwrap();

        let loaded = Config::load(&target).unwrap();
        assert_eq!(loaded.hotstrings.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_rejects_invalid_config() {
        let dir = std::env::temp_dir().join(format!("kr-import-test-{}-b", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Не JSON.
        let source = dir.join("bad.json");
        std::fs::write(&source, "{ это не JSON").unwrap();
        let target = dir.join("target.json");
        assert!(execute(&source, Some(&target), None).is_err());

        // JSON, но невалидная конфигурация (пустой триггер автозамены).
        let source = dir.join("invalid.json");
        std::fs::write(
            &source,
            r#"{"version": 1, "hotstrings": [{"trigger": "", "value": "текст"}]}"#,
        )
        .unwrap();
        assert!(execute(&source, Some(&target), None).is_err());
        assert!(!target.exists(), "невалидный файл не должен создаваться");

        let _ = std::fs::remove_dir_all(&dir);
    }
}