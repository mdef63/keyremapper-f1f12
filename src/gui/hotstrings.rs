//! Вкладка «Автозамена»: редактирование строк hotstring с живой проверкой.

use eframe::egui;

use crate::config::Hotstring;
use super::{ERROR_COLOR, PendingDelete, WARNING_COLOR};

impl super::GuiApp {
    pub(super) fn draw_hotstrings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Автозамена при наборе");
        ui.colored_label(
            egui::Color32::GRAY,
            "Напечатали триггер и разделитель (пробел, знак препинания, Enter) — триггер заменяется текстом.",
        );
        ui.add_space(6.0);

        let mut hotstring_search = std::mem::take(&mut self.state.hotstring_search);
        let mut remove_index: Option<usize> = None;
        let mut edits: Vec<(usize, String, String)> = Vec::new();

        // Снимок настроек до цикла: внутри итерации конфиг уже занят заимствованием.
        let settings = self.state.config.settings.clone();
        let query = hotstring_search.trim().to_lowercase();
        let total = self.state.config.hotstrings.len();
        let matched: Vec<usize> = self
            .state
            .config
            .hotstrings
            .iter()
            .enumerate()
            .filter(|(_, hotstring)| {
                query.is_empty()
                    || hotstring.trigger.to_lowercase().contains(&query)
                    || hotstring.value.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        // Триггеры в нижнем регистре — для подсветки дубликатов.
        let triggers_lower: Vec<String> = self
            .state
            .config
            .hotstrings
            .iter()
            .map(|hotstring| hotstring.trigger.trim().to_lowercase())
            .collect();

        ui.horizontal(|ui| {
            ui.label("Поиск:");
            ui.add(
                egui::TextEdit::singleline(&mut hotstring_search)
                    .hint_text("триггер или значение")
                    .desired_width(160.0),
            );
            ui.weak(format!("Найдено: {} из {}", matched.len(), total));
        });
        ui.add_space(4.0);

        for (index, hotstring) in self.state.config.hotstrings.iter().enumerate() {
            if !matched.contains(&index) {
                continue;
            }
            let mut trigger = hotstring.trigger.clone();
            let mut value = hotstring.value.clone();
            let trigger_key = trigger.trim().to_lowercase();
            let duplicate = !trigger_key.is_empty()
                && triggers_lower
                    .iter()
                    .filter(|item| *item == &trigger_key)
                    .count()
                    > 1;

            ui.push_id(index, |ui| {
                ui.group(|ui| {
                    // Живая проверка: предупреждения не блокируют редактирование,
                    // но помогают заметить проблему до сохранения.
                    if trigger.trim().is_empty() && !value.trim().is_empty() {
                        ui.colored_label(
                            WARNING_COLOR,
                            "⚠ Триггер пуст — заполните его или удалите строку",
                        );
                    }
                    if !trigger.trim().is_empty() && trigger.chars().any(char::is_whitespace) {
                        ui.colored_label(ERROR_COLOR, "⚠ Триггер не должен содержать пробелы");
                    }
                    if !trigger.trim().is_empty() && value.trim().is_empty() {
                        ui.colored_label(WARNING_COLOR, "⚠ Значение пустое");
                    }
                    if duplicate {
                        ui.colored_label(
                            ERROR_COLOR,
                            "⚠ Повторяющийся триггер (регистр не учитывается)",
                        );
                    }

                    ui.horizontal(|ui| {
                        let trigger_view = if trigger.trim().is_empty() {
                            "новый триггер".to_string()
                        } else {
                            trigger.clone()
                        };
                        ui.label(format!("{}. {trigger_view}", index + 1));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Удалить").clicked() {
                                remove_index = Some(index);
                            }
                        });
                    });

                    if ui
                        .add(egui::TextEdit::singleline(&mut trigger).hint_text(";договор"))
                        .changed()
                    {
                        edits.push((index, trigger.clone(), value.clone()));
                    }

                    if ui
                        .add(egui::TextEdit::multiline(&mut value).hint_text("Текст, который вставится"))
                        .changed()
                    {
                        edits.push((index, trigger.clone(), value.clone()));
                    }

                    // Маленький предпросмотр значения с подстановками.
                    if !value.trim().is_empty() {
                        let expanded = crate::placeholders::expand(&value, &settings);
                        let truncated: String = expanded.chars().take(100).collect();
                        ui.colored_label(
                            egui::Color32::GRAY,
                            format!("Предпросмотр: {truncated}"),
                        );
                    }
                });
            });
        }

        // Правки в одном кадре обычно относятся к одной строке: снимок в
        // историю один, серия склеивается по индексу строки.
        if let Some((index, _, _)) = edits.first() {
            self.state.push_history_coalesced(&format!("hotstring:{index}"));
        }

        for (index, trigger, value) in edits {
            let Some(hotstring) = self.state.config.hotstrings.get_mut(index) else {
                continue;
            };
            hotstring.trigger = trigger;
            hotstring.value = value;
        }

        if let Some(index) = remove_index {
            self.state.pending_delete = Some(PendingDelete::Hotstring(index));
        }

        ui.add_space(6.0);
        if ui.button("Добавить строку автозамены").clicked() {
            self.state.push_history();
            self.state
                .config
                .hotstrings
                .push(Hotstring { trigger: String::new(), value: String::new() });
        }

        ui.add_space(4.0);
        ui.colored_label(
            egui::Color32::GRAY,
            "Триггер — без пробелов, регистр не учитывается. Начинайте со спецсимвола (;договор), чтобы замены не срабатывали внутри обычных слов. Разделитель повторится после вставленного текста.",
        );

        self.state.hotstring_search = hotstring_search;
    }
}