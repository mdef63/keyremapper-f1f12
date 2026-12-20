use anyhow::Result;

/// Сведения о процессе активного окна.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForegroundInfo {
    pub pid: u32,
    pub name: Option<String>,
    pub path: Option<String>,
    pub title: Option<String>,
}

impl ForegroundInfo {
    pub fn describe(&self) -> String {
        let name = self.name.as_deref().unwrap_or("?");
        let title = self.title.as_deref().unwrap_or("");
        if title.is_empty() {
            format!("{name} (PID {})", self.pid)
        } else {
            format!("{name} (PID {}): {title}", self.pid)
        }
    }
}

/// Запись о запущенном процессе для команды list-processes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub path: Option<String>,
}

/// Источник сведений о процессе активного окна.
///
/// Отделён трейтом, чтобы реализации для Linux и macOS можно было добавить
/// позже без изменения остального кода.
pub trait ForegroundProvider: Send + Sync {
    fn foreground(&self) -> Result<ForegroundInfo>;
    fn running_processes(&self) -> Result<Vec<ProcessEntry>>;
}

/// Список запущенных процессов через sysinfo (кроссплатформенно).
pub fn collect_running_processes() -> Result<Vec<ProcessEntry>> {
    let mut sys = sysinfo::System::new_all();
    sys.refresh_all();

    let mut entries: Vec<ProcessEntry> = sys
        .processes()
        .values()
        .map(|process| ProcessEntry {
            pid: process.pid().as_u32(),
            name: process.name().to_string(),
            path: process.exe().map(|exe| exe.to_string_lossy().to_string()),
        })
        .collect();

    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.pid.cmp(&b.pid))
    });

    Ok(entries)
}

pub fn default_provider() -> std::sync::Arc<dyn ForegroundProvider> {
    #[cfg(windows)]
    {
        std::sync::Arc::new(windows_impl::WindowsProvider)
    }
    #[cfg(not(windows))]
    {
        std::sync::Arc::new(stub::StubProvider)
    }
}

#[cfg(windows)]
mod windows_impl;

#[cfg(not(windows))]
mod stub;