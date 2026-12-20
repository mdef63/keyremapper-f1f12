use anyhow::Result;

use super::{ForegroundInfo, ForegroundProvider, ProcessEntry, collect_running_processes};

/// Заглушка для не-Windows платформ: список процессов работает через sysinfo,
/// сведения об активном окне пока недоступны.
pub struct StubProvider;

impl ForegroundProvider for StubProvider {
    fn foreground(&self) -> Result<ForegroundInfo> {
        Ok(ForegroundInfo::default())
    }

    fn running_processes(&self) -> Result<Vec<ProcessEntry>> {
        collect_running_processes()
    }
}