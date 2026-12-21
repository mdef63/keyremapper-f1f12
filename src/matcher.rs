use regex::Regex;

use crate::config::TargetProcess;
use crate::process_info::ForegroundInfo;

/// Приводит путь к сравниваемому виду: нижний регистр, обратные косые черты,
/// без лишних разделителей и завершающего разделителя.
pub fn normalize_path(path: &str) -> String {
    let mut result = String::with_capacity(path.len());
    let mut previous_was_separator = false;

    for ch in path.trim().chars() {
        if ch == '/' || ch == '\\' {
            if !previous_was_separator {
                result.push('\\');
            }
            previous_was_separator = true;
        } else {
            for lowered in ch.to_lowercase() {
                result.push(lowered);
            }
            previous_was_separator = false;
        }
    }

    let without_trailing = result.trim_end_matches('\\');
    // Корень вида "C:\" сохраняем целиком.
    if without_trailing.len() == 2 && without_trailing.ends_with(':') {
        result
    } else {
        without_trailing.to_string()
    }
}

/// Сравнение имён процессов без учёта регистра и без учёта суффикса `.exe`.
pub fn names_match(left: &str, right: &str) -> bool {
    let left = left.trim().to_ascii_lowercase();
    let right = right.trim().to_ascii_lowercase();

    if left == right {
        return true;
    }

    let left_stem = left.strip_suffix(".exe").unwrap_or(left.as_str());
    let right_stem = right.strip_suffix(".exe").unwrap_or(right.as_str());
    !left_stem.is_empty() && left_stem == right_stem
}

/// Проверка одного фильтра. Если в фильтре задано несколько полей,
/// должны совпасть все заданные.
pub fn filter_matches(filter: &TargetProcess, foreground: &ForegroundInfo) -> bool {
    if let Some(expected) = non_empty(&filter.name) {
        let Some(actual) = foreground.name.as_deref() else {
            log::debug!("фильтр по имени: имя процесса недоступно");
            return false;
        };
        if !names_match(expected, actual) {
            return false;
        }
    }

    if let Some(expected) = non_empty(&filter.path) {
        let Some(actual) = foreground.path.as_deref() else {
            log::debug!("фильтр по пути: путь процесса недоступен");
            return false;
        };
        if normalize_path(expected) != normalize_path(actual) {
            return false;
        }
    }

    if let Some(pattern) = non_empty(&filter.title_regex) {
        let Some(title) = foreground.title.as_deref() else {
            log::debug!("фильтр по заголовку: заголовок окна недоступен");
            return false;
        };
        match Regex::new(pattern) {
            Ok(regex) => {
                if !regex.is_match(title) {
                    return false;
                }
            }
            Err(err) => {
                log::warn!("неверное title_regex {pattern:?}: {err}");
                return false;
            }
        }
    }

    true
}

/// Пустой список фильтров означает работу глобально.
pub fn any_matches(filters: &[TargetProcess], foreground: &ForegroundInfo) -> bool {
    if filters.is_empty() {
        return true;
    }
    filters.iter().any(|filter| filter_matches(filter, foreground))
}

fn non_empty(field: &Option<String>) -> Option<&str> {
    field.as_deref().map(str::trim).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn foreground() -> ForegroundInfo {
        ForegroundInfo {
            pid: 4242,
            name: Some("notepad.exe".to_string()),
            path: Some("C:\\Windows\\System32\\notepad.exe".to_string()),
            title: Some("безымянный — Блокнот".to_string()),
        }
    }

    #[test]
    fn empty_filter_list_matches_everything() {
        assert!(any_matches(&[], &foreground()));
    }

    #[test]
    fn matches_by_name_case_insensitive() {
        let filter = TargetProcess::new("Notepad.EXE");
        assert!(filter_matches(&filter, &foreground()));

        let filter = TargetProcess::new("notepad.exe");
        assert!(filter_matches(&filter, &foreground()));
    }

    #[test]
    fn matches_name_without_exe_suffix() {
        let filter = TargetProcess::new("notepad");
        assert!(filter_matches(&filter, &foreground()));
    }

    #[test]
    fn does_not_match_other_process() {
        let filter = TargetProcess::new("chrome.exe");
        assert!(!filter_matches(&filter, &foreground()));
    }

    #[test]
    fn matches_by_path_with_normalized_separators() {
        let filter = TargetProcess {
            name: None,
            path: Some("c:/windows/system32/NOTEPAD.EXE".to_string()),
            title_regex: None,
        };
        assert!(filter_matches(&filter, &foreground()));
    }

    #[test]
    fn filter_with_inner_spaces_matches() {
        // Пробелы внутри пути — нормальные символы, сравнение не должно их ломать.
        let filter = TargetProcess {
            name: None,
            path: Some("C:\\Program Files\\App\\app.exe".to_string()),
            title_regex: None,
        };
        let mut foreground = foreground();
        foreground.path = Some("C:\\Program Files\\App\\app.exe".to_string());
        assert!(filter_matches(&filter, &foreground));
    }

    #[test]
    fn does_not_match_different_path() {
        let filter = TargetProcess {
            name: None,
            path: Some("D:\\Tools\\notepad.exe".to_string()),
            title_regex: None,
        };
        assert!(!filter_matches(&filter, &foreground()));
    }

    #[test]
    fn matches_by_title_regex() {
        let filter = TargetProcess {
            name: None,
            path: None,
            title_regex: Some("Блокнот".to_string()),
        };
        assert!(filter_matches(&filter, &foreground()));
    }

    #[test]
    fn title_regex_is_case_sensitive_by_default() {
        let filter = TargetProcess {
            name: None,
            path: None,
            title_regex: Some("(?i)БЛОКНОТ".to_string()),
        };
        assert!(filter_matches(&filter, &foreground()));
    }

    #[test]
    fn invalid_regex_never_matches() {
        let filter = TargetProcess {
            name: None,
            path: None,
            title_regex: Some("([unclosed".to_string()),
        };
        assert!(!filter_matches(&filter, &foreground()));
    }

    #[test]
    fn all_specified_fields_must_match() {
        let filter = TargetProcess {
            name: Some("notepad.exe".to_string()),
            path: Some("C:\\Windows\\System32\\notepad.exe".to_string()),
            title_regex: Some("Блокнот".to_string()),
        };
        assert!(filter_matches(&filter, &foreground()));

        let mut mismatched = foreground();
        mismatched.title = Some("Другое окно".to_string());
        assert!(!filter_matches(&filter, &mismatched));
    }

    #[test]
    fn missing_information_does_not_match() {
        let filter = TargetProcess {
            name: None,
            path: Some("C:\\Windows\\System32\\notepad.exe".to_string()),
            title_regex: None,
        };
        let mut no_path = foreground();
        no_path.path = None;
        assert!(!filter_matches(&filter, &no_path));
    }

    #[test]
    fn any_of_several_filters_may_match() {
        let filters = vec![
            TargetProcess::new("chrome.exe"),
            TargetProcess::new("notepad.exe"),
        ];
        assert!(any_matches(&filters, &foreground()));
    }

    #[test]
    fn no_filter_matches_returns_false() {
        let filters = vec![TargetProcess::new("chrome.exe")];
        assert!(!any_matches(&filters, &foreground()));
    }

    #[test]
    fn path_normalization_handles_edge_cases() {
        assert_eq!(normalize_path("C:\\Windows\\Notepad.exe"), "c:\\windows\\notepad.exe");
        assert_eq!(normalize_path("C:/Windows/Notepad.exe"), "c:\\windows\\notepad.exe");
        assert_eq!(normalize_path("C:\\\\Windows\\\\Notepad.exe"), "c:\\windows\\notepad.exe");
        assert_eq!(normalize_path("C:\\Windows\\"), "c:\\windows");
        assert_eq!(normalize_path("C:\\"), "c:\\");
        assert_eq!(normalize_path("  C:\\Windows  "), "c:\\windows");
    }

    #[test]
    fn name_matching_edge_cases() {
        assert!(names_match("notepad.exe", "NOTEPAD.EXE"));
        assert!(names_match(" notepad.exe ", "notepad"));
        assert!(!names_match("notepad.exe", "notepad++.exe"));
        assert!(!names_match("", "notepad.exe"));
        assert!(!names_match("notepad.exe", ""));
    }
}