use std::path::Path;

use anyhow::Result;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};
use windows_core::PWSTR;

use super::{ForegroundInfo, ForegroundProvider, ProcessEntry, collect_running_processes};

const TITLE_BUFFER: usize = 512;
const PATH_BUFFER: usize = 1024;

pub struct WindowsProvider;

impl ForegroundProvider for WindowsProvider {
    fn foreground(&self) -> Result<ForegroundInfo> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() {
            return Ok(ForegroundInfo::default());
        }

        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        }

        let title = window_title(hwnd);
        let path = process_image_path(pid);
        let name = process_name(pid, path.as_deref());

        Ok(ForegroundInfo {
            pid,
            name,
            path,
            title,
        })
    }

    fn running_processes(&self) -> Result<Vec<ProcessEntry>> {
        collect_running_processes()
    }
}

fn window_title(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut buffer = [0u16; TITLE_BUFFER];
        let length = GetWindowTextW(hwnd, &mut buffer);
        if length <= 0 {
            return None;
        }
        let text = String::from_utf16_lossy(&buffer[..length as usize]);
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

fn process_image_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; PATH_BUFFER];
        let mut size = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        result.ok()?;

        let length = (size as usize).min(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..length]);
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

/// Имя процесса: из полного пути, иначе через sysinfo (например, для
/// защищённых процессов, где QueryFullProcessImageNameW отказал).
fn process_name(pid: u32, path: Option<&str>) -> Option<String> {
    if let Some(path) = path {
        if let Some(file_name) = Path::new(path).file_name() {
            let name = file_name.to_string_lossy().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }

    if pid == 0 {
        return None;
    }

    let mut sys = sysinfo::System::new();
    let target = sysinfo::Pid::from_u32(pid);
    sys.refresh_process(target);
    sys.process(target).map(|process| process.name().to_string())
}