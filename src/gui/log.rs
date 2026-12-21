//! Вкладка «Журнал»: хвост keyremapper.log с кнопками обновления.

use eframe::egui;

use crate::ui_style::{card, section_header};

impl super::GuiApp {
    /// Читает последние 200 строк журнала; файл отсутствует — не ошибка.
    fn reload_log(&mut self) {
        let path = crate::config::default_log_path();
        self.log_text = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let lines: Vec<&str> = text.lines().collect();
                let start = lines.len().saturating_sub(200);
                let tail = lines[start..].join("\n");
                if tail.trim().is_empty() {
                    "Журнал пуст или ещё не создан".to_string()
                } else {
                    tail
                }
            }
            Err(_) => "Журнал пуст или ещё не создан".to_string(),
        };
        self.log_loaded = true;
    }

    /// Вкладка «Журнал»: последние 200 строк keyremapper.log.
    pub(super) fn draw_log_tab(&mut self, ui: &mut egui::Ui) {
        if !self.log_loaded {
            // Файл читаем один раз при открытии, дальше — по кнопке «Обновить».
            self.reload_log();
        }
        let path = crate::config::default_log_path();
        card(ui, |ui| {
            section_header(ui, "Журнал", |ui| {
                if ui.button("Обновить").clicked() {
                    self.reload_log();
                }
                #[cfg(windows)]
                {
                    if ui.button("Открыть папку").clicked() {
                        if let Some(dir) = path.parent() {
                            let _ = std::process::Command::new("explorer").arg(dir).spawn();
                        }
                    }
                    if ui.button("Открыть файл").clicked() {
                        let _ = std::process::Command::new("notepad").arg(&path).spawn();
                    }
                }
            });
            ui.add_space(2.0);
            ui.weak(format!("Файл: {}", path.display()));
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(&self.log_text).monospace().size(12.0));
                });
        });
    }
}