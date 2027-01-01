//! Windows shell lifecycle: tray residency, global toggle hotkey, and per-user startup entry.

use std::{
    io,
    mem,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    sync::OnceLock,
};

use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyW,
        RegSetValueExW,
    },
    UI::{
        Shell::{NOTIFYICONDATAW, Shell_NotifyIconW},
        WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, IDI_APPLICATION, IsWindowVisible,
            LoadIconW, PostMessageW, RegisterWindowMessageW, SetForegroundWindow, ShowWindow,
            TrackPopupMenu, SW_HIDE, SW_RESTORE,
        },
    },
};

const TRAY_ICON_ID: u32 = 1;
const NIM_ADD: u32 = 0;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 0x0001;
const NIF_ICON: u32 = 0x0002;
const NIF_TIP: u32 = 0x0004;
const WM_NULL: u32 = 0x0000;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;
const MENU_OPEN: u32 = 1;
const MENU_EXIT: u32 = 2;
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Noxium";
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;

pub const WM_TRAY_CALLBACK: u32 = 0x8003;
pub const GLOBAL_TOGGLE_HOTKEY_ID: i32 = 0x4E58;

static TASKBAR_CREATED_MESSAGE: OnceLock<u32> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    None,
    Toggle,
    Open,
    Quit,
}

pub fn install_tray_icon(hwnd: HWND) -> Result<(), io::Error> {
    let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    data.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ICON_ID;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY_CALLBACK;
    data.hIcon = unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) };

    if data.hIcon.is_null() {
        return Err(io::Error::last_os_error());
    }

    let tip: Vec<u16> = "Noxium — Ctrl+Shift+Space".encode_utf16().collect();
    let tip_buffer = ptr::addr_of_mut!(data.szTip).cast::<u16>();
    unsafe {
        ptr::copy_nonoverlapping(tip.as_ptr(), tip_buffer, tip.len().min(127));
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn remove_tray_icon(hwnd: HWND) {
    let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    data.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ICON_ID;
    data.uFlags = NIF_ICON;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

pub fn register_global_hotkey(hwnd: HWND) -> Result<(), io::Error> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    };

    let modifiers = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    let success = unsafe { RegisterHotKey(hwnd, GLOBAL_TOGGLE_HOTKEY_ID, modifiers, 0x20) };
    if success == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn unregister_global_hotkey(hwnd: HWND) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
    unsafe {
        UnregisterHotKey(hwnd, GLOBAL_TOGGLE_HOTKEY_ID);
    }
}

pub fn toggle_main_window(hwnd: HWND) {
    if unsafe { IsWindowVisible(hwnd) } != 0 {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    } else {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

pub fn show_main_window(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

pub fn handle_tray_event(hwnd: HWND, event: isize) -> TrayAction {
    match event as u32 {
        WM_LBUTTONUP | WM_LBUTTONDBLCLK => TrayAction::Toggle,
        WM_RBUTTONUP => show_tray_menu(hwnd),
        _ => TrayAction::None,
    }
}

fn show_tray_menu(hwnd: HWND) -> TrayAction {
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return TrayAction::None;
    }

    let open_label: Vec<u16> = "Open Noxium".encode_utf16().chain(Some(0)).collect();
    let exit_label: Vec<u16> = "Exit Noxium".encode_utf16().chain(Some(0)).collect();
    unsafe {
        AppendMenuW(menu, MF_STRING, MENU_OPEN as usize, open_label.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, MENU_EXIT as usize, exit_label.as_ptr());
    }

    let mut point: POINT = unsafe { mem::zeroed() };
    if unsafe { GetCursorPos(&mut point) } == 0 {
        unsafe { DestroyMenu(menu) };
        return TrayAction::None;
    }

    unsafe {
        SetForegroundWindow(hwnd);
    }
    let selected = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            hwnd,
            ptr::null(),
        )
    };
    unsafe {
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }

    match selected as u32 {
        MENU_OPEN => TrayAction::Open,
        MENU_EXIT => TrayAction::Quit,
        _ => TrayAction::None,
    }
}

pub fn taskbar_created_message() -> u32 {
    *TASKBAR_CREATED_MESSAGE.get_or_init(|| {
        let name: Vec<u16> = "TaskbarCreated".encode_utf16().chain(Some(0)).collect();
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

/// Install or remove Noxium's per-user sign-in entry. Startup launches minimized to the tray.
pub fn set_launch_on_startup(enabled: bool) -> Result<(), io::Error> {
    let key_path: Vec<u16> = RUN_KEY.encode_utf16().chain(Some(0)).collect();
    let value_name: Vec<u16> = RUN_VALUE.encode_utf16().chain(Some(0)).collect();
    let mut key = ptr::null_mut();

    if enabled {
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, key_path.as_ptr(), &mut key) };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }

        let write_result = (|| {
            let executable: PathBuf = std::env::current_exe()?;
            let command = format!("\"{}\" --background", executable.display());
            let value: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
            let status = unsafe {
                RegSetValueExW(
                    key,
                    value_name.as_ptr(),
                    0,
                    REG_SZ,
                    value.as_ptr().cast(),
                    (value.len() * mem::size_of::<u16>()) as u32,
                )
            };
            if status != 0 {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            Ok(())
        })();
        unsafe { RegCloseKey(key) };
        write_result
    } else {
        let status = unsafe { RegOpenKeyW(HKEY_CURRENT_USER, key_path.as_ptr(), &mut key) };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Ok(());
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }

        let delete_status = unsafe { RegDeleteValueW(key, value_name.as_ptr()) };
        unsafe { RegCloseKey(key) };
        if delete_status == 0 || delete_status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(delete_status as i32))
        }
    }
}
