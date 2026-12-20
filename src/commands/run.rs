use std::path::Path;

use anyhow::Result;

use crate::hook;
use crate::process_info;

use super::resolve_config_path;

pub fn execute(config: Option<&Path>, profile: Option<&str>, watch_config: bool, minimized: bool) -> Result<()> {
    let path = resolve_config_path(config, profile);
    hook::run(&path, watch_config, minimized, process_info::default_provider())
}