//! Event-driven foreground application identification for gaming profiles.
//!
//! The WinEvent hook observes only foreground-window changes. Process inspection is limited to
//! the executable image path and uses PROCESS_QUERY_LIMITED_INFORMATION; no process memory is read.

use std::{
    ffi::OsString,
    mem,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicIsize, Ordering},
        Mutex,
    },
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent, WINEVENTPROC},
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, PostMessageW},
    },
};

/// WM_APP message posted to the Noxium window when the foreground window changes.
pub const WM_APP_FOREGROUND_CHANGE: u32 = 0x8004;
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const MAX_IMAGE_PATH: usize = 32_768;

static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
static FOREGROUND_HOOK: OnceLock<Mutex<isize>> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundProcess {
    pub process_id: u32,
    pub executable_path: PathBuf,
}

impl ForegroundProcess {
    pub fn executable_name(&self) -> Option<&str> {
        self.executable_path.file_name()?.to_str()
    }
}

/// Start observing foreground-window changes. The callback only posts a small window message;
/// process inspection happens on the Noxium UI thread.
pub fn start_monitor(hwnd: HWND) -> Result<(), std::io::Error> {
    let hook_lock = FOREGROUND_HOOK.get_or_init(|| Mutex::new(0));
    let mut hook_handle = hook_lock
        .lock()
        .map_err(|_| std::io::Error::other("foreground hook lock is unavailable"))?;

    if *hook_handle != 0 {
        MAIN_WINDOW.store(hwnd as isize, Ordering::Release);
        return Ok(());
    }

    MAIN_WINDOW.store(hwnd as isize, Ordering::Release);
    let callback: WINEVENTPROC = Some(on_foreground_event);
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            ptr::null_mut(),
            callback,
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };

    if hook.is_null() {
        MAIN_WINDOW.store(0, Ordering::Release);
        return Err(std::io::Error::last_os_error());
    }

    *hook_handle = hook as isize;
    let current = unsafe { GetForegroundWindow() };
    unsafe {
        PostMessageW(hwnd, WM_APP_FOREGROUND_CHANGE, current as usize, 0);
    }
    Ok(())
}

/// Stop observing foreground changes and release the hook handle.
pub fn stop_monitor() {
    MAIN_WINDOW.store(0, Ordering::Release);
    let Some(hook_lock) = FOREGROUND_HOOK.get() else {
        return;
    };
    let Ok(mut hook_handle) = hook_lock.lock() else {
        return;
    };
    if *hook_handle != 0 {
        let hook = *hook_handle as HWINEVENTHOOK;
        unsafe {
            UnhookWinEvent(hook);
        }
        *hook_handle = 0;
    }
}

unsafe extern "system" fn on_foreground_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    foreground_window: HWND,
    _object_id: i32,
    _child_id: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let main_window = MAIN_WINDOW.load(Ordering::Acquire);
    if main_window == 0 {
        return;
    }

    unsafe {
        PostMessageW(
            main_window as HWND,
            WM_APP_FOREGROUND_CHANGE,
            foreground_window as usize,
            0,
        );
    }
}

/// Resolve a foreground HWND to its owning PID and executable path. Returns None when the
/// window has exited or the process does not permit limited-information queries.
pub fn inspect_window(hwnd: HWND) -> Option<ForegroundProcess> {
    if hwnd.is_null() {
        return None;
    }

    let mut process_id = 0u32;
    if unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) } == 0 || process_id == 0 {
        return None;
    }

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
    if process.is_null() {
        return None;
    }

    let mut buffer = vec![0u16; MAX_IMAGE_PATH];
    let mut length = buffer.len() as u32;
    let succeeded = unsafe {
        QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length)
    };
    unsafe {
        CloseHandle(process);
    }

    if succeeded == 0 || length == 0 || length as usize > buffer.len() {
        return None;
    }

    let executable_path = PathBuf::from(OsString::from_wide(&buffer[..length as usize]));
    Some(ForegroundProcess { process_id, executable_path })
}
