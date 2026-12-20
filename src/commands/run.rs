use std::path::Path;

use anyhow::Result;

use crate::console;
use crate::hook;
use crate::process_info;
use crate::single_instance;

use super::resolve_config_path;

pub fn execute(config: Option<&Path>, profile: Option<&str>, watch_config: bool, minimized: bool) -> Result<()> {
    // Защита от повторного запуска перехвата: два экземпляра поставили бы
    // по себе hook клавиш, и каждое нажатие обрабатывалось бы дважды.
    // GUI-редактор hook не ставит, поэтому guard проверяется только здесь.
    if !single_instance::ensure_single_instance() {
        console::print_line("KeyRemapper уже запущен. Повторный запуск перехвата игнорируется.");
        return Ok(());
    }

    let path = resolve_config_path(config, profile);
    hook::run(&path, watch_config, minimized, process_info::default_provider())
}