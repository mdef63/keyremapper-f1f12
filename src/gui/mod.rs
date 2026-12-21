//! GUI-интерфейс для настройки клавиш, целевых процессов и параметров.
//!
//! Использует egui/eframe. Конфигурация держится в памяти до нажатия
//! «Сохранить и закрыть» или «Сохранить», затем пишется атомарно в файл.

mod hotstrings;
mod keys;
mod log;
mod processes;
mod settings;

use eframe::egui;

use crate::config::{Config, KeyId, LoadOutcome};
use crate::ui_style::{
    apply_theme, card, keycap, muted, primary_button, semibold, success_label, tokens,
    warning_label,
};

/// Активная вкладка центральной панели.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Key,
    Hotstrings,
    Processes,
    Settings,
    Check,
    Log,
}

impl Tab {
    const ALL: [Tab; 6] = [
        Tab::Key,
        Tab::Hotstrings,
        Tab::Processes,
        Tab::Settings,
        Tab::Check,
        Tab::Log,
    ];

    fn title(&self) -> &'static str {
        match self {
            Tab::Key => "Клавиша",
            Tab::Hotstrings => "Автозамена",
            Tab::Processes => "Приложения",
            Tab::Settings => "Параметры",
            Tab::Check => "Проверка",
            Tab::Log => "Журнал",
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Tab::Key => "⌨",
            Tab::Hotstrings => "⇄",
            Tab::Processes => "▦",
            Tab::Settings => "⚙",
            Tab::Check => "▶",
            Tab::Log => "≡",
        }
    }
}

/// Удаление, ожидающее подтверждения пользователя.
#[allow(dead_code)] // Key: «Очистить» в редакторе не подтверждаем — отменяется Ctrl+Z
#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingDelete {
    Key(KeyId),
    Hotstring(usize),
    Target(usize),
    Excluded(usize),
}

/// Состояние GUI-приложения.
struct AppState {
    config: Config,
    selected_key: Option<KeyId>,
    drafts: Vec<Option<keys::KeyDraft>>,
    status: Option<(bool, String)>,
    autostart: bool,
    confirm_close: bool,
    /// Сериализованная конфигурация в момент последнего сохранения/загрузки —
    /// для определения несохранённых изменений.
    saved_config: String,
    /// Когда показано текущее сообщение статуса (для автоскрытия).
    status_shown_at: Option<std::time::Instant>,
    /// Поиск в палитре спецсимволов.
    special_search: String,
    /// Буфер ввода символа по коду (сохраняется при ошибке разбора).
    special_code_input: String,
    /// Поиск в списке автозамены.
    hotstring_search: String,
    /// Кэш списка процессов для окна «Выбрать из запущенных…».
    processes_cache: Option<Result<Vec<crate::process_info::ProcessEntry>, String>>,
    /// Удаление, ожидающее подтверждения.
    pending_delete: Option<PendingDelete>,
    /// История изменений конфигурации для Ctrl+Z (не более 50 записей).
    history: Vec<Config>,
    /// Отменённые изменения для Ctrl+Shift+Z.
    redo: Vec<Config>,
    /// Ключ последней серии правок (склейка в одну запись истории).
    history_coalesce: Option<String>,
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
            status_shown_at: None,
            special_search: String::new(),
            special_code_input: String::new(),
            hotstring_search: String::new(),
            processes_cache: None,
            pending_delete: None,
            history: Vec::new(),
            redo: Vec::new(),
            history_coalesce: None,
        }
    }

    /// Устанавливает сообщение статуса и запоминает время показа
    /// (через 5 секунд статус автоскрывается).
    fn set_status(&mut self, status: (bool, String)) {
        self.status = Some(status);
        self.status_shown_at = Some(std::time::Instant::now());
    }

    /// Есть ли несохранённые изменения: конфигурация отличается от сохранённой
    /// или черновик клавиши расходится с тем, что следует из конфигурации.
    fn is_dirty(&self) -> bool {
        if serde_json::to_string(&self.config).ok().as_deref() != Some(self.saved_config.as_str()) {
            return true;
        }
        for (index, key) in KeyId::ALL.iter().enumerate() {
            if let Some(draft) = &self.drafts[index] {
                let derived = keys::KeyDraft::from_remapping(self.config.remappings.get(key));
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

    fn draft_mut(&mut self, key: KeyId) -> &mut keys::KeyDraft {
        let slot = Self::draft_slot(key);
        self.drafts[slot].get_or_insert_with(|| keys::KeyDraft::from_remapping(self.config.remappings.get(&key)))
    }

    fn apply_draft(&mut self, key: KeyId) {
        let slot = Self::draft_slot(key);
        if let Some(draft) = self.drafts[slot].as_mut() {
            draft.normalize();
        }
        let remapping = self.drafts[slot].as_ref().and_then(keys::KeyDraft::to_remapping);
        // В историю кладём конфиг только если назначение действительно меняется.
        let differs = match (&remapping, self.config.remappings.get(&key)) {
            (Some(new), Some(old)) => new != old,
            (new, old) => new.is_some() != old.is_some(),
        };
        if differs {
            self.push_history();
        }
        match remapping {
            Some(remapping) => {
                self.config.remappings.insert(key, remapping);
            }
            None => {
                self.config.remappings.remove(&key);
            }
        }
    }

    /// Кладёт текущую конфигурацию в историю (не более 50 записей).
    fn push_history(&mut self) {
        // Обычная запись истории разрывает серию склейки.
        self.history_coalesce = None;
        if self.history.last() == Some(&self.config) {
            return;
        }
        self.history.push(self.config.clone());
        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.redo.clear();
    }

    /// Кладёт снимок конфига в историю, если это первая правка серии `key`.
    /// Серия — последовательные правки одного и того же поля в разные кадры;
    /// склейка не даёт каждой букве съедать лимит истории.
    fn push_history_coalesced(&mut self, key: &str) {
        if self.history_coalesce.as_deref() == Some(key) {
            return;
        }
        self.history.push(self.config.clone());
        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.redo.clear();
        self.history_coalesce = Some(key.to_string());
    }

    /// Ctrl+Z: отменить последнее изменение конфигурации.
    fn undo(&mut self) {
        let Some(config) = self.history.pop() else {
            self.set_status((false, "Нечего отменять".to_string()));
            return;
        };
        self.push_redo();
        self.history_coalesce = None;
        self.config = config;
        self.drafts = vec![None; KeyId::ALL.len()];
        self.set_status((true, "Отменено последнее изменение".to_string()));
    }

    /// Ctrl+Shift+Z: повторить отменённое изменение.
    fn redo(&mut self) {
        let Some(config) = self.redo.pop() else {
            self.set_status((false, "Нечего повторять".to_string()));
            return;
        };
        self.history.push(self.config.clone());
        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.history_coalesce = None;
        self.config = config;
        self.drafts = vec![None; KeyId::ALL.len()];
        self.set_status((true, "Изменение повторено".to_string()));
    }

    fn push_redo(&mut self) {
        self.redo.push(self.config.clone());
        if self.redo.len() > HISTORY_LIMIT {
            self.redo.remove(0);
        }
    }

    fn save(&mut self, path: &std::path::Path) {
        // Полностью пустые строки автозамены молча отбрасываем,
        // а недополненные (триггер без текста или наоборот) отдаём на валидацию.
        self.config.hotstrings.retain(|hotstring| {
            !hotstring.trigger.trim().is_empty() || !hotstring.value.trim().is_empty()
        });
        // Фильтры процессов нормализуются при сохранении: в полях при вводе
        // пробелы важны, а на диск идут обрезанные по краям значения.
        for filter in self
            .config
            .target_processes
            .iter_mut()
            .chain(self.config.excluded_processes.iter_mut())
        {
            filter.normalize();
        }
        // Показываем все проблемы сразу (до 10 строк), а не одну первую.
        let issues = self.config.validate_all();
        if !issues.is_empty() {
            let mut message = if issues.len() == 1 {
                "Не сохранено".to_string()
            } else {
                format!("Не сохранено. Найдено ошибок: {}", issues.len())
            };
            for issue in issues.iter().take(10) {
                message.push_str(&format!("\n• {}", issue.full_text()));
            }
            if issues.len() > 10 {
                message.push_str(&format!("\n… и ещё {}", issues.len() - 10));
            }
            self.set_status((false, message));
            return;
        }
        match Config::save_atomic(path, &self.config) {
            Ok(()) => {
                self.saved_config = serde_json::to_string(&self.config).unwrap_or_default();
                self.set_status((true, "Конфигурация сохранена".to_string()));
                // Работающий перехват перечитает конфиг без перезапуска;
                // если его нет — сигнал тихо игнорируется.
                crate::single_instance::signal_reload();
            }
            Err(err) => self.set_status((false, format!("Не сохранено: {err:#}"))),
        }
    }
}

/// Максимальный размер истории отмены (Ctrl+Z).
const HISTORY_LIMIT: usize = 50;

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
        // Та же «F»-капсула, что и в трее, но 32×32 для окна.
        let (width, height, rgba) = crate::tray::icon_rgba(crate::tray::ICON_SIZE as u32);
        viewport = viewport.with_icon(egui::IconData {
            rgba,
            width,
            height,
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        // Размер и позиция окна запоминаются между запусками;
        // `viewport` задаёт значения по умолчанию при первом запуске.
        persist_window: true,
        ..Default::default()
    };

    eframe::run_native(
        "KeyRemapper",
        options,
        Box::new(move |cc| {
            apply_theme(&cc.egui_ctx, dark);
            Box::new(GuiApp::new(config, config_path.clone()))
        }),
    )
}

struct GuiApp {
    config_path: std::path::PathBuf,
    state: AppState,
    /// Выбранный профиль; `None` — основной файл конфигурации.
    current_profile: Option<String>,
    /// Буфер имени профиля в окне создания/сохранения; `None` — окно закрыто.
    profile_dialog: Option<String>,
    /// Окно открыто в режиме «Сохранить как профиль…» (а не «Новый профиль»).
    profile_dialog_save_as: bool,
    /// Текст журнала (последние 200 строк), читается по кнопке, а не каждый кадр.
    log_text: String,
    /// Журнал уже читался хотя бы раз.
    log_loaded: bool,
    /// Окно «Выбрать из запущенных…» открыто.
    processes_picker_open: bool,
    /// Куда добавляется выбранный процесс (целевой или исключение).
    process_picker_kind: processes::ProcessListKind,
    /// Поиск в окне выбора процессов.
    processes_search: String,
    /// Активная вкладка.
    active_tab: Tab,
    /// Тёмная тема сейчас — для тостов и кейкапов.
    dark: bool,
    /// Последний показанный заголовок окна (чтобы не отправлять команду каждый кадр).
    last_title: String,
    /// Поле-приёмник на вкладке «Проверка»: результаты прогонов назначений.
    check_receiver: String,
    /// Текст для проверки автозамены на вкладке «Проверка».
    check_hotstring_input: String,
}

impl GuiApp {
    fn new(config: Config, config_path: std::path::PathBuf) -> Self {
        let dark = crate::theme::resolve(config.settings.theme) == Some(true);
        Self {
            config_path,
            state: AppState::new(config),
            current_profile: None,
            profile_dialog: None,
            profile_dialog_save_as: false,
            log_text: String::new(),
            log_loaded: false,
            processes_picker_open: false,
            process_picker_kind: processes::ProcessListKind::Target,
            processes_search: String::new(),
            active_tab: Tab::Key,
            dark,
            last_title: String::new(),
            check_receiver: String::new(),
            check_hotstring_input: String::new(),
        }
    }

    /// Путь файла, с которым работает GUI: основной конфиг или выбранный профиль.
    fn active_path(&self) -> std::path::PathBuf {
        match &self.current_profile {
            Some(name) => Config::profile_path_near(&self.config_path, name),
            None => self.config_path.clone(),
        }
    }

    /// Переключается на профиль (или на основной при `None`).
    /// При несохранённых изменениях переключение блокируется.
    fn switch_profile(&mut self, name: Option<String>) {
        if self.state.is_dirty() {
            self.state.set_status((false, "Сохраните изменения перед сменой профиля".to_string()));
            return;
        }
        let path = match &name {
            Some(profile) => Config::profile_path_near(&self.config_path, profile),
            None => self.config_path.clone(),
        };
        match Config::load_with_outcome(&path) {
            Ok(LoadOutcome::Loaded(config)) => {
                let describe = name
                    .as_deref()
                    .map(|n| format!("профиль {n:?}"))
                    .unwrap_or_else(|| "конфигурация".to_string());
                self.load_config(config, name, format!("{describe} загружена"));
            }
            Ok(LoadOutcome::Missing) => {
                let describe = name
                    .as_deref()
                    .map(|n| format!("профиль {n:?}"))
                    .unwrap_or_else(|| "конфигурация".to_string());
                self.load_config(
                    Config::default(),
                    name,
                    format!("{describe}: файл не найден — создан новый"),
                );
            }
            Ok(LoadOutcome::Invalid { error }) => {
                // Файл не переименовывается — просто показываем ошибку проверки.
                self.state
                    .set_status((false, format!("Файл не прошёл проверку: {error}")));
            }
            Ok(LoadOutcome::Corrupted { error, backup }) => {
                let mut message = format!("файл повреждён: {error}");
                if let Some(backup) = backup {
                    message.push_str(&format!("; резервная копия: {}", backup.display()));
                }
                self.state.set_status((false, message));
            }
            Err(err) => {
                self.state
                    .set_status((false, format!("Не удалось открыть файл: {err:#}")));
            }
        }
    }

    /// Заменяет конфигурацию в памяти (сброс черновиков и снимка сохранённого).
    /// История отмены очищается: конфиг другого профиля в истории недопустим.
    fn load_config(&mut self, config: Config, name: Option<String>, status: String) {
        self.state.config = config;
        self.state.drafts = vec![None; KeyId::ALL.len()];
        self.state.selected_key = None;
        self.state.saved_config = serde_json::to_string(&self.state.config).unwrap_or_default();
        self.state.history.clear();
        self.state.redo.clear();
        self.state.history_coalesce = None;
        self.state.pending_delete = None;
        self.current_profile = name;
        self.state.set_status((true, status));
    }

    /// Окно «Новый профиль…» / «Сохранить как профиль…».
    fn draw_profile_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut buffer) = self.profile_dialog.take() else {
            return;
        };
        let save_as = self.profile_dialog_save_as;
        let mut apply: Option<String> = None;
        let mut cancelled = false;

        egui::Window::new(if save_as {
            "Сохранить как профиль…"
        } else {
            "Новый профиль…"
        })
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(if save_as {
                "Сохранить текущую конфигурацию в профиль с именем:"
            } else {
                "Имя нового профиля:"
            });
            ui.add(egui::TextEdit::singleline(&mut buffer).hint_text("например: game"));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if primary_button(ui, if save_as { "Сохранить" } else { "Создать" }).clicked() {
                    apply = Some(buffer.clone());
                }
                if ui.button("Отмена").clicked() {
                    cancelled = true;
                }
            });
        });

        if cancelled {
            self.profile_dialog = None;
            return;
        }
        let Some(raw_name) = apply else {
            // Окно всё ещё открыто — сохраняем введённое имя.
            self.profile_dialog = Some(buffer);
            return;
        };

        let name = raw_name.trim().to_string();
        if let Err(err) = crate::config::validate_profile_name(&name) {
            self.state
                .set_status((false, format!("Неверное имя профиля: {err}")));
            self.profile_dialog = Some(name);
            return;
        }

        let path = Config::profile_path_near(&self.config_path, &name);
        if save_as {
            let result = self
                .state
                .config
                .validate()
                .and_then(|()| Config::save_atomic(&path, &self.state.config));
            match result {
                Ok(()) => {
                    self.current_profile = Some(name.clone());
                    self.state.saved_config =
                        serde_json::to_string(&self.state.config).unwrap_or_default();
                    self.state
                        .set_status((true, format!("Сохранено в профиль {name:?}")));
                    crate::single_instance::signal_reload();
                }
                Err(err) => {
                    self.state
                        .set_status((false, format!("Не сохранено: {err:#}")));
                }
            }
            return;
        }

        if path.exists() {
            self.state
                .set_status((false, format!("Профиль {name:?} уже существует")));
            self.profile_dialog = Some(name);
            return;
        }
        match Config::save_atomic(&path, &Config::default()) {
            Ok(()) => {
                self.load_config(
                    Config::default(),
                    Some(name.clone()),
                    format!("Профиль {name:?} создан"),
                );
            }
            Err(err) => {
                self.state
                    .set_status((false, format!("Не удалось создать профиль: {err:#}")));
            }
        }
    }

    /// Выгружает текущую конфигурацию (без полностью пустых строк автозамены) в файл.
    fn export_current(&mut self) {
        self.state.config.hotstrings.retain(|hotstring| {
            !hotstring.trigger.trim().is_empty() || !hotstring.value.trim().is_empty()
        });
        if let Err(err) = self.state.config.validate() {
            self.state.set_status((false, format!("Не выгружено: {err:#}")));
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
                    .set_status((true, format!("Выгружено в: {}", path.display())));
            }
            Err(err) => {
                self.state
                    .set_status((false, format!("Не выгружено: {err:#}")));
            }
        }
    }

    /// Импортирует конфигурацию из выбранного файла, заменяя текущую.
    fn import_from_dialog(&mut self, ctx: &egui::Context) {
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
                    .set_status((false, format!("Не импортировано: {err}")));
                return;
            }
        };
        let raw = raw.trim_start_matches('\u{FEFF}');
        let parsed = match serde_json::from_str::<Config>(raw) {
            Ok(config) => config,
            Err(err) => {
                self.state
                    .set_status((false, format!("Не импортировано: {err}")));
                return;
            }
        };
        if let Err(err) = parsed.validate() {
            self.state
                .set_status((false, format!("Не импортировано: {err:#}")));
            return;
        }
        self.state.push_history();
        self.state.config = parsed;
        self.state.drafts = vec![None; KeyId::ALL.len()];
        self.state.selected_key = None;
        // В импортированном конфиге может быть другая тема — применяем сразу.
        let dark = crate::theme::resolve(self.state.config.settings.theme) == Some(true);
        apply_theme(ctx, dark);
        self.state
            .set_status((true, format!("Импортировано: {}", path.display())));
    }
}

/// Запускает перехват отдельным процессом (`run --minimized`).
///
/// Вызывать `commands::run::execute` прямо из окна нельзя: он блокирует
/// цикл событий egui до остановки перехвата, и GUI «виснет».
fn spawn_interception(
    config_path: &std::path::Path,
    profile: Option<&str>,
) -> anyhow::Result<()> {
    use std::process::Command;

    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.args(["run", "--minimized"]);
    match profile {
        // `--profile` разрешается относительно каталога по умолчанию; если GUI
        // открыт с другим `--config`, передаём точный путь к файлу профиля.
        Some(name) => {
            let default_dir = Config::default_path()
                .parent()
                .map(std::path::Path::to_path_buf);
            let near_dir = config_path.parent().map(std::path::Path::to_path_buf);
            if default_dir == near_dir {
                cmd.arg("--profile").arg(name);
            } else {
                cmd.arg("--config").arg(Config::profile_path_near(config_path, name));
            }
        }
        None => {
            cmd.arg("--config").arg(config_path);
        }
    }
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
            let path = self.active_path();
            self.state.save(&path);
        }
        // Ctrl+Z / Ctrl+Shift+Z — отмена и повтор изменений конфигурации.
        let (z_pressed, shift) =
            ctx.input(|i| (i.key_pressed(egui::Key::Z) && i.modifiers.command, i.modifiers.shift));
        if z_pressed {
            if shift {
                self.state.redo();
            } else {
                self.state.undo();
            }
        }

        // Ctrl+= / Ctrl+- / Ctrl+0 — масштаб интерфейса (0.8–1.6, шаг 0.1;
        // Ctrl+0 — сброс до 100%). Масштаб живёт до перезапуска, в конфиг не пишется.
        // Ввод читаем сначала, затем применяем масштаб: ctx.set_zoom_factor нельзя
        // вызывать внутри ctx.input (вложенная запись во внутреннее состояние).
        let (command, equals, minus, zero) = ctx.input(|i| {
            (
                i.modifiers.command,
                i.key_pressed(egui::Key::Equals),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Num0),
            )
        });
        if command && (equals || minus || zero) {
            let current = ctx.zoom_factor();
            let next = if equals {
                (current + 0.1).clamp(0.8, 1.6)
            } else if minus {
                (current - 0.1).clamp(0.8, 1.6)
            } else {
                1.0
            };
            ctx.set_zoom_factor(next);
            ctx.request_repaint();
        }

        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            let dirty = self.state.is_dirty();
            let interception_running = crate::single_instance::is_running();
            // Ряд 1: вкладки и главные действия.
            ui.horizontal(|ui| {
                for tab in Tab::ALL {
                    if ui
                        .selectable_label(
                            self.active_tab == tab,
                            format!("{} {}", tab.icon(), tab.title()),
                        )
                        .clicked()
                    {
                        self.active_tab = tab;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Закрыть").clicked() {
                        if dirty {
                            self.state.confirm_close = true;
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    let save_label = if dirty { "Сохранить •" } else { "Сохранить" };
                    if ui.button(save_label).clicked() {
                        let path = self.active_path();
                        self.state.save(&path);
                    }
                    // Если перехват уже работает, второй экземпляр не стартует
                    // (защита от двух экземпляров) — кнопка неактивна.
                    let t = tokens(self.dark);
                    let launch_button = egui::Button::new(
                        egui::RichText::new("Сохранить и запустить перехват")
                            .font(semibold(14.5))
                            .color(t.on_accent),
                    )
                    .fill(t.accent_fill);
                    let launch = ui.add_enabled(!interception_running, launch_button);
                    let launch = if interception_running {
                        launch.on_hover_text(
                            "Перехват уже запущен — сохранение применится к нему без перезапуска",
                        )
                    } else {
                        launch
                    };
                    if launch.clicked() {
                        let path = self.active_path();
                        let profile = self.current_profile.clone();
                        self.state.save(&path);
                        if self.state.status.as_ref().is_some_and(|(ok, _)| *ok) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            if let Err(err) = spawn_interception(&path, profile.as_deref()) {
                                self.state.set_status((false, format!("Ошибка запуска: {err:#}")));
                            }
                        }
                    }
                });
            });
            ui.add_space(2.0);
            // Ряд 2: профиль и операции с файлом.
            ui.horizontal(|ui| {
                let profiles = Config::list_profiles_near(&self.config_path);
                let mut profile_label = self
                    .current_profile
                    .clone()
                    .unwrap_or_else(|| "Основной".to_string());
                let mut picked: Option<Option<String>> = None;
                egui::ComboBox::from_id_source("profile")
                    .width(150.0)
                    .selected_text(profile_label.clone())
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(&mut profile_label, "Основной".to_string(), "Основной")
                            .changed()
                        {
                            picked = Some(None);
                        }
                        for name in &profiles {
                            if ui
                                .selectable_value(&mut profile_label, name.clone(), name.clone())
                                .changed()
                            {
                                picked = Some(Some(name.clone()));
                            }
                        }
                    });
                if let Some(pick) = picked {
                    self.switch_profile(pick);
                }
                if ui.button("Новый профиль…").clicked() {
                    if self.state.is_dirty() {
                        self.state.set_status((
                            false,
                            "Сохраните изменения перед созданием профиля".to_string(),
                        ));
                    } else {
                        self.profile_dialog = Some(String::new());
                        self.profile_dialog_save_as = false;
                    }
                }
                if ui.button("Сохранить как профиль…").clicked() {
                    self.profile_dialog = Some(String::new());
                    self.profile_dialog_save_as = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Экспорт…").clicked() {
                        self.export_current();
                    }
                    if ui.button("Импорт…").clicked() {
                        self.import_from_dialog(ctx);
                    }
                });
            });
        });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if crate::single_instance::is_running() {
                    success_label(ui, "●");
                    ui.label("Перехват: запущен");
                } else {
                    muted(ui, "●");
                    ui.label("Перехват: остановлен");
                }
                if self.state.is_dirty() {
                    warning_label(ui, "●");
                    ui.label("Есть несохранённые изменения");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    muted(ui, format!("Файл: {}", self.active_path().display()));
                });
            });
        });

        // Список клавиш виден только на вкладке «Клавиша».
        if self.active_tab == Tab::Key {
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
                            let remapping = self.state.config.remappings.get(&key);
                            if keycap(ui, key, remapping, selection == Some(key)).clicked() {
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

                    self.state.selected_key = selection;
                });
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.active_tab {
                Tab::Key => self.draw_key_tab(ui),
                Tab::Hotstrings => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        card(ui, |ui| self.draw_hotstrings(ui));
                    });
                }
                Tab::Processes => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        card(ui, |ui| self.draw_target_processes(ui));
                    });
                }
                Tab::Settings => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.draw_settings_tab(ui, ctx);
                    });
                }
                Tab::Check => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.draw_check_tab(ui);
                    });
                }
                Tab::Log => {
                    self.draw_log_tab(ui);
                }
            }
        });

        // Тост: последнее сообщение статуса в правом верхнем углу (5 секунд).
        self.draw_toast(ctx);

        // Заголовок окна: профиль и метка несохранённых изменений.
        let profile_name = self.current_profile.as_deref().unwrap_or("основной конфиг");
        let dirty_mark = if self.state.is_dirty() { " •" } else { "" };
        let title = format!("KeyRemapper — {profile_name}{dirty_mark}");
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        if self.state.confirm_close {
            self.draw_close_confirmation(ctx);
        }
        if self.profile_dialog.is_some() {
            self.draw_profile_dialog(ctx);
        }
        if self.processes_picker_open {
            self.draw_process_picker(ctx);
        }
        if self.state.pending_delete.is_some() {
            self.draw_delete_confirmation(ctx);
        }

        // Статус автоскрывается через 5 секунд; пока он виден, запрашиваем
        // редкие кадры. В простое перерисовка не требуется — иначе CPU
        // загружен без причины.
        if let Some(at) = self.state.status_shown_at {
            if at.elapsed() >= std::time::Duration::from_secs(5) {
                self.state.status = None;
                self.state.status_shown_at = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
    }
}

impl GuiApp {
    /// Диалог «Несохранённые изменения» перед закрытием окна.
    pub(super) fn draw_close_confirmation(&mut self, ctx: &egui::Context) {
        let mut decision: Option<bool> = None;
        egui::Window::new("Несохранённые изменения")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Есть несохранённые изменения. Сохранить перед закрытием?");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, "Сохранить и закрыть").clicked() {
                        let path = self.active_path();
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

    /// Тост: последнее сообщение статуса в правом верхнем углу (показывается 5 секунд).
    pub(super) fn draw_toast(&self, ctx: &egui::Context) {
        let Some((ok, message)) = &self.state.status else {
            return;
        };
        let t = tokens(self.dark);
        let color = if *ok { t.success } else { t.error };
        let symbol = if *ok { "✔" } else { "✘" };
        egui::Area::new(egui::Id::new("toast"))
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 84.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let style = ui.style().clone();
                // Фон — surface, текст — text; рамку даёт Frame::group (border).
                egui::Frame::group(&style)
                    .fill(t.surface)
                    .rounding(egui::Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal_top(|ui| {
                            ui.colored_label(color, egui::RichText::new(symbol).size(14.0));
                            ui.label(egui::RichText::new(message).color(t.text));
                        });
                    });
            });
    }

    /// Маленькое окно подтверждения удаления (автозамена, фильтр процесса).
    pub(super) fn draw_delete_confirmation(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.state.pending_delete.clone() else {
            return;
        };
        let description = match &pending {
            PendingDelete::Key(key) => format!("назначение клавиши {key}?"),
            PendingDelete::Hotstring(index) => self
                .state
                .config
                .hotstrings
                .get(*index)
                .map(|hotstring| format!("строку автозамены «{}»?", hotstring.trigger))
                .unwrap_or_else(|| "строку автозамены?".to_string()),
            PendingDelete::Target(index) => self
                .state
                .config
                .target_processes
                .get(*index)
                .map(|filter| format!("фильтр процесса «{}»?", filter.describe()))
                .unwrap_or_else(|| "фильтр процесса?".to_string()),
            PendingDelete::Excluded(index) => self
                .state
                .config
                .excluded_processes
                .get(*index)
                .map(|filter| format!("исключение процесса «{}»?", filter.describe()))
                .unwrap_or_else(|| "исключение процесса?".to_string()),
        };

        let mut decision: Option<bool> = None;
        egui::Window::new("Подтверждение удаления")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(format!("Удалить {description}"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Удалить").clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Отмена").clicked() {
                        decision = Some(false);
                    }
                });
            });

        self.state.pending_delete = None;
        if decision == Some(true) {
            match pending {
                PendingDelete::Key(key) => {
                    self.state.push_history();
                    self.state.config.remappings.remove(&key);
                }
                PendingDelete::Hotstring(index) => {
                    if index < self.state.config.hotstrings.len() {
                        self.state.push_history();
                        self.state.config.hotstrings.remove(index);
                        self.state
                            .set_status((true, "Строка автозамены удалена".to_string()));
                    }
                }
                PendingDelete::Target(index) => {
                    if index < self.state.config.target_processes.len() {
                        self.state.push_history();
                        self.state.config.target_processes.remove(index);
                        self.state
                            .set_status((true, "Фильтр процесса удалён".to_string()));
                    }
                }
                PendingDelete::Excluded(index) => {
                    if index < self.state.config.excluded_processes.len() {
                        self.state.push_history();
                        self.state.config.excluded_processes.remove(index);
                        self.state
                            .set_status((true, "Исключение процесса удалено".to_string()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{HotkeyKey, Hotstring, Modifier, Remapping, Step, StepKey, TargetProcess};
    use crate::gui::keys::{ActionType, KeyDraft, StepDraft, StepKind, special_combo_text};
    use crate::gui::processes::{apply_process_edits, shorten_path, ProcessEdit};
    use crate::{datetime, special_chars};

    fn text_draft(value: &str) -> KeyDraft {
        KeyDraft {
            action_type: ActionType::Text,
            text: value.to_string(),
            special_value: String::new(),
            special_index: 0,
            datetime_format: "%Y".to_string(),
            steps: Vec::new(),
            hotkey_modifiers: Vec::new(),
            hotkey_key: HotkeyKey::Tab,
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
    fn special_char_remapping_keeps_catalog_label() {
        let item = special_chars::CATALOG.first().expect("каталог не пуст");
        let mut draft = text_draft("");
        draft.action_type = ActionType::SpecialChar;
        draft.special_value = item.value.to_string();

        match draft.to_remapping() {
            Some(Remapping::SpecialChar { value, label }) => {
                assert_eq!(value, item.value);
                assert_eq!(label.as_deref(), Some(item.name));
            }
            other => panic!("ожидался SpecialChar, получено: {other:?}"),
        }
    }

    #[test]
    fn special_char_remapping_custom_value_has_no_label() {
        let custom = "\u{E000}".to_string();
        assert!(special_chars::CATALOG
            .iter()
            .all(|item| item.value != custom));

        let mut draft = text_draft("");
        draft.action_type = ActionType::SpecialChar;
        draft.special_value = custom.clone();

        match draft.to_remapping() {
            Some(Remapping::SpecialChar { value, label }) => {
                assert_eq!(value, custom);
                assert_eq!(label, None);
            }
            other => panic!("ожидался SpecialChar, получено: {other:?}"),
        }
    }

    #[test]
    fn special_combo_text_follows_value_not_index() {
        let item = &special_chars::CATALOG[1];
        assert_eq!(
            special_combo_text(item.value),
            format!("{} — {}", item.value, item.name)
        );
        assert_eq!(special_combo_text(""), "Свой символ");
        assert_eq!(special_combo_text("\u{E000}"), "Свой символ: \u{E000}");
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
        // Символ есть в каталоге — подпись сохраняется (см. задачу B4).
        assert_eq!(
            draft.to_remapping(),
            Some(Remapping::SpecialChar {
                value: "₽".to_string(),
                label: Some("Российский рубль".to_string()),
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
            step_key: HotkeyKey::Tab,
            step_modifiers: Vec::new(),
        });
        draft.steps.push(StepDraft {
            kind: StepKind::Key,
            text: String::new(),
            special_value: String::new(),
            datetime_format: String::new(),
            delay_ms: 0,
            step_key: HotkeyKey::Tab,
            step_modifiers: Vec::new(),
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
    fn hotkey_draft_roundtrip() {
        let remapping = Remapping::Hotkey {
            modifiers: vec![Modifier::Ctrl, Modifier::Shift],
            key: HotkeyKey::S,
        };
        let draft = KeyDraft::from_remapping(Some(&remapping));
        assert_eq!(draft.action_type, ActionType::Hotkey);
        assert_eq!(draft.hotkey_modifiers, vec![Modifier::Ctrl, Modifier::Shift]);
        assert_eq!(draft.hotkey_key, HotkeyKey::S);
        assert_eq!(draft.to_remapping(), Some(remapping));

        // Без модификаторов сочетание тоже сохраняется: нажатие одной клавиши.
        let single = KeyDraft::from_remapping(Some(&Remapping::Hotkey {
            modifiers: Vec::new(),
            key: HotkeyKey::Tab,
        }));
        assert_eq!(
            single.to_remapping(),
            Some(Remapping::Hotkey {
                modifiers: Vec::new(),
                key: HotkeyKey::Tab
            })
        );
    }

    #[test]
    fn clear_button_resets_draft_completely() {
        let remapping = Remapping::DateTime { format: "%Y".to_string() };
        let mut draft = KeyDraft::from_remapping(Some(&remapping));
        draft.special_index = 3;
        draft.clear();
        assert_eq!(draft.to_remapping(), None);
        assert!(draft.datetime_format.is_empty());
        assert_eq!(draft.special_index, 0);
        assert_eq!(draft, KeyDraft::new());
    }

    #[test]
    fn clear_is_undoable_and_leaves_clean_state() {
        let mut state = AppState::new(Config::default());
        {
            let draft = state.draft_mut(KeyId::F1);
            draft.action_type = ActionType::DateTime;
            draft.datetime_format = "%Y".to_string();
        }
        state.apply_draft(KeyId::F1);
        assert!(state.config.remappings.contains_key(&KeyId::F1));

        state.draft_mut(KeyId::F1).clear();
        state.apply_draft(KeyId::F1);
        assert!(!state.config.remappings.contains_key(&KeyId::F1));
        assert!(!state.is_dirty());

        state.undo();
        assert_eq!(
            state.config.remappings.get(&KeyId::F1),
            Some(&Remapping::DateTime { format: "%Y".to_string() })
        );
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
            kind: StepKind::Key,
            text: String::new(),
            special_value: String::new(),
            datetime_format: String::new(),
            delay_ms: 0,
            step_key: HotkeyKey::Enter,
            step_modifiers: Vec::new(),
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

    #[test]
    fn save_lists_multiple_validation_errors() {
        let dir = std::env::temp_dir().join("keyremapper-gui-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("multi_invalid.json");

        let mut state = AppState::new(Config::default());
        state.config.target_processes.push(TargetProcess::new("   "));
        state
            .config
            .hotstrings
            .push(Hotstring { trigger: String::new(), value: "текст".to_string() });
        state.save(&path);

        let message = state.status.as_ref().map(|(_, m)| m.clone()).unwrap_or_default();
        assert!(message.contains("Найдено ошибок: 2"), "{message}");
        assert!(message.contains("target_processes[0]"), "{message}");
        assert!(message.contains("hotstrings[0]"), "{message}");
    }

    #[test]
    fn history_undo_and_redo_restore_config() {
        let mut state = AppState::new(Config::default());
        state.config.hotstrings.push(Hotstring { trigger: ";д".to_string(), value: "один".to_string() });
        state.push_history();
        state.config.hotstrings.push(Hotstring { trigger: ";и".to_string(), value: "два".to_string() });
        assert_eq!(state.config.hotstrings.len(), 2);

        state.undo();
        assert_eq!(state.config.hotstrings.len(), 1);
        assert!(state.status.as_ref().is_some_and(|(ok, _)| *ok));

        state.redo();
        assert_eq!(state.config.hotstrings.len(), 2);
    }

    #[test]
    fn history_is_capped_at_fifty() {
        let mut state = AppState::new(Config::default());
        for index in 0..60 {
            state.config.hotstrings.push(Hotstring {
                trigger: format!(";t{index}"),
                value: "x".to_string(),
            });
            state.push_history();
        }
        assert_eq!(state.history.len(), HISTORY_LIMIT);
    }

    #[test]
    fn coalesced_history_merges_consecutive_edits() {
        let mut state = AppState::new(Config::default());
        // Порядок как в UI: снимок кладётся ДО применения правки кадра.
        state.push_history_coalesced("hotstring:0");
        state
            .config
            .hotstrings
            .push(Hotstring { trigger: ";д".to_string(), value: "один".to_string() });
        // Та же серия — второй снимок не кладётся.
        state.push_history_coalesced("hotstring:0");
        state.config.hotstrings[0].value = "два".to_string();
        assert_eq!(state.history.len(), 1);

        // Другая серия — новый снимок (состояние после первой серии).
        state.push_history_coalesced("hotstring:1");
        state.config.hotstrings[0].value = "три".to_string();
        assert_eq!(state.history.len(), 2);

        // Шаг за шагом: сначала отменяется вторая серия, затем первая.
        state.undo();
        assert_eq!(state.config.hotstrings.len(), 1);
        assert_eq!(state.config.hotstrings[0].value, "два");
        state.undo();
        assert!(state.config.hotstrings.is_empty());
    }

    #[test]
    fn plain_push_history_breaks_coalescing() {
        let mut state = AppState::new(Config::default());
        state.push_history_coalesced("a");
        state.push_history();
        state.push_history_coalesced("a");
        assert_eq!(state.history.len(), 2);
    }

    #[test]
    fn apply_process_edits_stores_raw_values() {
        let mut filters = vec![TargetProcess::new("")];
        let edits = vec![ProcessEdit {
            index: 0,
            name: "notepad.exe".to_string(),
            path: "C:\\Program Files\\App\\app.exe".to_string(),
            title_regex: String::new(),
        }];
        apply_process_edits(&mut filters, &edits);
        assert_eq!(filters[0].name.as_deref(), Some("notepad.exe"));
        // Пробелы внутри пути сохранены как введены.
        assert_eq!(
            filters[0].path.as_deref(),
            Some("C:\\Program Files\\App\\app.exe")
        );
        assert_eq!(filters[0].title_regex, None);
    }

    #[test]
    fn process_edits_are_undoable() {
        let mut state = AppState::new(Config::default());
        state.config.target_processes.push(TargetProcess::new("notepad.exe"));
        let edits = vec![ProcessEdit {
            index: 0,
            name: "notepad.exe".to_string(),
            path: "C:\\a.exe".to_string(),
            title_regex: String::new(),
        }];
        state.push_history_coalesced("target:0");
        apply_process_edits(&mut state.config.target_processes, &edits);
        assert_eq!(state.config.target_processes[0].path.as_deref(), Some("C:\\a.exe"));

        state.undo();
        assert_eq!(state.config.target_processes[0].path, None);
    }

    #[test]
    fn profile_switch_clears_undo_history() {
        let mut app = GuiApp::new(Config::default(), std::path::PathBuf::from("config.json"));
        {
            let draft = app.state.draft_mut(KeyId::F1);
            draft.action_type = ActionType::Text;
            draft.text = "a".to_string();
        }
        app.state.apply_draft(KeyId::F1);
        assert!(!app.state.history.is_empty());

        app.load_config(Config::default(), Some("game".to_string()), "ok".to_string());
        assert!(app.state.history.is_empty());
        assert!(app.state.redo.is_empty());

        app.state.undo();
        // Конфиг нового профиля не изменился прошлой правкой.
        assert!(!app.state.config.remappings.contains_key(&KeyId::F1));
    }

    #[test]
    fn shorten_path_keeps_tail() {
        assert_eq!(shorten_path("C:\\app.exe"), "C:\\app.exe");
        let long = format!("{}end", "a".repeat(100));
        let shortened = shorten_path(&long);
        assert!(shortened.starts_with('…'));
        assert!(shortened.ends_with("end"));
        assert_eq!(shortened.chars().count(), 61);
    }
}