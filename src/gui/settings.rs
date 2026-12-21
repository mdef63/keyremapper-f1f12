//! Вкладка «Параметры»: оформление, система, ввод и форматы.

use eframe::egui;

use crate::config::{MAX_PRE_INSERT_DELAY_MS, Settings, Theme};
use crate::hotkey::parse_hotkey;
use crate::ui_style::{apply_theme, card, section_header};
use super::ERROR_COLOR;

impl super::GuiApp {
    /// Вкладка «Параметры»: оформление, система, ввод и форматы.
    pub(super) fn draw_settings_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Состояние до любых правок на вкладке: смена темы не должна
        // молча сохранять чужие несохранённые изменения.
        let was_dirty = self.state.is_dirty();
        card(ui, |ui| {
            section_header(ui, "Оформление", |_| {});
            ui.add_space(4.0);
            let mut theme_changed = false;
            egui::ComboBox::from_id_source("theme")
                .width(260.0)
                .selected_text(self.state.config.settings.theme.title())
                .show_ui(ui, |ui| {
                    for theme in Theme::ALL {
                        if ui
                            .selectable_value(
                                &mut self.state.config.settings.theme,
                                theme,
                                theme.title(),
                            )
                            .changed()
                        {
                            theme_changed = true;
                        }
                    }
                });
            if theme_changed {
                // Тема — настройка программы, а не черновик клавиши:
                // применяем сразу к интерфейсу.
                let theme = self.state.config.settings.theme;
                self.dark = crate::theme::resolve(theme) == Some(true);
                apply_theme(ctx, self.dark);
                if was_dirty {
                    // Файл не пишем: вместе с темой ушли бы все остальные
                    // несохранённые правки, о которых пользователь не просил.
                    self.state.set_status((
                        true,
                        format!(
                            "Тема «{}» применена. Сохраните конфигурацию (Ctrl+S), \
                             чтобы она не потерялась после перезапуска",
                            theme.title()
                        ),
                    ));
                } else {
                    let path = self.active_path();
                    self.state.save(&path);
                    // При ошибке сообщение остаётся от save — не перетираем.
                    if self.state.status.as_ref().is_some_and(|(ok, _)| *ok) {
                        self.state.set_status((
                            true,
                            format!("Тема «{}» применена и сохранена", theme.title()),
                        ));
                    }
                }
            }
            ui.small(
                "Тема применяется сразу; сохраняется автоматически, только если нет других несохранённых правок",
            );
        });
        ui.add_space(12.0);

        card(ui, |ui| {
            section_header(ui, "Система", |_| {});
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Уровень журнала:");
                egui::ComboBox::from_id_source("log_level")
                    .width(260.0)
                    .selected_text(self.state.config.settings.log_level.clone())
                    .show_ui(ui, |ui| {
                        for level in Settings::LEVELS {
                            ui.selectable_value(
                                &mut self.state.config.settings.log_level,
                                level.to_string(),
                                level,
                            );
                        }
                    });
            });
            ui.add_space(4.0);
            let mut autostart = self.state.autostart;
            if ui.checkbox(&mut autostart, "Запускать вместе с Windows").changed() {
                let result = if autostart {
                    crate::autostart::register()
                } else {
                    crate::autostart::unregister()
                };
                match result {
                    Ok(()) => {
                        self.state.autostart = autostart;
                        self.state.set_status((
                            true,
                            if autostart {
                                "Автозапуск вместе с Windows включён".to_string()
                            } else {
                                "Автозапуск вместе с Windows отключён".to_string()
                            },
                        ));
                    }
                    Err(err) => {
                        self.state
                            .set_status((false, format!("Не удалось изменить автозапуск: {err:#}")));
                    }
                }
            }
            ui.small("Программа будет запускаться при входе в систему (тихо, в трей)");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Горячая клавиша переключения:");
                let mut toggle_hotkey = self.state.config.settings.toggle_hotkey.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut toggle_hotkey)
                            .hint_text("например: Ctrl+Shift+F12")
                            .desired_width(220.0),
                    )
                    .changed()
                {
                    self.state.config.settings.toggle_hotkey = toggle_hotkey;
                }
            });
            match parse_hotkey(self.state.config.settings.toggle_hotkey.trim()) {
                Ok(spec) => {
                    ui.weak(format!("Включение/выключение перехвата: {}", spec.label()));
                }
                Err(err) => {
                    ui.colored_label(ERROR_COLOR, format!("Неверная горячая клавиша: {err}"));
                }
            }
            ui.add_space(4.0);
            ui.checkbox(
                &mut self.state.config.settings.ignore_repeat,
                "Игнорировать автоповтор при удержании клавиши",
            );
            ui.checkbox(
                &mut self.state.config.settings.tray_notifications,
                "Уведомление при переключении перехвата",
            );
            ui.checkbox(
                &mut self.state.config.settings.reload_config_on_change,
                "Перечитывать конфиг при изменении файла",
            );
            ui.checkbox(&mut self.state.config.settings.exclude_own_process, "Игнорировать своё окно");
        });
        ui.add_space(12.0);

        card(ui, |ui| {
            section_header(ui, "Ввод и форматы", |_| {});
            ui.add_space(4.0);
            let mut delay = self.state.config.settings.typing_delay_ms as i64;
            if ui
                .add(egui::DragValue::new(&mut delay).speed(1).suffix(" мс"))
                .changed()
            {
                self.state.config.settings.typing_delay_ms = delay.clamp(0, 500) as u64;
            }
            ui.small("Задержка печати между клавишами (0 = без задержки)");
            ui.add_space(6.0);
            let mut pre_delay = self.state.config.settings.pre_insert_delay_ms as i64;
            if ui
                .add(
                    egui::DragValue::new(&mut pre_delay)
                        .speed(10)
                        .suffix(" мс"),
                )
                .changed()
            {
                self.state.config.settings.pre_insert_delay_ms =
                    pre_delay.clamp(0, MAX_PRE_INSERT_DELAY_MS as i64) as u64;
            }
            ui.small("Пауза после нажатия, чтобы окно успело получить фокус (0 = без паузы)");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Формат даты:");
                let mut date_format = self.state.config.settings.date_format.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut date_format)
                            .hint_text("%d.%m.%Y")
                            .desired_width(220.0),
                    )
                    .changed()
                {
                    self.state.config.settings.date_format = date_format;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Формат времени:");
                let mut time_format = self.state.config.settings.time_format.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut time_format)
                            .hint_text("%H:%M")
                            .desired_width(220.0),
                    )
                    .changed()
                {
                    self.state.config.settings.time_format = time_format;
                }
            });
            ui.add_space(4.0);
            ui.colored_label(
                egui::Color32::GRAY,
                "В текстах и автозамене: %DATE% — дата, %TIME% — время, %CLIPBOARD% — буфер обмена, %SELECTION% — выделенный текст, %% — знак %.\nФормат можно задать на месте: %DATE:%d.%m.%Y%, %TIME:%H:%M% (внутри формата % не экранируется).",
            );
        });
    }
}