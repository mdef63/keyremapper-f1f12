//! GUI-интерфейс для настройки клавиш, целевых процессов и параметров.
//!
//! Использует egui/eframe. Конфигурация держится в памяти до нажатия
//! «Сохранить и закрыть» или «Сохранить», затем пишется атомарно в файл.

use eframe::egui;

use crate::config::{Config, Hotstring, KeyId, MAX_DELAY_MS, Remapping, Settings, Step, StepKey, TargetProcess, Theme};
use crate::{datetime, special_chars};

/// Фирменный акцентный цвет — совпадает со значком трея (#3B82F6).
const ACCENT: egui::Color32 = egui::Color32::from_rgb(59, 130, 246);
/// Мягкий акцентный фон выделенной строки (светлая тема).
const ACCENT_SOFT: egui::Color32 = egui::Color32::from_rgb(219, 234, 254);

/// Тип действия, выбранное в редакторе. Отделяется от `Remapping`,
/// чтобы пользователь мог начать настройку до ввода значений.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionType {
    None,
    Text,
    SpecialChar,
    DateTime,
    Sequence,
}

impl ActionType {
    const ALL: [ActionType; 5] = [
        ActionType::None,
        ActionType::Text,
        ActionType::SpecialChar,
        ActionType::DateTime,
        ActionType::Sequence,
    ];

    fn title(self) -> &'static str {
        match self {
            ActionType::None => "Не назначено",
            ActionType::Text => "Текст",
            ActionType::SpecialChar => "Спецсимвол",
            ActionType::DateTime => "Дата/время",
            ActionType::Sequence => "Последовательность",
        }
    }

    fn from_remapping(remapping: Option<&Remapping>) -> Self {
        match remapping {
            Some(Remapping::Text { .. }) => ActionType::Text,
            Some(Remapping::SpecialChar { .. }) => ActionType::SpecialChar,
            Some(Remapping::DateTime { .. }) => ActionType::DateTime,
            Some(Remapping::Sequence { .. }) => ActionType::Sequence,
            None => ActionType::None,
        }
    }
}

/// Тип шага последовательности в редакторе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Text,
    SpecialChar,
    DateTime,
    Tab,
    Enter,
    Delay,
}

impl StepKind {
    const ALL: [StepKind; 6] = [
        StepKind::Text,
        StepKind::SpecialChar,
        StepKind::DateTime,
        StepKind::Tab,
        StepKind::Enter,
        StepKind::Delay,
    ];

    fn title(self) -> &'static str {
        match self {
            StepKind::Text => "Текст",
            StepKind::SpecialChar => "Спецсимвол",
            StepKind::DateTime => "Дата/время",
            StepKind::Tab => "Клавиша Tab",
            StepKind::Enter => "Клавиша Enter",
            StepKind::Delay => "Пауза",
        }
    }
}

/// Промежуточное состояние одного шага последовательности.
#[derive(Debug, Clone, PartialEq)]
struct StepDraft {
    kind: StepKind,
    text: String,
    special_value: String,
    datetime_format: String,
    delay_ms: u64,
}

impl StepDraft {
    fn new() -> Self {
        Self {
            kind: StepKind::Text,
            text: String::new(),
            special_value: String::new(),
            datetime_format: KeyDraft::default_datetime_format().to_string(),
            delay_ms: 50,
        }
    }

    fn from_step(step: &Step) -> Self {
        let mut draft = Self::new();
        match step {
            Step::Text { value } => {
                draft.kind = StepKind::Text;
                draft.text = value.clone();
            }
            Step::SpecialChar { value } => {
                draft.kind = StepKind::SpecialChar;
                draft.special_value = value.clone();
            }
            Step::DateTime { format } => {
                draft.kind = StepKind::DateTime;
                draft.datetime_format = format.clone();
            }
            Step::Key { key } => {
                draft.kind = match key {
                    StepKey::Tab => StepKind::Tab,
                    StepKey::Enter => StepKind::Enter,
                };
            }
            Step::Delay { ms } => {
                draft.kind = StepKind::Delay;
                draft.delay_ms = *ms;
            }
        }
        draft
    }

    /// Заполнен ли шаг так, что его можно сохранить.
    fn is_filled(&self) -> bool {
        match self.kind {
            StepKind::Text => !self.text.trim().is_empty(),
            StepKind::SpecialChar => !self.special_value.trim().is_empty(),
            StepKind::DateTime => !self.datetime_format.trim().is_empty(),
            StepKind::Tab | StepKind::Enter => true,
            StepKind::Delay => self.delay_ms > 0,
        }
    }

    fn to_step(&self) -> Option<Step> {
        match self.kind {
            StepKind::Text if self.is_filled() => Some(Step::Text { value: self.text.clone() }),
            StepKind::SpecialChar if self.is_filled() => {
                Some(Step::SpecialChar { value: self.special_value.clone() })
            }
            StepKind::DateTime if self.is_filled() => {
                Some(Step::DateTime { format: self.datetime_format.clone() })
            }
            StepKind::Tab => Some(Step::Key { key: StepKey::Tab }),
            StepKind::Enter => Some(Step::Key { key: StepKey::Enter }),
            StepKind::Delay if self.is_filled() => Some(Step::Delay { ms: self.delay_ms }),
            _ => None,
        }
    }

    /// Строка предпросмотра шага.
    fn preview(&self) -> Option<String> {
        match self.kind {
            StepKind::Text if self.is_filled() => Some(self.text.clone()),
            StepKind::SpecialChar if self.is_filled() => Some(self.special_value.clone()),
            StepKind::DateTime if self.is_filled() => {
                datetime::format_now(&self.datetime_format).ok()
            }
            StepKind::Tab => Some("[Tab]".to_string()),
            StepKind::Enter => Some("[Enter]".to_string()),
            StepKind::Delay if self.is_filled() => Some(format!("пауза {} мс", self.delay_ms)),
            _ => None,
        }
    }
}

/// Промежуточное состояние редактора выбранной клавиши.
///
/// Хранится отдельно от `Config`, чтобы незавершённые правки не ломали
/// валидацию при переключении между клавишами.
#[derive(Debug, Clone, PartialEq)]
struct KeyDraft {
    action_type: ActionType,
    text: String,
    special_value: String,
    special_index: usize,
    datetime_format: String,
    steps: Vec<StepDraft>,
}

impl KeyDraft {
    fn new() -> Self {
        Self {
            action_type: ActionType::None,
            text: String::new(),
            special_value: String::new(),
            special_index: 0,
            datetime_format: String::new(),
            steps: Vec::new(),
        }
    }

    /// Первый пресет формата подставляется при выборе типа «Дата/время»,
    /// а не заранее: иначе черновик всегда выглядел бы заполненным.
    fn default_datetime_format() -> &'static str {
        datetime::FORMATS
            .first()
            .map(|preset| preset.format)
            .unwrap_or("%Y-%m-%d")
    }

    fn from_remapping(remapping: Option<&Remapping>) -> Self {
        let mut draft = Self::new();
        draft.action_type = ActionType::from_remapping(remapping);

        match remapping {
            Some(Remapping::Text { value }) => draft.text = value.clone(),
            Some(Remapping::SpecialChar { value, .. }) => {
                draft.special_value = value.clone();
                draft.special_index = special_chars::CATALOG
                    .iter()
                    .position(|item| item.value == value)
                    .unwrap_or(0);
            }
            Some(Remapping::DateTime { format }) => draft.datetime_format = format.clone(),
            Some(Remapping::Sequence { steps }) => {
                draft.steps = steps.iter().map(StepDraft::from_step).collect();
            }
            None => {}
        }

        draft
    }

    /// Приводит черновик к согласованному виду: если тип не выбран, но одно
    /// из полей заполнено, тип определяется по этому полю.
    ///
    /// Без этого набранный текст молча терялся бы до явного выбора типа
    /// в выпадающем списке.
    fn normalize(&mut self) {
        if self.action_type != ActionType::None {
            return;
        }
        if !self.text.trim().is_empty() {
            self.action_type = ActionType::Text;
        } else if !self.special_value.trim().is_empty() {
            self.action_type = ActionType::SpecialChar;
        } else if !self.datetime_format.trim().is_empty() {
            self.action_type = ActionType::DateTime;
        } else if self.steps.iter().any(StepDraft::is_filled) {
            self.action_type = ActionType::Sequence;
        }
    }

    /// Собирает `Remapping` из черновика. Пустые значения означают «не назначено».
    fn to_remapping(&self) -> Option<Remapping> {
        match self.action_type {
            ActionType::None => None,
            ActionType::Text => {
                if self.text.trim().is_empty() {
                    None
                } else {
                    Some(Remapping::Text {
                        value: self.text.clone(),
                    })
                }
            }
            ActionType::SpecialChar => {
                if self.special_value.trim().is_empty() {
                    None
                } else {
                    Some(Remapping::SpecialChar {
                        value: self.special_value.clone(),
                        label: None,
                    })
                }
            }
            ActionType::DateTime => {
                if self.datetime_format.trim().is_empty() {
                    None
                } else {
                    Some(Remapping::DateTime {
                        format: self.datetime_format.clone(),
                    })
                }
            }
            ActionType::Sequence => {
                let steps: Vec<Step> = self.steps.iter().filter_map(StepDraft::to_step).collect();
                if steps.is_empty() {
                    None
                } else {
                    Some(Remapping::Sequence { steps })
                }
            }
        }
    }
}

/// Состояние GUI-приложения.
struct AppState {
    config: Config,
    selected_key: Option<KeyId>,
    drafts: Vec<Option<KeyDraft>>,
    status: Option<(bool, String)>,
    autostart: bool,
    confirm_close: bool,
    /// Сериализованная конфигурация в момент последнего сохранения/загрузки —
    /// для определения несохранённых изменений.
    saved_config: String,
}

impl AppState {
    fn new(config: Config) -> Self {
        let saved_config = serde_json::to_string(&config).unwrap_or_default();
        Self {
            config,
            selected_key: None,
            drafts: vec![None; KeyId::ALL.len()],
            status: None,
            autostart: crate::autostart::is_registered().unwrap_or(false),
            confirm_close: false,
            saved_config,
        }
    }

    /// Есть ли несохранённые изменения: конфигурация отличается от сохранённой
    /// или черновик клавиши расходится с тем, что следует из конфигурации.
    fn is_dirty(&self) -> bool {
        if serde_json::to_string(&self.config).ok().as_deref() != Some(self.saved_config.as_str()) {
            return true;
        }
        for (index, key) in KeyId::ALL.iter().enumerate() {
            if let Some(draft) = &self.drafts[index] {
                let derived = KeyDraft::from_remapping(self.config.remappings.get(key));
                if *draft != derived {
                    return true;
                }
            }
        }
        false
    }

    fn draft_slot(key: KeyId) -> usize {
        KeyId::ALL
            .iter()
            .position(|item| *item == key)
            .expect("клавиша вне списка KeyId::ALL")
    }

    fn draft_mut(&mut self, key: KeyId) -> &mut KeyDraft {
        let slot = Self::draft_slot(key);
        self.drafts[slot].get_or_insert_with(|| KeyDraft::from_remapping(self.config.remappings.get(&key)))
    }

    fn apply_draft(&mut self, key: KeyId) {
        let slot = Self::draft_slot(key);
        if let Some(draft) = self.drafts[slot].as_mut() {
            draft.normalize();
        }
        let remapping = self.drafts[slot].as_ref().and_then(KeyDraft::to_remapping);
        match remapping {
            Some(remapping) => {
                self.config.remappings.insert(key, remapping);
            }
            None => {
                self.config.remappings.remove(&key);
            }
        }
    }

    fn save(&mut self, path: &std::path::Path) {
        // Полностью пустые строки автозамены молча отбрасываем,
        // а недополненные (триггер без текста или наоборот) отдаём на валидацию.
        self.config.hotstrings.retain(|hotstring| {
            !hotstring.trigger.trim().is_empty() || !hotstring.value.trim().is_empty()
        });
        match self.config.validate().and_then(|()| Config::save_atomic(path, &self.config)) {
            Ok(()) => {
                self.saved_config = serde_json::to_string(&self.config).unwrap_or_default();
                self.status = Some((true, "Конфигурация сохранена".to_string()));
            }
            Err(err) => self.status = Some((false, format!("Не сохранено: {err:#}"))),
        }
    }
}

/// Запускает GUI-окно настройки.
pub fn run(config: Config, config_path: std::path::PathBuf) -> eframe::Result<()> {
    let theme = config.settings.theme;
    let dark = crate::theme::resolve(theme) == Some(true);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([960.0, 680.0])
        .with_min_inner_size([760.0, 520.0])
        .with_title("KeyRemapper — Настройка");
    #[cfg(windows)]
    {
        // Та же «F»-капсула, что и в трее.
        let (width, height, rgba) = crate::tray::icon_rgba();
        viewport = viewport.with_icon(egui::IconData {
            rgba,
            width,
            height,
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "KeyRemapper",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(styled_visuals(dark));
            cc.egui_ctx.style_mut(|style| {
                style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            });
            Box::new(GuiApp::new(config, config_path.clone()))
        }),
    )
}

/// Единый визуальный стиль окна: скругления, акцентный цвет, интервалы.
fn styled_visuals(dark: bool) -> egui::Visuals {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.window_rounding = egui::Rounding::same(10.0);
    visuals.menu_rounding = egui::Rounding::same(8.0);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);
    visuals.widgets.active.rounding = egui::Rounding::same(8.0);
    visuals.selection.stroke = egui::Stroke::NONE;
    if !dark {
        // Выделенные строки списков — мягкий акцент (тёмный текст читаем).
        visuals.selection.bg_fill = ACCENT_SOFT;
    }
    visuals.hyperlink_color = ACCENT;
    visuals
}

/// Кнопка главного действия: залитая акцентным цветом.
fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let button = egui::Button::new(egui::RichText::new(text)
        .color(egui::Color32::WHITE)
        .strong())
    .fill(ACCENT);
    ui.add(button)
}

/// Короткая подпись действия для списка клавиш.
fn remapping_badge(remapping: &Remapping) -> String {
    match remapping {
        Remapping::Text { value } => {
            let first_line = value
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("");
            let mut badge: String = first_line.chars().take(12).collect();
            if first_line.chars().count() > 12 {
                badge.push('…');
            }
            if badge.is_empty() {
                "текст".to_string()
            } else {
                badge
            }
        }
        Remapping::SpecialChar { value, .. } => value.clone(),
        Remapping::DateTime { .. } => "дата/время".to_string(),
        Remapping::Sequence { steps } => plural_steps(steps.len()),
    }
}

/// Русская форма множественного числа для шагов последовательности.
fn plural_steps(n: usize) -> String {
    let mod100 = n % 100;
    let mod10 = n % 10;
    let form = if (11..=14).contains(&mod100) {
        "шагов"
    } else if mod10 == 1 {
        "шаг"
    } else if (2..=4).contains(&mod10) {
        "шага"
    } else {
        "шагов"
    };
    format!("{n} {form}")
}

struct GuiApp {
    config_path: std::path::PathBuf,
    state: AppState,
}

impl GuiApp {
    fn new(config: Config, config_path: std::path::PathBuf) -> Self {
        Self {
            config_path,
            state: AppState::new(config),
        }
    }

    /// Выгружает текущую конфигурацию (без полностью пустых строк автозамены) в файл.
    fn export_current(&mut self) {
        self.state.config.hotstrings.retain(|hotstring| {
            !hotstring.trigger.trim().is_empty() || !hotstring.value.trim().is_empty()
        });
        if let Err(err) = self.state.config.validate() {
            self.state.status = Some((false, format!("Не выгружено: {err:#}")));
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("config.json")
            .add_filter("Конфигурация KeyRemapper", &["json"])
            .save_file()
        else {
            return;
        };
        match Config::save_atomic(&path, &self.state.config) {
            Ok(()) => {
                self.state
                    .status = Some((true, format!("Выгружено в: {}", path.display())));
            }
            Err(err) => {
                self.state
                    .status = Some((false, format!("Не выгружено: {err:#}")));
            }
        }
    }

    /// Импортирует конфигурацию из выбранного файла, заменяя текущую.
    fn import_from_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Конфигурация KeyRemapper", &["json"])
            .pick_file()
        else {
            return;
        };
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(err) => {
                self.state
                    .status = Some((false, format!("Не импортировано: {err}")));
                return;
            }
        };
        let raw = raw.trim_start_matches('\u{FEFF}');
        let parsed = match serde_json::from_str::<Config>(raw) {
            Ok(config) => config,
            Err(err) => {
                self.state
                    .status = Some((false, format!("Не импортировано: {err}")));
                return;
            }
        };
        if let Err(err) = parsed.validate() {
            self.state
                .status = Some((false, format!("Не импортировано: {err:#}")));
            return;
        }
        self.state.config = parsed;
        self.state.drafts = vec![None; KeyId::ALL.len()];
        self.state.selected_key = None;
        self.state
            .status = Some((true, format!("Импортировано: {}", path.display())));
    }
}

/// Запускает перехват отдельным процессом (`run --minimized`).
///
/// Вызывать `commands::run::execute` прямо из окна нельзя: он блокирует
/// цикл событий egui до остановки перехвата, и GUI «виснет».
fn spawn_interception(config_path: &std::path::Path) -> anyhow::Result<()> {
    use std::process::Command;

    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.args(["run", "--minimized", "--config"]).arg(config_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: не показывать консоль, если exe собран без GUI-фичи.
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn()?;
    Ok(())
}

impl eframe::App for GuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Ctrl+S — быстрое сохранение.
        if ctx.input(|i| i.key_pressed(egui::Key::S) && i.modifiers.command) {
            let path = self.config_path.clone();
            self.state.save(&path);
        }

        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            let dirty = self.state.is_dirty();
            ui.horizontal(|ui| {
                ui.heading("KeyRemapper");
                ui.separator();
                ui.weak(format!(
                    "{} клавиш настроено",
                    self.state.config.remappings.len()
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Закрыть").clicked() {
                        if dirty {
                            self.state.confirm_close = true;
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    if ui.button("Экспорт…").clicked() {
                        self.export_current();
                    }
                    if ui.button("Импорт…").clicked() {
                        self.import_from_dialog();
                    }
                    let save_label = if dirty { "Сохранить •" } else { "Сохранить" };
                    if ui.button(save_label).clicked() {
                        let path = self.config_path.clone();
                        self.state.save(&path);
                    }
                    if primary_button(ui, "Сохранить и запустить перехват").clicked() {
                        let path = self.config_path.clone();
                        self.state.save(&path);
                        if self.state.status.as_ref().is_some_and(|(ok, _)| *ok) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            if let Err(err) = spawn_interception(&path) {
                                self.state.status = Some((false, format!("Ошибка запуска: {err:#}")));
                            }
                        }
                    }
                });
            });
        });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some((ok, message)) = &self.state.status {
                    let (symbol, color) = if *ok {
                        ("✔", egui::Color32::GREEN)
                    } else {
                        ("✘", egui::Color32::LIGHT_RED)
                    };
                    ui.colored_label(color, symbol);
                    ui.label(message);
                } else if self.state.is_dirty() {
                    ui.colored_label(egui::Color32::from_rgb(245, 158, 11), "●");
                    ui.label("Есть несохранённые изменения");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!("Файл: {}", self.config_path.display()));
                });
            });
        });

        egui::SidePanel::left("keys_panel")
            .resizable(false)
            .default_width(230.0)
            .show(ctx, |ui| {
                ui.heading("Клавиши");
                ui.add_space(4.0);

                let previous = self.state.selected_key;
                let mut selection = previous;

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for key in KeyId::ALL {
                        let is_selected = selection == Some(key);
                        let text = match self.state.config.remappings.get(&key) {
                            Some(remapping) => {
                                egui::RichText::new(format!("{key} · {}", remapping_badge(remapping)))
                            }
                            None => egui::RichText::new(format!("{key}")).weak(),
                        };
                        if ui.selectable_label(is_selected, text).clicked() {
                            selection = Some(key);
                        }
                    }
                });

                // При смене клавиши черновик предыдущей применяется, иначе
                // введённый текст потерялся бы при переходе к другой клавише.
                if selection != previous {
                    if let Some(key) = previous {
                        self.state.apply_draft(key);
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.collapsing("Параметры", |ui| {
                    egui::ComboBox::from_id_source("log_level")
                        .width(170.0)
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
                    ui.small("Уровень журнала");

                    ui.add_space(4.0);
                    ui.checkbox(&mut self.state.config.settings.reload_config_on_change, "Перечитывать конфиг");
                    ui.checkbox(&mut self.state.config.settings.exclude_own_process, "Игнорировать своё окно");

                    ui.add_space(4.0);
                    let mut theme_changed = false;
                    egui::ComboBox::from_id_source("theme")
                        .width(170.0)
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
                        // применяем сразу и сохраняем, иначе при перезапуске
                        // редактор перечитает файл и изменение потеряется.
                        let theme = self.state.config.settings.theme;
                        let dark = crate::theme::resolve(theme) == Some(true);
                        ctx.set_visuals(if dark {
                            egui::Visuals::dark()
                        } else {
                            egui::Visuals::light()
                        });
                        let path = self.config_path.clone();
                        self.state.save(&path);
                        if self
                            .state
                            .status
                            .as_ref()
                            .is_some_and(|(ok, _)| *ok)
                        {
                            self.state.status = Some((
                                true,
                                format!("Тема «{}» применена и сохранена", theme.title()),
                            ));
                        }
                    }
                    ui.small("Тема применяется сразу и сохраняется в файл");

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
                                self.state.status = Some((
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
                                    .status = Some((false, format!("Не удалось изменить автозапуск: {err:#}")));
                            }
                        }
                    }
                    ui.small("Программа будет запускаться при входе в систему (тихо, в трей)");

                    ui.add_space(4.0);
                    let mut delay = self.state.config.settings.typing_delay_ms as i64;
                    if ui
                        .add(egui::DragValue::new(&mut delay).speed(1).suffix(" мс"))
                        .changed()
                    {
                        self.state.config.settings.typing_delay_ms = delay.clamp(0, 500) as u64;
                    }
                    ui.small("Задержка печати (0 = без задержки)");

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.label("Подстановки %DATE% и %TIME%:");
                    let mut date_format = self.state.config.settings.date_format.clone();
                    if ui
                        .add(egui::TextEdit::singleline(&mut date_format).hint_text("%d.%m.%Y"))
                        .changed()
                    {
                        self.state.config.settings.date_format = date_format;
                    }
                    let mut time_format = self.state.config.settings.time_format.clone();
                    if ui
                        .add(egui::TextEdit::singleline(&mut time_format).hint_text("%H:%M"))
                        .changed()
                    {
                        self.state.config.settings.time_format = time_format;
                    }
                    ui.colored_label(
                        egui::Color32::GRAY,
                        "В текстах и автозамене: %DATE% — дата, %TIME% — время, %CLIPBOARD% — буфер обмена, %% — знак %.",
                    );
                });

                self.state.selected_key = selection;
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let Some(key) = self.state.selected_key else {
                ui.heading("Выберите клавишу слева");
                ui.add_space(8.0);
                ui.label("Нажмите на F1–F12 в левом списке, чтобы настроить её.");
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.colored_label(
                    egui::Color32::GRAY,
                    "Ctrl+Shift+F12 — включить/выключить перехват во время работы программы.\nCtrl+S — сохранить конфигурацию.",
                );
                return;
            };

            egui::ScrollArea::vertical().show(ui, |ui| {
                let style = ui.style().clone();
                egui::Frame::group(&style)
                    .inner_margin(egui::Margin::same(14.0))
                    .rounding(egui::Rounding::same(10.0))
                    .show(ui, |ui| self.draw_key_editor(ui, key));
                ui.add_space(12.0);
                egui::Frame::group(&style)
                    .inner_margin(egui::Margin::same(14.0))
                    .rounding(egui::Rounding::same(10.0))
                    .show(ui, |ui| self.draw_target_processes(ui));
                ui.add_space(12.0);
                egui::Frame::group(&style)
                    .inner_margin(egui::Margin::same(14.0))
                    .rounding(egui::Rounding::same(10.0))
                    .show(ui, |ui| self.draw_hotstrings(ui));
            });
        });

        if self.state.confirm_close {
            self.draw_close_confirmation(ctx);
        }

        ctx.request_repaint();
    }
}

impl GuiApp {
    /// Диалог «Несохранённые изменения» перед закрытием окна.
    fn draw_close_confirmation(&mut self, ctx: &egui::Context) {
        let mut decision: Option<bool> = None;
        egui::Window::new("Несохранённые изменения")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Есть несохранённые изменения. Сохранить перед закрытием?");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, "Сохранить и закрыть").clicked() {
                        let path = self.config_path.clone();
                        self.state.save(&path);
                        // При ошибке окно остаётся открыто — причина видна
                        // в статус-баре.
                        if self.state.status.as_ref().is_some_and(|(ok, _)| *ok) {
                            decision = Some(true);
                        }
                    }
                    if ui.button("Закрыть без сохранения").clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Отмена").clicked() {
                        decision = Some(false);
                    }
                });
            });
        if let Some(close) = decision {
            self.state.confirm_close = false;
            if close {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
    fn draw_key_editor(&mut self, ui: &mut egui::Ui, key: KeyId) {
        ui.horizontal(|ui| {
            ui.heading(format!("Клавиша {key}"));
            if self.state.config.remappings.contains_key(&key) {
                ui.colored_label(egui::Color32::GREEN, "настроена");
            }
        });
        ui.add_space(4.0);

        let mut changed = false;
        let mut remove_after = false;
        let mut preview: Option<String> = None;

        {
            let draft = self.state.draft_mut(key);

            ui.horizontal(|ui| {
                ui.label("Действие:");
                egui::ComboBox::from_id_source("action_type")
                    .selected_text(draft.action_type.title())
                    .show_ui(ui, |ui| {
                        for action_type in ActionType::ALL {
                            if ui
                                .selectable_value(&mut draft.action_type, action_type, action_type.title())
                                .changed()
                            {
                                changed = true;
                                if action_type == ActionType::DateTime && draft.datetime_format.trim().is_empty() {
                                    draft.datetime_format = KeyDraft::default_datetime_format().to_string();
                                }
                            }
                        }
                    });

                if ui.button("Очистить").clicked() {
                    draft.action_type = ActionType::None;
                    draft.text.clear();
                    draft.special_value.clear();
                    draft.steps.clear();
                    remove_after = true;
                }
            });

            match draft.action_type {
                ActionType::None => {
                    ui.colored_label(egui::Color32::GRAY, "Клавиша будет работать как обычно.");
                }
                ActionType::Text => {
                    ui.label("Текст, который вставляется при нажатии:");
                    if ui.text_edit_multiline(&mut draft.text).changed() {
                        changed = true;
                    }
                    let lines = draft.text.lines().count();
                    let chars = draft.text.chars().count();
                    ui.small(if lines <= 1 {
                        format!("Символов: {chars}")
                    } else {
                        format!("Строк: {lines}, символов: {chars}")
                    });
                    ui.colored_label(
                        egui::Color32::GRAY,
                        "Можно использовать подстановки: %DATE%, %TIME%, %CLIPBOARD%.",
                    );
                    if !draft.text.trim().is_empty() {
                        preview = Some(draft.text.clone());
                    }
                }
                ActionType::SpecialChar => {
                    ui.label("Символ из каталога или свой:");
                    let catalog_len = special_chars::CATALOG.len();
                    egui::ComboBox::from_id_source("special_char")
                        .width(340.0)
                        .selected_text(
                            special_chars::CATALOG
                                .get(draft.special_index)
                                .map(|item| format!("{} — {}", item.value, item.name))
                                .unwrap_or_else(|| "Свой символ".to_string()),
                        )
                        .show_ui(ui, |ui| {
                            for (index, item) in special_chars::CATALOG.iter().enumerate() {
                                if ui
                                    .selectable_value(
                                        &mut draft.special_index,
                                        index,
                                        format!("{}  {}", item.value, item.name),
                                    )
                                    .changed()
                                {
                                    draft.special_value = item.value.to_string();
                                    changed = true;
                                }
                            }
                        });

                    let mut custom = draft.special_value.clone();
                    if ui.text_edit_singleline(&mut custom).changed() {
                        draft.special_value = custom;
                        changed = true;
                    }
                    ui.small(format!("Каталог: {catalog_len} символов. Можно ввести свой."));
                    if !draft.special_value.trim().is_empty() {
                        preview = Some(draft.special_value.clone());
                    }
                }
                ActionType::DateTime => {
                    ui.label("Формат даты и времени:");
                    let formats = datetime::FORMATS;
                    egui::ComboBox::from_id_source("datetime_format")
                        .width(340.0)
                        .selected_text(&draft.datetime_format)
                        .show_ui(ui, |ui| {
                            for preset in formats {
                                if ui
                                    .selectable_value(&mut draft.datetime_format, preset.format.to_string(), preset.description)
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });

                    let mut format = draft.datetime_format.clone();
                    if ui.text_edit_singleline(&mut format).changed() {
                        draft.datetime_format = format;
                        changed = true;
                    }

                    match datetime::format_now(&draft.datetime_format) {
                        Ok(value) => {
                            ui.colored_label(egui::Color32::LIGHT_BLUE, format!("Пример: {value}"));
                            preview = Some(value);
                        }
                        Err(err) => {
                            ui.colored_label(egui::Color32::LIGHT_RED, format!("Неверный формат: {err}"));
                        }
                    }
                }
                ActionType::Sequence => {
                    ui.label("Действия выполняются по порядку при нажатии клавиши:");
                    let mut remove_index: Option<usize> = None;
                    let mut add_step = false;

                    for (index, step) in draft.steps.iter_mut().enumerate() {
                        ui.push_id(index, |ui| {
                            ui.group(|ui| {
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_source(format!("step_kind_{index}"))
                                        .selected_text(step.kind.title())
                                        .show_ui(ui, |ui| {
                                            for kind in StepKind::ALL {
                                                if ui
                                                    .selectable_value(&mut step.kind, kind, kind.title())
                                                    .changed()
                                                {
                                                    changed = true;
                                                }
                                            }
                                        });

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.button("Удалить").clicked() {
                                                remove_index = Some(index);
                                            }
                                        },
                                    );
                                });

                                match step.kind {
                                    StepKind::Text => {
                                        if ui.text_edit_multiline(&mut step.text).changed() {
                                            changed = true;
                                        }
                                    }
                                    StepKind::SpecialChar => {
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut step.special_value)
                                                    .hint_text("символ, например —"),
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                    StepKind::DateTime => {
                                        let mut format = step.datetime_format.clone();
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut format)
                                                    .hint_text("%d.%m.%Y %H:%M"),
                                            )
                                            .changed()
                                        {
                                            step.datetime_format = format;
                                            changed = true;
                                        }
                                        if !step.datetime_format.trim().is_empty() {
                                            match datetime::format_now(&step.datetime_format) {
                                                Ok(value) => {
                                                    ui.colored_label(
                                                        egui::Color32::LIGHT_BLUE,
                                                        format!("Пример: {value}"),
                                                    );
                                                }
                                                Err(err) => {
                                                    ui.colored_label(
                                                        egui::Color32::LIGHT_RED,
                                                        format!("Неверный формат: {err}"),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    StepKind::Tab | StepKind::Enter => {
                                        ui.colored_label(
                                            egui::Color32::GRAY,
                                            "Клавиша нажимается без ввода текста.",
                                        );
                                    }
                                    StepKind::Delay => {
                                        let mut ms = step.delay_ms as i64;
                                        if ui
                                            .add(egui::DragValue::new(&mut ms).speed(10).suffix(" мс"))
                                            .changed()
                                        {
                                            step.delay_ms = ms.clamp(0, MAX_DELAY_MS as i64) as u64;
                                            changed = true;
                                        }
                                    }
                                }
                            });
                        });
                    }

                    if ui.button("Добавить шаг").clicked() {
                        add_step = true;
                    }
                    if let Some(index) = remove_index {
                        draft.steps.remove(index);
                        changed = true;
                    }
                    if add_step {
                        draft.steps.push(StepDraft::new());
                        changed = true;
                    }

                    let parts: Vec<String> = draft.steps.iter().filter_map(StepDraft::preview).collect();
                    if !parts.is_empty() {
                        preview = Some(parts.join("  →  "));
                    }
                }
            }
        }

        if let Some(text) = preview {
            ui.add_space(8.0);
            ui.group(|ui| {
                ui.colored_label(egui::Color32::GRAY, "Предпросмотр вставки:");
                let truncated: String = text.chars().take(200).collect();
                ui.label(&truncated);
                if text.chars().count() > 200 {
                    ui.small("…");
                }
            });
        }

        if remove_after {
            self.state.config.remappings.remove(&key);
        } else if changed {
            self.state.apply_draft(key);
        }
    }

    fn draw_target_processes(&mut self, ui: &mut egui::Ui) {
        ui.heading("Целевые процессы");

        if self.state.config.target_processes.is_empty() {
            ui.label("Список пуст — перехват работает глобально, в любом окне.");
        }

        let mut remove_index: Option<usize> = None;
        let mut edits: Vec<(usize, String, String)> = Vec::new();

        for (index, filter) in self.state.config.target_processes.iter().enumerate() {
            let mut name = filter.name.clone().unwrap_or_default();
            let mut title_regex = filter.title_regex.clone().unwrap_or_default();
            let description = filter.describe();

            ui.push_id(index, |ui| {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}. {description}", index + 1));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Удалить").clicked() {
                                remove_index = Some(index);
                            }
                        });
                    });

                    if ui
                        .add(egui::TextEdit::singleline(&mut name).hint_text("notepad.exe"))
                        .changed()
                    {
                        edits.push((index, name.clone(), title_regex.clone()));
                    }

                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut title_regex)
                                .hint_text("заголовок окна (Regex, необязательно)"),
                        )
                        .changed()
                    {
                        edits.push((index, name.clone(), title_regex.clone()));
                    }
                });
            });
        }

        for (index, name, title_regex) in edits {
            let Some(filter) = self.state.config.target_processes.get_mut(index) else {
                continue;
            };
            let name = name.trim().to_string();
            let title_regex = title_regex.trim().to_string();
            filter.name = if name.is_empty() { None } else { Some(name) };
            filter.title_regex = if title_regex.is_empty() {
                None
            } else {
                Some(title_regex)
            };
        }

        if let Some(index) = remove_index {
            self.state.config.target_processes.remove(index);
        }

        ui.add_space(6.0);
        if ui.button("Добавить процесс").clicked() {
            self.state.config.target_processes.push(TargetProcess::new(""));
        }

        ui.add_space(4.0);
        ui.colored_label(
            egui::Color32::GRAY,
            "Имя процесса ищется без учёта регистра. Заголовок — регулярное выражение. Оба поля можно не заполнять.",
        );
    }

    fn draw_hotstrings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Автозамена при наборе");
        ui.colored_label(
            egui::Color32::GRAY,
            "Напечатали триггер и разделитель (пробел, знак препинания, Enter) — триггер заменяется текстом.",
        );
        ui.add_space(6.0);

        let mut remove_index: Option<usize> = None;
        let mut edits: Vec<(usize, String, String)> = Vec::new();

        for (index, hotstring) in self.state.config.hotstrings.iter().enumerate() {
            let mut trigger = hotstring.trigger.clone();
            let mut value = hotstring.value.clone();

            ui.push_id(index, |ui| {
                ui.group(|ui| {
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
                });
            });
        }

        for (index, trigger, value) in edits {
            let Some(hotstring) = self.state.config.hotstrings.get_mut(index) else {
                continue;
            };
            hotstring.trigger = trigger;
            hotstring.value = value;
        }

        if let Some(index) = remove_index {
            self.state.config.hotstrings.remove(index);
        }

        ui.add_space(6.0);
        if ui.button("Добавить строку автозамены").clicked() {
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
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn text_draft(value: &str) -> KeyDraft {
        KeyDraft {
            action_type: ActionType::Text,
            text: value.to_string(),
            special_value: String::new(),
            special_index: 0,
            datetime_format: "%Y".to_string(),
            steps: Vec::new(),
        }
    }

    #[test]
    fn draft_without_content_stays_unassigned() {
        let draft = KeyDraft::from_remapping(None);
        assert_eq!(draft.action_type, ActionType::None);
        assert_eq!(draft.to_remapping(), None);
    }

    #[test]
    fn draft_reads_existing_remapping() {
        let remapping = Remapping::SpecialChar {
            value: "₽".to_string(),
            label: None,
        };
        let draft = KeyDraft::from_remapping(Some(&remapping));
        assert_eq!(draft.action_type, ActionType::SpecialChar);
        assert_eq!(draft.special_value, "₽");
        assert!(special_chars::CATALOG
            .iter()
            .any(|item| item.value == "₽"));
    }

    #[test]
    fn datetime_draft_starts_empty_until_type_is_chosen() {
        let draft = KeyDraft::new();
        assert_eq!(draft.action_type, ActionType::None);
        assert!(draft.datetime_format.is_empty());
        assert!(datetime::format_now(KeyDraft::default_datetime_format()).is_ok());
    }

    #[test]
    fn normalize_infers_type_from_filled_field() {
        let mut draft = KeyDraft::new();
        draft.text = "набор".to_string();
        draft.normalize();
        assert_eq!(draft.action_type, ActionType::Text);

        let mut draft = KeyDraft::new();
        draft.normalize();
        assert_eq!(draft.action_type, ActionType::None);
        assert_eq!(draft.to_remapping(), None);

        let mut draft = KeyDraft::new();
        draft.action_type = ActionType::Text;
        draft.special_value = "₽".to_string();
        draft.normalize();
        assert_eq!(draft.action_type, ActionType::Text);
    }

    #[test]
    fn empty_text_is_not_saved_as_remapping() {
        let mut draft = text_draft("   ");
        assert_eq!(draft.to_remapping(), None);
        draft.text = "Здравствуйте!".to_string();
        assert_eq!(
            draft.to_remapping(),
            Some(Remapping::Text {
                value: "Здравствуйте!".to_string()
            })
        );
    }

    #[test]
    fn special_char_and_datetime_drafts_produce_remappings() {
        let mut draft = KeyDraft::new();

        draft.action_type = ActionType::SpecialChar;
        assert_eq!(draft.to_remapping(), None);
        draft.special_value = "₽".to_string();
        assert_eq!(
            draft.to_remapping(),
            Some(Remapping::SpecialChar {
                value: "₽".to_string(),
                label: None,
            })
        );

        draft.action_type = ActionType::DateTime;
        draft.datetime_format = "  ".to_string();
        assert_eq!(draft.to_remapping(), None);
        draft.datetime_format = "%d.%m.%Y".to_string();
        assert_eq!(
            draft.to_remapping(),
            Some(Remapping::DateTime {
                format: "%d.%m.%Y".to_string()
            })
        );
    }

    #[test]
    fn apply_draft_writes_and_clears_remapping() {
        let mut state = AppState::new(Config::default());
        let key = KeyId::F1;

        state.drafts[AppState::draft_slot(key)] = Some(text_draft("первый"));
        state.apply_draft(key);
        assert_eq!(
            state.config.remappings.get(&key),
            Some(&Remapping::Text {
                value: "первый".to_string()
            })
        );

        state.drafts[AppState::draft_slot(key)] = Some(text_draft("   "));
        state.apply_draft(key);
        assert!(!state.config.remappings.contains_key(&key));
    }

    #[test]
    fn switch_between_keys_keeps_typed_text() {
        let mut state = AppState::new(Config::default());
        state.selected_key = Some(KeyId::F1);

        // Пользователь печатает в отредактированной клавише: черновик живёт
        // в AppState между кадрами, а не создаётся заново на каждое нажатие.
        state.draft_mut(KeyId::F1).text = "набор".to_string();

        // Имитация переключения: черновик F1 применяется до ухода с клавиши.
        state.apply_draft(KeyId::F1);
        state.selected_key = Some(KeyId::F2);

        assert_eq!(
            state.config.remappings.get(&KeyId::F1),
            Some(&Remapping::Text {
                value: "набор".to_string()
            })
        );
        assert!(!state.config.remappings.contains_key(&KeyId::F2));
    }

    #[test]
    fn sequence_draft_builds_remapping() {
        let mut draft = KeyDraft::new();
        draft.action_type = ActionType::Sequence;

        // Пустая последовательность не сохраняется.
        assert_eq!(draft.to_remapping(), None);

        draft.steps.push(StepDraft {
            kind: StepKind::Text,
            text: "Иван".to_string(),
            special_value: String::new(),
            datetime_format: String::new(),
            delay_ms: 0,
        });
        draft.steps.push(StepDraft {
            kind: StepKind::Tab,
            text: String::new(),
            special_value: String::new(),
            datetime_format: String::new(),
            delay_ms: 0,
        });

        match draft.to_remapping() {
            Some(Remapping::Sequence { steps }) => {
                assert_eq!(steps.len(), 2);
                assert_eq!(steps[0], Step::Text { value: "Иван".to_string() });
                assert_eq!(steps[1], Step::Key { key: StepKey::Tab });
            }
            other => panic!("ожидалась последовательность: {other:?}"),
        }
    }

    #[test]
    fn sequence_roundtrip_from_remapping() {
        let remapping = Remapping::Sequence {
            steps: vec![
                Step::Text { value: "Отчёт".to_string() },
                Step::Key { key: StepKey::Enter },
                Step::Delay { ms: 100 },
            ],
        };
        let draft = KeyDraft::from_remapping(Some(&remapping));
        assert_eq!(draft.action_type, ActionType::Sequence);
        assert_eq!(draft.steps.len(), 3);
        assert_eq!(draft.to_remapping(), Some(remapping));
    }

    #[test]
    fn normalize_infers_sequence_from_filled_steps() {
        let mut draft = KeyDraft::new();
        draft.steps.push(StepDraft {
            kind: StepKind::Enter,
            text: String::new(),
            special_value: String::new(),
            datetime_format: String::new(),
            delay_ms: 0,
        });
        draft.normalize();
        assert_eq!(draft.action_type, ActionType::Sequence);
        assert!(draft.to_remapping().is_some());
    }

    #[test]
    fn empty_hotstring_rows_are_dropped_on_save() {
        let dir = std::env::temp_dir().join("keyremapper-gui-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("hotstrings.json");

        let mut state = AppState::new(Config::default());
        state.config.hotstrings.push(Hotstring { trigger: String::new(), value: String::new() });
        state.config.hotstrings.push(Hotstring { trigger: ";д".to_string(), value: "договор".to_string() });
        state.save(&path);

        assert!(state.status.as_ref().is_some_and(|(ok, _)| *ok));
        let saved = Config::load(&path).expect("конфиг должен загружаться");
        assert_eq!(saved.hotstrings.len(), 1);
        assert_eq!(saved.hotstrings[0].trigger, ";д");
    }

    #[test]
    fn badges_describe_remappings() {
        let special = Remapping::SpecialChar {
            value: "₽".to_string(),
            label: None,
        };
        assert_eq!(remapping_badge(&special), "₽");
        let datetime = Remapping::DateTime {
            format: "%d.%m.%Y".to_string(),
        };
        assert_eq!(remapping_badge(&datetime), "дата/время");

        let long_text = Remapping::Text {
            value: "  \nочень длинная первая строка\nвторая".to_string(),
        };
        assert_eq!(remapping_badge(&long_text), "очень длинна…");

        let sequence = Remapping::Sequence {
            steps: vec![Step::Key { key: StepKey::Tab }, Step::Key { key: StepKey::Enter }],
        };
        assert_eq!(remapping_badge(&sequence), "2 шага");
    }

    #[test]
    fn plural_steps_uses_russian_forms() {
        assert_eq!(plural_steps(1), "1 шаг");
        assert_eq!(plural_steps(2), "2 шага");
        assert_eq!(plural_steps(5), "5 шагов");
        assert_eq!(plural_steps(11), "11 шагов");
        assert_eq!(plural_steps(21), "21 шаг");
        assert_eq!(plural_steps(111), "111 шагов");
    }

    #[test]
    fn styled_visuals_apply_accent_and_rounding() {
        let light = styled_visuals(false);
        assert_eq!(light.selection.bg_fill, ACCENT_SOFT);
        assert_eq!(light.hyperlink_color, ACCENT);
        assert_eq!(light.window_rounding, egui::Rounding::same(10.0));

        let dark = styled_visuals(true);
        assert_ne!(dark.selection.bg_fill, ACCENT_SOFT);
        assert_eq!(dark.hyperlink_color, ACCENT);
    }

    #[test]
    fn dirty_tracking_detects_config_and_draft_changes() {
        let dir = std::env::temp_dir().join(format!("keyremapper-gui-dirty-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.json");

        let mut state = AppState::new(Config::default());
        assert!(!state.is_dirty());

        // Выбор клавиши без правок — не «грязно».
        state.selected_key = Some(KeyId::F1);
        state.draft_mut(KeyId::F1);
        assert!(!state.is_dirty());

        // Правка черновика — грязно.
        let draft = state.draft_mut(KeyId::F1);
        draft.action_type = ActionType::Text;
        draft.text = "привет".to_string();
        assert!(state.is_dirty());

        // Применение черновика меняет конфигурацию — всё ещё грязно (не сохранено).
        state.apply_draft(KeyId::F1);
        assert!(state.is_dirty());

        // После сохранения — чисто.
        state.save(&path);
        assert!(!state.is_dirty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_writes_valid_config_to_disk() {
        let dir = std::env::temp_dir().join("keyremapper-gui-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.json");

        let mut state = AppState::new(Config::default());
        state.drafts[AppState::draft_slot(KeyId::F1)] = Some(text_draft("текст"));
        state.apply_draft(KeyId::F1);
        state.config.target_processes.push(TargetProcess::new("notepad.exe"));
        state.save(&path);

        assert!(state.status.as_ref().is_some_and(|(ok, _)| *ok));
        let saved = Config::load(&path).expect("конфиг должен загружаться");
        assert_eq!(saved.remappings.len(), 1);
        assert_eq!(saved.target_processes.len(), 1);
    }

    #[test]
    fn save_reports_invalid_config() {
        let dir = std::env::temp_dir().join("keyremapper-gui-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("invalid.json");

        let mut state = AppState::new(Config::default());
        state.config.target_processes.push(TargetProcess::new("   "));
        state.save(&path);

        assert!(state.status.as_ref().is_some_and(|(ok, _)| !*ok));
    }
}
