//! Вкладка «Приложения»: целевые и исключённые процессы, окно выбора
//! из запущенных.

use eframe::egui;

use crate::config::TargetProcess;
use super::PendingDelete;

impl super::GuiApp {
    pub(super) fn draw_target_processes(&mut self, ui: &mut egui::Ui) {
        ui.heading("Целевые процессы");

        if self.state.config.target_processes.is_empty() {
            ui.label("Список пуст — перехват работает глобально, в любом окне.");
        }

        let mut remove_target: Option<usize> = None;
        let target_edits = draw_process_list(
            ui,
            &self.state.config.target_processes,
            &mut remove_target,
        );
        for edit in &target_edits {
            self.state
                .push_history_coalesced(&format!("target:{}", edit.index));
        }
        apply_process_edits(&mut self.state.config.target_processes, &target_edits);

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Добавить процесс").clicked() {
                self.state.push_history();
                self.state.config.target_processes.push(TargetProcess::new(""));
            }
            if ui.button("Выбрать из запущенных…").clicked() {
                self.process_picker_kind = ProcessListKind::Target;
                self.processes_picker_open = true;
                if self.state.processes_cache.is_none() {
                    self.state.processes_cache = Some(
                        crate::process_info::collect_running_processes().map_err(|e| e.to_string()),
                    );
                }
            }
        });

        ui.add_space(4.0);
        ui.colored_label(
            egui::Color32::GRAY,
            "Имя процесса ищется без учёта регистра. Путь и заголовок (Regex) можно не заполнять.",
        );

        ui.add_space(12.0);
        ui.heading("Исключённые процессы");
        ui.colored_label(
            egui::Color32::GRAY,
            "Исключение важнее фильтра: нажатия в окнах исключённых процессов игнорируются,\nдаже если процесс совпадает с целевым.",
        );
        ui.add_space(2.0);

        if self.state.config.excluded_processes.is_empty() {
            ui.label("Список пуст — исключения не заданы.");
        }

        let mut remove_excluded: Option<usize> = None;
        let excluded_edits = draw_process_list(
            ui,
            &self.state.config.excluded_processes,
            &mut remove_excluded,
        );
        for edit in &excluded_edits {
            self.state
                .push_history_coalesced(&format!("excluded:{}", edit.index));
        }
        apply_process_edits(&mut self.state.config.excluded_processes, &excluded_edits);

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Добавить процесс").clicked() {
                self.state.push_history();
                self.state.config.excluded_processes.push(TargetProcess::new(""));
            }
            if ui.button("Выбрать из запущенных…").clicked() {
                self.process_picker_kind = ProcessListKind::Excluded;
                self.processes_picker_open = true;
                if self.state.processes_cache.is_none() {
                    self.state.processes_cache = Some(
                        crate::process_info::collect_running_processes().map_err(|e| e.to_string()),
                    );
                }
            }
        });

        if let Some(index) = remove_target {
            self.state.pending_delete = Some(PendingDelete::Target(index));
        }
        if let Some(index) = remove_excluded {
            self.state.pending_delete = Some(PendingDelete::Excluded(index));
        }
    }

    /// Окно выбора целевого процесса из запущенных (кэш процессов в AppState).
    pub(super) fn draw_process_picker(&mut self, ctx: &egui::Context) {
        let mut search = std::mem::take(&mut self.processes_search);
        let mut close = false;
        let mut picked: Option<(String, Option<String>)> = None;

        egui::Window::new("Выбор из запущенных процессов")
            .default_size([560.0, 420.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Поиск:");
                    ui.add(egui::TextEdit::singleline(&mut search).hint_text("имя или путь"));
                });
                ui.separator();
                match &self.state.processes_cache {
                    Some(Ok(entries)) => {
                        let query = search.trim().to_lowercase();
                        // Дубли проверяются в том списке, куда добавим.
                        let existing = match self.process_picker_kind {
                            ProcessListKind::Target => &self.state.config.target_processes,
                            ProcessListKind::Excluded => &self.state.config.excluded_processes,
                        };
                        let added: Vec<String> = existing
                            .iter()
                            .filter_map(|filter| filter.name.as_deref().map(|n| n.to_lowercase()))
                            .collect();
                        ui.weak(format!("Процессов в списке: {}", entries.len()));
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for entry in entries {
                                    if !query.is_empty()
                                        && !entry.name.to_lowercase().contains(&query)
                                        && !entry
                                            .path
                                            .as_deref()
                                            .unwrap_or("")
                                            .to_lowercase()
                                            .contains(&query)
                                    {
                                        continue;
                                    }
                                    let already = added.contains(&entry.name.to_lowercase());
                                    let path_text =
                                        entry.path.as_deref().map(shorten_path).unwrap_or_default();
                                    ui.horizontal(|ui| {
                                        let response = ui.add(
                                            egui::Button::new(egui::RichText::new(format!(
                                                "{} (PID {}) {}",
                                                entry.name, entry.pid, path_text
                                            )))
                                            .min_size(egui::vec2(360.0, 0.0)),
                                        );
                                        if already {
                                            ui.colored_label(
                                                egui::Color32::GRAY,
                                                "уже добавлен",
                                            );
                                        } else if response.clicked() {
                                            picked = Some((entry.name.clone(), entry.path.clone()));
                                            close = true;
                                        }
                                    });
                                }
                            });
                    }
                    Some(Err(err)) => {
                        ui.colored_label(
                            egui::Color32::LIGHT_RED,
                            format!("Не удалось получить список процессов: {err}"),
                        );
                    }
                    None => {
                        ui.colored_label(egui::Color32::GRAY, "Список не загружен");
                    }
                }
                ui.add_space(6.0);
                if ui.button("Отмена").clicked() {
                    close = true;
                }
            });

        self.processes_search = search;
        if let Some((name, path)) = picked {
            self.state.push_history();
            let list = match self.process_picker_kind {
                ProcessListKind::Target => &mut self.state.config.target_processes,
                ProcessListKind::Excluded => &mut self.state.config.excluded_processes,
            };
            list.push(TargetProcess {
                name: Some(name.clone()),
                path,
                title_regex: None,
            });
            self.state
                .set_status((true, format!("Добавлен процесс {name}")));
        }
        if close {
            self.processes_picker_open = false;
            // При следующем открытии список processes соберём заново.
            self.state.processes_cache = None;
        }
    }
}

/// Сокращает длинный путь: хвост информативнее префикса в компактном списке.
pub(super) fn shorten_path(path: &str) -> String {
    const MAX: usize = 60;
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= MAX {
        return path.to_string();
    }
    let tail: String = chars[chars.len() - MAX..].iter().collect();
    format!("…{tail}")
}

/// Куда окно «Выбрать из запущенных…» добавляет выбранный процесс.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProcessListKind {
    Target,
    Excluded,
}

/// Сырые правки строки фильтра (без trim — пробелы в путях важны;
/// нормализация выполняется при сохранении).
pub(super) struct ProcessEdit {
    pub(super) index: usize,
    pub(super) name: String,
    pub(super) path: String,
    pub(super) title_regex: String,
}

/// Карточка одного процесса: имя, путь и заголовок (Regex).
/// Используется и для целевых, и для исключённых процессов;
/// `remove_index` получает индекс фильтра, запрошенного на удаление.
/// Правки только собираются и возвращаются — применяет их вызывающий код
/// (сначала снимок в историю, потом запись в конфиг).
fn draw_process_list(
    ui: &mut egui::Ui,
    processes: &[TargetProcess],
    remove_index: &mut Option<usize>,
) -> Vec<ProcessEdit> {
    let mut edits: Vec<ProcessEdit> = Vec::new();

    for (index, filter) in processes.iter().enumerate() {
        let mut name = filter.name.clone().unwrap_or_default();
        let mut path = filter.path.clone().unwrap_or_default();
        let mut title_regex = filter.title_regex.clone().unwrap_or_default();
        let description = filter.describe();

        ui.push_id(index, |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}. {description}", index + 1));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Удалить").clicked() {
                            *remove_index = Some(index);
                        }
                    });
                });

                ui.horizontal(|ui| {
                    ui.label("Имя:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut name)
                                .hint_text("notepad.exe")
                                .desired_width(180.0),
                        )
                        .changed()
                    {
                        edits.push(ProcessEdit {
                            index,
                            name: name.clone(),
                            path: path.clone(),
                            title_regex: title_regex.clone(),
                        });
                    }
                    ui.label("Путь:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut path)
                                .hint_text("необязательно")
                                .desired_width(180.0),
                        )
                        .changed()
                    {
                        edits.push(ProcessEdit {
                            index,
                            name: name.clone(),
                            path: path.clone(),
                            title_regex: title_regex.clone(),
                        });
                    }
                });

                if ui
                    .add(
                        egui::TextEdit::singleline(&mut title_regex)
                            .hint_text("заголовок окна (Regex, необязательно)"),
                    )
                    .changed()
                {
                    edits.push(ProcessEdit {
                        index,
                        name: name.clone(),
                        path: path.clone(),
                        title_regex: title_regex.clone(),
                    });
                }
            });
        });
    }

    edits
}

/// Применяет правки к фильтру: пустая строка → None, значения как введены.
pub(super) fn apply_process_edits(processes: &mut [TargetProcess], edits: &[ProcessEdit]) {
    for edit in edits {
        let Some(filter) = processes.get_mut(edit.index) else {
            continue;
        };
        filter.name = if edit.name.is_empty() { None } else { Some(edit.name.clone()) };
        filter.path = if edit.path.is_empty() { None } else { Some(edit.path.clone()) };
        filter.title_regex = if edit.title_regex.is_empty() {
            None
        } else {
            Some(edit.title_regex.clone())
        };
    }
}