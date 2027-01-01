//! Lightweight Win32 bootstrap UI. The production renderer will move to Direct2D/DirectWrite.

use std::{
    ffi::OsStr,
    io, mem,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};

use noxium_companion::{GeminiClient, GeminiError, NOXY_SYSTEM_INSTRUCTION};
use super::windows_lifecycle::{self, TrayAction, GLOBAL_TOGGLE_HOTKEY_ID, WM_TRAY_CALLBACK};
use super::windows_foreground::{self, ForegroundProcess, WM_APP_FOREGROUND_CHANGE};
use noxium_core::{
    config::{AppConfig, GameProfile},
    secrets::{SecretStore, WindowsCredentialStore},
    theme::NOXIUM_DARK,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreatePen,
        CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, Ellipse, EndPaint,
        FF_DONTCARE, FW_BOLD, FW_NORMAL, FillRect, InvalidateRect, LineTo, MoveToEx,
        OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, RoundRect, SelectObject, SetBkMode,
        SetTextColor, TRANSPARENT, TextOutW,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::Input::KeyboardAndMouse::EnableWindow,
    UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        GetClientRect, GetDlgItem, GetMessageW, GetWindowTextLengthW, GetWindowTextW, IDC_ARROW,
        IsWindowVisible,
        KillTimer, LoadCursorW, MSG, MoveWindow, PostMessageW, PostQuitMessage, RegisterClassW,
        DestroyWindow, SendMessageW, SW_HIDE, SW_SHOW, SetTimer, SetWindowTextW, ShowWindow,
        TranslateMessage, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SHOWWINDOW, WM_SIZE, WM_TIMER, WNDCLASSW,
        WS_BORDER, WS_CHILD,
        WS_OVERLAPPEDWINDOW, WS_TABSTOP,
    },
};
use zeroize::Zeroizing;

const CLASS_NAME: &str = "NoxiumNativeWindow";
const WINDOW_TITLE: &str = "Noxium";
const GAME_BUTTON: (i32, i32, i32, i32) = (286, 496, 488, 538);
const GEMINI_KEY_EDIT_ID: u16 = 2_001;
const GEMINI_VALIDATE_BUTTON_ID: u16 = 2_002;
const GEMINI_REMOVE_BUTTON_ID: u16 = 2_003;
const WM_APP_GEMINI_VALIDATION: u32 = 0x8001;
const WM_APP_NOXY_REPLY: u32 = 0x8002;
const WM_APP_NOXY_DELTA: u32 = 0x8005;
const CHAT_HISTORY_ID: u16 = 2_004;
const CHAT_INPUT_ID: u16 = 2_005;
const CHAT_SEND_ID: u16 = 2_006;
const CHAT_CLEAR_ID: u16 = 2_007;
const STARTUP_TOGGLE_ID: u16 = 2_008;
const GAME_ADD_BUTTON_ID: u16 = 2_009;
const GAME_REMOVE_BUTTON_ID: u16 = 2_010;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_CHECKED: usize = 1;
const TIMER_EYE_ANIMATION: usize = 1;
const TIMER_EYE_BLINK: usize = 2;
const TIMER_MOOD_RESET: usize = 3;
const PENDING_REPLY: &str = "Noxy is thinking...";

static APP_CONFIG: OnceLock<Mutex<AppConfig>> = OnceLock::new();
static CONFIG_PATH: OnceLock<PathBuf> = OnceLock::new();
static STATUS: OnceLock<Mutex<String>> = OnceLock::new();
static CHAT_LOG: OnceLock<Mutex<String>> = OnceLock::new();
static NOXY_SESSION: OnceLock<Mutex<Option<noxium_companion::GeminiSession>>> = OnceLock::new();
static COMPANION_READY: AtomicBool = AtomicBool::new(false);
static COMPANION_VIEW: AtomicBool = AtomicBool::new(false);
static PREFERENCES_VIEW: AtomicBool = AtomicBool::new(false);
static GAMING_VIEW: AtomicBool = AtomicBool::new(false);
static GAME_FOREGROUND: AtomicBool = AtomicBool::new(false);
static ACTIVE_FOREGROUND_PID: AtomicU32 = AtomicU32::new(0);
static FOREGROUND_APP: OnceLock<Mutex<Option<ForegroundProcess>>> = OnceLock::new();
static FOREGROUND_MONITOR_READY: AtomicBool = AtomicBool::new(false);
static TRAY_ICON_READY: AtomicBool = AtomicBool::new(false);
static GLOBAL_HOTKEY_READY: AtomicBool = AtomicBool::new(false);
static NOXY_BUSY: AtomicBool = AtomicBool::new(false);
static NOXY_DELTA_POSTED: AtomicBool = AtomicBool::new(false);
static NOXY_EYES: OnceLock<Mutex<NoxyEyes>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoxyMood {
    Idle,
    Focused,
    Thinking,
    Speaking,
    Concerned,
}

#[derive(Debug, Clone, Copy)]
struct NoxyEyes {
    pupil_x: i32,
    pupil_y: i32,
    target_x: i32,
    target_y: i32,
    blink_step: u8,
    mood: NoxyMood,
}

impl Default for NoxyEyes {
    fn default() -> Self {
        Self {
            pupil_x: 0,
            pupil_y: 0,
            target_x: 0,
            target_y: 0,
            blink_step: 0,
            mood: NoxyMood::Idle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoxyFailure {
    MissingKey,
    InvalidKey,
    Connection,
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    initialize_config()?;
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        if instance.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }

        let class_name = wide(CLASS_NAME);
        let window_title = wide(WINDOW_TITLE);
        let window_class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: ptr::null_mut(),
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };

        if RegisterClassW(&window_class) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            window_title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1240,
            820,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }

        create_companion_controls(hwnd, instance);
        layout_companion_controls(hwnd);

        match windows_foreground::start_monitor(hwnd) {
            Ok(()) => FOREGROUND_MONITOR_READY.store(true, Ordering::Relaxed),
            Err(error) => {
                FOREGROUND_MONITOR_READY.store(false, Ordering::Relaxed);
                set_status(&format!("FOREGROUND DETECTION UNAVAILABLE / {error}"));
            }
        }

        match windows_lifecycle::install_tray_icon(hwnd) {
            Ok(()) => {
                TRAY_ICON_READY.store(true, Ordering::Relaxed);
                set_status("NOXIUM IS RUNNING / AVAILABLE FROM THE SYSTEM TRAY");
            }
            Err(error) => {
                TRAY_ICON_READY.store(false, Ordering::Relaxed);
                set_status(&format!("SYSTEM TRAY UNAVAILABLE / {error}"));
            }
        }
        match windows_lifecycle::register_global_hotkey(hwnd) {
            Ok(()) => GLOBAL_HOTKEY_READY.store(true, Ordering::Relaxed),
            Err(error) => {
                GLOBAL_HOTKEY_READY.store(false, Ordering::Relaxed);
                set_status(&format!("GLOBAL SHORTCUT UNAVAILABLE / {error}"));
            }
        }

        let start_hidden = std::env::args().any(|argument| argument == "--background");
        if start_hidden {
            ShowWindow(hwnd, SW_HIDE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }

        let mut message: MSG = mem::zeroed();
        loop {
            let result = GetMessageW(&mut message, ptr::null_mut(), 0, 0);
            if result == -1 {
                return Err(std::io::Error::last_os_error().into());
            }
            if result == 0 {
                break;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    Ok(())
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_created = windows_lifecycle::taskbar_created_message();
    if taskbar_created != 0 && message == taskbar_created {
        match windows_lifecycle::install_tray_icon(hwnd) {
            Ok(()) => TRAY_ICON_READY.store(true, Ordering::Relaxed),
            Err(error) => {
                TRAY_ICON_READY.store(false, Ordering::Relaxed);
                set_status(&format!("SYSTEM TRAY RECONNECT FAILED / {error}"));
            }
        }
        return 0;
    }

    match message {
        WM_CREATE => 0,
        WM_CLOSE => {
            if !TRAY_ICON_READY.load(Ordering::Relaxed)
                && !GLOBAL_HOTKEY_READY.load(Ordering::Relaxed)
            {
                unsafe { DestroyWindow(hwnd) };
            } else {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                set_status_and_redraw(hwnd, "RUNNING IN THE BACKGROUND / OPEN FROM THE SYSTEM TRAY");
            }
            0
        }
        WM_HOTKEY if wparam == GLOBAL_TOGGLE_HOTKEY_ID as usize => {
            windows_lifecycle::toggle_main_window(hwnd);
            0
        }
        WM_TRAY_CALLBACK => {
            match windows_lifecycle::handle_tray_event(hwnd, lparam) {
                TrayAction::Toggle | TrayAction::Open => windows_lifecycle::show_main_window(hwnd),
                TrayAction::Quit => unsafe { DestroyWindow(hwnd) },
                TrayAction::None => {}
            }
            0
        }
        WM_SHOWWINDOW => {
            sync_noxy_animation_timers(hwnd);
            0
        }
        WM_APP_FOREGROUND_CHANGE => {
            update_foreground_application(hwnd, wparam as HWND);
            unsafe { layout_companion_controls(hwnd) };
            0
        }
        WM_SIZE => {
            unsafe { layout_companion_controls(hwnd) };
            0
        }
        WM_MOUSEMOVE => {
            if COMPANION_VIEW.load(Ordering::Relaxed) {
                let packed = lparam as u32;
                let x = (packed & 0xFFFF) as u16 as i32;
                let y = ((packed >> 16) & 0xFFFF) as u16 as i32;
                update_noxy_gaze(hwnd, x, y);
            }
            0
        }
        WM_TIMER => {
            handle_noxy_timer(hwnd, wparam);
            0
        }
        WM_COMMAND => {
            let control_id = (wparam & 0xFFFF) as u16;
            let notification = ((wparam >> 16) & 0xFFFF) as u16;
            if notification == 0 && control_id == GEMINI_VALIDATE_BUTTON_ID {
                unsafe { begin_gemini_validation(hwnd) };
                0
            } else if notification == 0 && control_id == GEMINI_REMOVE_BUTTON_ID {
                remove_gemini_key(hwnd);
                0
            } else if notification == 0 && control_id == CHAT_SEND_ID {
                send_noxy_message(hwnd);
                0
            } else if notification == 0 && control_id == CHAT_CLEAR_ID {
                clear_noxy_conversation(hwnd);
                0
            } else if notification == 0 && control_id == GAME_ADD_BUTTON_ID {
                add_current_foreground_game(hwnd);
                0
            } else if notification == 0 && control_id == GAME_REMOVE_BUTTON_ID {
                remove_current_foreground_game(hwnd);
                0
            } else if notification == 0 && control_id == STARTUP_TOGGLE_ID {
                let checkbox = unsafe { GetDlgItem(hwnd, STARTUP_TOGGLE_ID as i32) };
                let checked = !checkbox.is_null()
                    && unsafe { SendMessageW(checkbox, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
                set_launch_on_startup(hwnd, checked);
                0
            } else if control_id == CHAT_INPUT_ID && notification == 0x0100 {
                set_noxy_mood(hwnd, NoxyMood::Focused);
                0
            } else if control_id == CHAT_INPUT_ID && notification == 0x0200 {
                set_noxy_mood(hwnd, NoxyMood::Idle);
                0
            } else {
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_APP_GEMINI_VALIDATION => {
            unsafe {
                EnableWindow(GetDlgItem(hwnd, GEMINI_VALIDATE_BUTTON_ID as i32), 1);
                EnableWindow(GetDlgItem(hwnd, GEMINI_REMOVE_BUTTON_ID as i32), 1);
                layout_companion_controls(hwnd);
                refresh_chat_control(hwnd);
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            if COMPANION_READY.load(Ordering::Relaxed) && current_chat_log().is_empty() {
                set_chat_log("Noxy: Hey. I'm here. No agenda, no pressure — what's on your mind?");
                unsafe { refresh_chat_control(hwnd) };
                set_noxy_mood(hwnd, NoxyMood::Speaking);
            }
            0
        }
        WM_APP_NOXY_DELTA => {
            NOXY_DELTA_POSTED.store(false, Ordering::Release);
            unsafe {
                refresh_chat_control(hwnd);
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_APP_NOXY_REPLY => {
            NOXY_DELTA_POSTED.store(false, Ordering::Release);
            NOXY_BUSY.store(false, Ordering::Relaxed);
            unsafe {
                EnableWindow(GetDlgItem(hwnd, CHAT_SEND_ID as i32), 1);
                if COMPANION_READY.load(Ordering::Relaxed) {
                    EnableWindow(GetDlgItem(hwnd, GEMINI_REMOVE_BUTTON_ID as i32), 1);
                }
                layout_companion_controls(hwnd);
                refresh_chat_control(hwnd);
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            set_noxy_mood(hwnd, if wparam == 1 { NoxyMood::Concerned } else { NoxyMood::Speaking });
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            if COMPANION_VIEW.load(Ordering::Relaxed) {
                unsafe { paint_noxy_dashboard(hwnd) };
            } else if PREFERENCES_VIEW.load(Ordering::Relaxed) {
                unsafe { paint_preferences_dashboard(hwnd) };
            } else if GAMING_VIEW.load(Ordering::Relaxed) {
                unsafe { paint_gaming_dashboard(hwnd) };
            } else {
                unsafe { paint_dashboard(hwnd) };
            }
            0
        }
        WM_LBUTTONUP => {
            let packed = lparam as u32;
            let x = (packed & 0xFFFF) as u16 as i16 as i32;
            let y = ((packed >> 16) & 0xFFFF) as u16 as i16 as i32;
            if (18..=206).contains(&x) && (116..=154).contains(&y) {
                COMPANION_VIEW.store(false, Ordering::Relaxed);
                PREFERENCES_VIEW.store(false, Ordering::Relaxed);
                GAMING_VIEW.store(false, Ordering::Relaxed);
                unsafe {
                    layout_companion_controls(hwnd);
                    sync_noxy_animation_timers(hwnd);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            } else if (18..=206).contains(&x) && (164..=202).contains(&y) {
                COMPANION_VIEW.store(false, Ordering::Relaxed);
                PREFERENCES_VIEW.store(false, Ordering::Relaxed);
                GAMING_VIEW.store(true, Ordering::Relaxed);
                unsafe {
                    layout_companion_controls(hwnd);
                    sync_noxy_animation_timers(hwnd);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            } else if (18..=206).contains(&x) && (212..=250).contains(&y) {
                COMPANION_VIEW.store(true, Ordering::Relaxed);
                PREFERENCES_VIEW.store(false, Ordering::Relaxed);
                GAMING_VIEW.store(false, Ordering::Relaxed);
                unsafe {
                    layout_companion_controls(hwnd);
                    sync_noxy_animation_timers(hwnd);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            } else if (18..=206).contains(&x) && (308..=346).contains(&y) {
                COMPANION_VIEW.store(false, Ordering::Relaxed);
                PREFERENCES_VIEW.store(true, Ordering::Relaxed);
                GAMING_VIEW.store(false, Ordering::Relaxed);
                unsafe {
                    layout_companion_controls(hwnd);
                    sync_noxy_animation_timers(hwnd);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            } else if !COMPANION_VIEW.load(Ordering::Relaxed)
                && !PREFERENCES_VIEW.load(Ordering::Relaxed)
                && !GAMING_VIEW.load(Ordering::Relaxed)
                && point_in_game_button(x, y)
            {
                toggle_game_mode(hwnd);
                unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
                0
            } else {
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_DESTROY => {
            unsafe {
                windows_lifecycle::remove_tray_icon(hwnd);
                windows_lifecycle::unregister_global_hotkey(hwnd);
                windows_foreground::stop_monitor();
                FOREGROUND_MONITOR_READY.store(false, Ordering::Relaxed);
                TRAY_ICON_READY.store(false, Ordering::Relaxed);
                GLOBAL_HOTKEY_READY.store(false, Ordering::Relaxed);
                KillTimer(hwnd, TIMER_EYE_BLINK);
                KillTimer(hwnd, TIMER_EYE_ANIMATION);
                KillTimer(hwnd, TIMER_MOOD_RESET);
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}\n\nunsafe fn create_companion_controls(
    hwnd: HWND,
    instance: windows_sys::Win32::Foundation::HINSTANCE,
) {
    let edit_class = wide("EDIT");
    let button_class = wide("BUTTON");
    let empty = wide("");

    unsafe {
        CreateWindowExW(
            0,
            edit_class.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_BORDER | WS_TABSTOP | 0x20 | 0x80,
            0,
            0,
            10,
            10,
            hwnd,
            GEMINI_KEY_EDIT_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            wide("VALIDATE & SAVE").as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            10,
            10,
            hwnd,
            GEMINI_VALIDATE_BUTTON_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            wide("REMOVE KEY").as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            10,
            10,
            hwnd,
            GEMINI_REMOVE_BUTTON_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            edit_class.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_BORDER | 0x0004 | 0x0040 | 0x0800 | 0x00200000,
            0,
            0,
            10,
            10,
            hwnd,
            CHAT_HISTORY_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            edit_class.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_BORDER | WS_TABSTOP | 0x0080,
            0,
            0,
            10,
            10,
            hwnd,
            CHAT_INPUT_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            wide("SEND").as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            10,
            10,
            hwnd,
            CHAT_SEND_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            wide("ADD CURRENT APP").as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            10,
            10,
            hwnd,
            GAME_ADD_BUTTON_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            wide("REMOVE PROFILE").as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            10,
            10,
            hwnd,
            GAME_REMOVE_BUTTON_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            wide("CLEAR").as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            10,
            10,
            hwnd,
            CHAT_CLEAR_ID as usize as _,
            instance,
            ptr::null(),
        );
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            wide("Launch Noxium when I sign in").as_ptr(),
            WS_CHILD | WS_TABSTOP | 0x0003,
            0,
            0,
            10,
            10,
            hwnd,
            STARTUP_TOGGLE_ID as usize as _,
            instance,
            ptr::null(),
        );
    }
    unsafe { layout_companion_controls(hwnd) };
}

unsafe fn show_child(hwnd: HWND, id: u16, visible: bool) {
    let control = unsafe { GetDlgItem(hwnd, id as i32) };
    if !control.is_null() {
        unsafe { ShowWindow(control, if visible { SW_SHOW } else { SW_HIDE }) };
    }
}

unsafe fn layout_companion_controls(hwnd: HWND) {
    let mut client: RECT = unsafe { mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    let width = client.right - client.left;
    let content_left = 264;
    let content_right = width - 40;
    let companion_view = COMPANION_VIEW.load(Ordering::Relaxed);
    let preferences_view = PREFERENCES_VIEW.load(Ordering::Relaxed);
    let gaming_view = GAMING_VIEW.load(Ordering::Relaxed);
    let connected = COMPANION_READY.load(Ordering::Relaxed);
    let ids = [
        GEMINI_KEY_EDIT_ID,
        GEMINI_VALIDATE_BUTTON_ID,
        GEMINI_REMOVE_BUTTON_ID,
        CHAT_HISTORY_ID,
        CHAT_INPUT_ID,
        CHAT_SEND_ID,
        CHAT_CLEAR_ID,
        STARTUP_TOGGLE_ID,
        GAME_ADD_BUTTON_ID,
        GAME_REMOVE_BUTTON_ID,
    ];

    for id in ids {
        let visible = if preferences_view {
            id == STARTUP_TOGGLE_ID
        } else if gaming_view {
            matches!(id, GAME_ADD_BUTTON_ID | GAME_REMOVE_BUTTON_ID)
        } else if companion_view && connected {
            matches!(
                id,
                GEMINI_REMOVE_BUTTON_ID
                    | CHAT_HISTORY_ID
                    | CHAT_INPUT_ID
                    | CHAT_SEND_ID
                    | CHAT_CLEAR_ID
            )
        } else if companion_view {
            matches!(id, GEMINI_KEY_EDIT_ID | GEMINI_VALIDATE_BUTTON_ID)
        } else {
            false
        };
        unsafe { show_child(hwnd, id, visible) };
    }

    if gaming_view {
        let add = unsafe { GetDlgItem(hwnd, GAME_ADD_BUTTON_ID as i32) };
        let remove = unsafe { GetDlgItem(hwnd, GAME_REMOVE_BUTTON_ID as i32) };
        let current = current_foreground_application();
        let has_current = current
            .as_ref()
            .is_some_and(|process| process.process_id != std::process::id());
        let current_is_profile = current
            .as_ref()
            .and_then(ForegroundProcess::executable_name)
            .is_some_and(|name| is_known_game(name));
        if !add.is_null() {
            unsafe {
                MoveWindow(add, content_left + 28, 430, 190, 38, 1);
                EnableWindow(add, if has_current { 1 } else { 0 });
            }
        }
        if !remove.is_null() {
            unsafe {
                MoveWindow(remove, content_left + 232, 430, 190, 38, 1);
                EnableWindow(remove, if current_is_profile { 1 } else { 0 });
            }
        }
        return;
    }

    if preferences_view {
        let checkbox = unsafe { GetDlgItem(hwnd, STARTUP_TOGGLE_ID as i32) };
        let launch_on_startup = APP_CONFIG
            .get()
            .and_then(|config| config.lock().ok().map(|config| config.launch_on_startup))
            .unwrap_or(false);
        if !checkbox.is_null() {
            unsafe {
                MoveWindow(checkbox, content_left + 28, 224, 360, 34, 1);
                SendMessageW(
                    checkbox,
                    BM_SETCHECK,
                    if launch_on_startup { BST_CHECKED } else { 0 },
                    0,
                );
            }
        }
        return;
    }

    if !companion_view {
        return;
    }

    if connected {
        let log = unsafe { GetDlgItem(hwnd, CHAT_HISTORY_ID as i32) };
        let input = unsafe { GetDlgItem(hwnd, CHAT_INPUT_ID as i32) };
        let send = unsafe { GetDlgItem(hwnd, CHAT_SEND_ID as i32) };
        let clear = unsafe { GetDlgItem(hwnd, CHAT_CLEAR_ID as i32) };
        let remove = unsafe { GetDlgItem(hwnd, GEMINI_REMOVE_BUTTON_ID as i32) };
        if !log.is_null() {
            unsafe {
                MoveWindow(log, content_left + 28, 452, content_right - content_left - 56, 220, 1)
            };
        }
        if !input.is_null() {
            unsafe {
                MoveWindow(input, content_left + 28, 688, content_right - content_left - 210, 38, 1)
            };
        }
        if !send.is_null() {
            unsafe { MoveWindow(send, content_right - 164, 688, 92, 38, 1) };
        }
        if !clear.is_null() {
            unsafe { MoveWindow(clear, content_right - 64, 402, 52, 28, 1) };
        }
        if !remove.is_null() {
            unsafe { MoveWindow(remove, content_right - 140, 152, 116, 28, 1) };
        }
    } else {
        let key = unsafe { GetDlgItem(hwnd, GEMINI_KEY_EDIT_ID as i32) };
        let validate = unsafe { GetDlgItem(hwnd, GEMINI_VALIDATE_BUTTON_ID as i32) };
        if !key.is_null() {
            unsafe { MoveWindow(key, content_left + 190, 642, 440, 38, 1) };
        }
        if !validate.is_null() {
            unsafe { MoveWindow(validate, content_left + 642, 642, 170, 38, 1) };
        }
    }
}\n\nunsafe fn begin_gemini_validation(hwnd: HWND) {
    let edit = unsafe { GetDlgItem(hwnd, GEMINI_KEY_EDIT_ID as i32) };
    if edit.is_null() {
        set_status_and_redraw(hwnd, "GEMINI INPUT CONTROL UNAVAILABLE");
        return;
    }

    let length = unsafe { GetWindowTextLengthW(edit) };
    if length <= 0 {
        set_status_and_redraw(hwnd, "PASTE YOUR GOOGLE AI STUDIO API KEY FIRST");
        return;
    }

    let mut buffer = vec![0u16; length as usize + 1];
    let copied = unsafe { GetWindowTextW(edit, buffer.as_mut_ptr(), buffer.len() as i32) };
    if copied <= 0 {
        buffer.fill(0);
        set_status_and_redraw(hwnd, "COULD NOT READ THE API KEY FIELD");
        return;
    }

    let key = Zeroizing::new(String::from_utf16_lossy(&buffer[..copied as usize]));
    buffer.fill(0);
    if key.trim().is_empty() {
        set_status_and_redraw(hwnd, "PASTE YOUR GOOGLE AI STUDIO API KEY FIRST");
        return;
    }

    if let Err(error) = WindowsCredentialStore.store_gemini_key(&key) {
        set_status_and_redraw(hwnd, &format!("WINDOWS CREDENTIAL MANAGER ERROR: {error}"));
        return;
    }

    let key_for_client = Zeroizing::new(key.to_string());
    set_status_and_redraw(hwnd, "KEY SAVED LOCALLY / CHECKING GOOGLE ACCESS...");
    unsafe { SetWindowTextW(edit, wide("").as_ptr()) };

    let window_handle = hwnd as isize;
    unsafe {
        EnableWindow(GetDlgItem(hwnd, GEMINI_VALIDATE_BUTTON_ID as i32), 0);
        EnableWindow(GetDlgItem(hwnd, GEMINI_REMOVE_BUTTON_ID as i32), 0);
    }

    let worker =
        thread::Builder::new().name("noxium-gemini-validation".to_owned()).spawn(move || {
            let result = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => Some(runtime.block_on(async move {
                    let client = GeminiClient::new(key_for_client.to_string())?;
                    client.validate_api_key().await
                })),
                Err(_) => None,
            };

            let message = match result {
                None => {
                    COMPANION_READY.store(false, Ordering::Relaxed);
                    "VALIDATION WORKER COULD NOT START / KEY RETAINED"
                }
                Some(Ok(())) => {
                    COMPANION_READY.store(true, Ordering::Relaxed);
                    "NOXY IS CONNECTED / READY WHEN YOU ARE"
                }
                Some(Err(GeminiError::Provider { status: 401, .. }))
                | Some(Err(GeminiError::InvalidApiKey))
                | Some(Err(GeminiError::MissingApiKey)) => {
                    COMPANION_READY.store(false, Ordering::Relaxed);
                    let _ = WindowsCredentialStore.delete_gemini_key();
                    "GEMINI REJECTED THE KEY / REMOVED FROM CREDENTIAL MANAGER"
                }
                Some(Err(GeminiError::Provider { status: 403, .. })) => {
                    COMPANION_READY.store(false, Ordering::Relaxed);
                    "GEMINI ACCESS RESTRICTED / KEY RETAINED FOR SETTINGS REVIEW"
                }
                Some(Err(_)) => {
                    COMPANION_READY.store(false, Ordering::Relaxed);
                    "GEMINI COULD NOT BE VERIFIED / KEY RETAINED FOR RETRY"
                }
            };

            set_status(message);
            let window = window_handle as HWND;
            unsafe {
                PostMessageW(window, WM_APP_GEMINI_VALIDATION, 0, 0);
            }
        });

    if worker.is_err() {
        unsafe {
            EnableWindow(GetDlgItem(hwnd, GEMINI_VALIDATE_BUTTON_ID as i32), 1);
            EnableWindow(GetDlgItem(hwnd, GEMINI_REMOVE_BUTTON_ID as i32), 1);
            InvalidateRect(hwnd, ptr::null(), 0);
        }
        set_status_and_redraw(hwnd, "VALIDATION WORKER COULD NOT START / KEY RETAINED");
    }
}

fn set_status_and_redraw(hwnd: HWND, message: &str) {
    set_status(message);
    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

fn remove_gemini_key(hwnd: HWND) {
    let message = match WindowsCredentialStore.delete_gemini_key() {
        Ok(()) => "GEMINI KEY REMOVED FROM WINDOWS CREDENTIAL MANAGER",
        Err(_) => "COULD NOT REMOVE GEMINI KEY",
    };
    COMPANION_READY.store(false, Ordering::Relaxed);
    NOXY_BUSY.store(false, Ordering::Relaxed);
    if let Some(session) = NOXY_SESSION.get()
        && let Ok(mut session) = session.lock()
    {
        *session = None;
    }
    set_chat_log("");
    set_status_and_redraw(hwnd, message);
    unsafe { layout_companion_controls(hwnd) };

    let edit = unsafe { GetDlgItem(hwnd, GEMINI_KEY_EDIT_ID as i32) };
    if !edit.is_null() {
        unsafe { SetWindowTextW(edit, wide("").as_ptr()) };
    }
    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

fn noxy_chat_log() -> &'static Mutex<String> {
    CHAT_LOG.get().expect("Noxy chat log is initialized before the window opens")
}

fn current_chat_log() -> String {
    noxy_chat_log().lock().map(|value| value.clone()).unwrap_or_default()
}

fn set_chat_log(value: &str) {
    if let Ok(mut log) = noxy_chat_log().lock() {
        *log = value.to_owned();
    }
}

unsafe fn refresh_chat_control(hwnd: HWND) {
    let control = unsafe { GetDlgItem(hwnd, CHAT_HISTORY_ID as i32) };
    if !control.is_null() {
        unsafe { SetWindowTextW(control, wide(&current_chat_log()).as_ptr()) };
    }
}

fn trim_chat_log(log: &mut String) {
    const MAX_CHAT_BYTES: usize = 48 * 1024;
    if log.len() > MAX_CHAT_BYTES {
        let mut cut = log.len() - 40 * 1024;
        while !log.is_char_boundary(cut) {
            cut += 1;
        }
        log.replace_range(..cut, "Earlier conversation hidden to keep Noxy light.\r\n\r\n");
    }
}

fn append_pending_message(prompt: &str) {
    if let Ok(mut log) = noxy_chat_log().lock() {
        if !log.is_empty() {
            log.push_str("\r\n");
        }
        log.push_str("You: ");
        log.push_str(prompt.trim());
        log.push_str("\r\n\r\nNoxy: ");
        log.push_str(PENDING_REPLY);
        log.push_str("\r\n\r\n");
        trim_chat_log(&mut log);
    }
}

fn finish_pending_message(reply: &str) {
    if let Ok(mut log) = noxy_chat_log().lock() {
        if let Some(index) = log.rfind(PENDING_REPLY) {
            log.replace_range(index..index + PENDING_REPLY.len(), reply);
        } else {
            log.push_str("\r\nNoxy: ");
            log.push_str(reply);
            log.push_str("\r\n");
        }
        trim_chat_log(&mut log);
    }
}

fn append_noxy_delta(delta: &str) {
    if delta.is_empty() {
        return;
    }
    if let Ok(mut log) = noxy_chat_log().lock() {
        if let Some(index) = log.rfind(PENDING_REPLY) {
            log.replace_range(index..index + PENDING_REPLY.len(), "");
        }
        log.push_str(delta);
        trim_chat_log(&mut log);
    }
}

fn finish_streamed_noxy_reply() {
    if let Ok(mut log) = noxy_chat_log().lock() {
        log.push_str("\\r\\n\\r\\n");
        trim_chat_log(&mut log);
    }
}

fn notify_noxy_delta(hwnd: HWND) {
    if !NOXY_DELTA_POSTED.swap(true, Ordering::AcqRel) {
        unsafe { PostMessageW(hwnd, WM_APP_NOXY_DELTA, 0, 0) };
    }
}

fn connect_and_talk_to_noxy<F>(prompt: &str, mut on_delta: F) -> Result<String, NoxyFailure>
where
    F: FnMut(&str),
{
    let api_key = WindowsCredentialStore
        .read_gemini_key()
        .map_err(|_| NoxyFailure::MissingKey)?
        .ok_or(NoxyFailure::MissingKey)?;
    let client = GeminiClient::new(api_key).map_err(|_| NoxyFailure::InvalidKey)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| NoxyFailure::Connection)?;

    let session_lock = NOXY_SESSION.get().ok_or(NoxyFailure::Connection)?;
    let mut session = session_lock.lock().map_err(|_| NoxyFailure::Connection)?;
    if session.is_none() {
        *session = Some(
            client
                .new_session(Some(NOXY_SYSTEM_INSTRUCTION))
                .map_err(|_| NoxyFailure::Connection)?,
        );
    }
    let session = session.as_mut().ok_or(NoxyFailure::Connection)?;
    runtime
        .block_on(client.send_streaming(session, prompt, |delta| on_delta(delta)))
        .map(|reply| reply.text)
        .map_err(|error| {
        match error {
            GeminiError::Provider { status: 401, .. }
            | GeminiError::InvalidApiKey
            | GeminiError::MissingApiKey => NoxyFailure::InvalidKey,
            _ => NoxyFailure::Connection,
        }
    })
}

fn send_noxy_message(hwnd: HWND) {
    if !COMPANION_READY.load(Ordering::Relaxed) {
        set_status_and_redraw(hwnd, "LET'S CONNECT NOXY FIRST");
        return;
    }
    if NOXY_BUSY.swap(true, Ordering::Relaxed) {
        return;
    }

    let input = unsafe { GetDlgItem(hwnd, CHAT_INPUT_ID as i32) };
    if input.is_null() {
        NOXY_BUSY.store(false, Ordering::Relaxed);
        return;
    }
    let length = unsafe { GetWindowTextLengthW(input) };
    if length <= 0 {
        NOXY_BUSY.store(false, Ordering::Relaxed);
        return;
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let copied = unsafe { GetWindowTextW(input, buffer.as_mut_ptr(), buffer.len() as i32) };
    if copied <= 0 {
        buffer.fill(0);
        NOXY_BUSY.store(false, Ordering::Relaxed);
        return;
    }
    let prompt = String::from_utf16_lossy(&buffer[..copied as usize]);
    buffer.fill(0);
    if prompt.trim().is_empty() {
        NOXY_BUSY.store(false, Ordering::Relaxed);
        return;
    }

    append_pending_message(&prompt);
    unsafe {
        SetWindowTextW(input, wide("").as_ptr());
        EnableWindow(GetDlgItem(hwnd, CHAT_SEND_ID as i32), 0);
        EnableWindow(GetDlgItem(hwnd, GEMINI_REMOVE_BUTTON_ID as i32), 0);
        refresh_chat_control(hwnd);
    }
    set_status_and_redraw(hwnd, "NOXY IS THINKING...");
    set_noxy_mood(hwnd, NoxyMood::Thinking);

    let window_handle = hwnd as isize;
    let worker = thread::Builder::new()
        .name("noxium-noxy-conversation".to_owned())
        .spawn(move || {
            let window = window_handle as HWND;
            let result = connect_and_talk_to_noxy(&prompt, |delta| {
                append_noxy_delta(delta);
                notify_noxy_delta(window);
            });
            let had_error = result.is_err();
            let response = match result {
                Ok(_reply) => {
                    set_status("NOXY IS HERE");
                    finish_streamed_noxy_reply();
                    String::new()
                }
                Err(NoxyFailure::MissingKey) => {
                    COMPANION_READY.store(false, Ordering::Relaxed);
                    set_status("NOXY NEEDS A CONNECTION");
                    "I can't find our saved connection right now. Let's reconnect when you're ready.".to_owned()
                }
                Err(NoxyFailure::InvalidKey) => {
                    let _ = WindowsCredentialStore.delete_gemini_key();
                    COMPANION_READY.store(false, Ordering::Relaxed);
                    set_status("NOXY'S CONNECTION NEEDS A RESET");
                    "Looks like my connection key stopped working. Let's set it up again together.".to_owned()
                }
                Err(NoxyFailure::Connection) => {
                    set_status("NOXY LOST THE SIGNAL FOR A MOMENT");
                    "Hmm, I lost my train of thought for a second. Could you send that again?".to_owned()
                }
            };
            finish_pending_message(&response);
            NOXY_BUSY.store(false, Ordering::Relaxed);
            unsafe {
                PostMessageW(window, WM_APP_NOXY_REPLY, if had_error { 1 } else { 0 }, 0);
            }
        });

    if worker.is_err() {
        NOXY_BUSY.store(false, Ordering::Relaxed);
        finish_pending_message(
            "I couldn't start my connection just now. Try me again in a moment.",
        );
        unsafe {
            EnableWindow(GetDlgItem(hwnd, CHAT_SEND_ID as i32), 1);
            if COMPANION_READY.load(Ordering::Relaxed) {
                EnableWindow(GetDlgItem(hwnd, GEMINI_REMOVE_BUTTON_ID as i32), 1);
            }
            refresh_chat_control(hwnd);
        }
        set_noxy_mood(hwnd, NoxyMood::Concerned);
    }
}

fn clear_noxy_conversation(hwnd: HWND) {
    if NOXY_BUSY.load(Ordering::Relaxed) {
        return;
    }
    if let Some(session) = NOXY_SESSION.get()
        && let Ok(mut session) = session.lock()
    {
        *session = None;
    }
    set_chat_log("Noxy: Fresh page. I'm here with you. What's on your mind?");
    unsafe { refresh_chat_control(hwnd) };
    set_noxy_mood(hwnd, NoxyMood::Speaking);
    set_status_and_redraw(hwnd, "A FRESH CONVERSATION WITH NOXY");
}

fn set_noxy_mood(hwnd: HWND, mood: NoxyMood) {
    if let Some(eyes) = NOXY_EYES.get()
        && let Ok(mut eyes) = eyes.lock()
    {
        eyes.mood = mood;
        match mood {
            NoxyMood::Thinking => {
                eyes.target_y = -7;
            }
            NoxyMood::Speaking => {
                eyes.target_y = 1;
            }
            NoxyMood::Focused => {
                eyes.target_y = 4;
            }
            NoxyMood::Concerned => {
                eyes.target_x = -5;
                eyes.target_y = 2;
            }
            NoxyMood::Idle => {
                eyes.target_x = 0;
                eyes.target_y = 0;
            }
        }
    }
    sync_noxy_animation_timers(hwnd);
    let active = unsafe { IsWindowVisible(hwnd) } != 0
        && COMPANION_VIEW.load(Ordering::Relaxed)
        && !(GAME_FOREGROUND.load(Ordering::Relaxed)
            && APP_CONFIG
                .get()
                .and_then(|config| {
                    config.lock().ok().map(|config| config.gaming.pause_nonessential_surfaces)
                })
                .unwrap_or(false));
    if active {
        unsafe {
            match mood {
                NoxyMood::Speaking => {
                    SetTimer(hwnd, TIMER_MOOD_RESET, 1_600, None);
                }
                NoxyMood::Concerned => {
                    SetTimer(hwnd, TIMER_MOOD_RESET, 2_600, None);
                }
                NoxyMood::Idle | NoxyMood::Focused | NoxyMood::Thinking => {
                    KillTimer(hwnd, TIMER_MOOD_RESET);
                }
            }
            SetTimer(hwnd, TIMER_EYE_ANIMATION, 32, None);
            InvalidateRect(hwnd, ptr::null(), 0);
        }
    }
}

fn update_noxy_gaze(hwnd: HWND, x: i32, y: i32) {
    if unsafe { IsWindowVisible(hwnd) } == 0
        || !COMPANION_VIEW.load(Ordering::Relaxed)
        || (GAME_FOREGROUND.load(Ordering::Relaxed)
            && APP_CONFIG
                .get()
                .and_then(|config| {
                    config.lock().ok().map(|config| config.gaming.pause_nonessential_surfaces)
                })
                .unwrap_or(false))
    {
        return;
    }
    if let Some(eyes) = NOXY_EYES.get()
        && let Ok(mut eyes) = eyes.lock()
        && !matches!(eyes.mood, NoxyMood::Thinking)
    {
        eyes.target_x = ((x - 944) / 24).clamp(-12, 12);
        eyes.target_y = ((y - 235) / 24).clamp(-7, 7);
    }
    unsafe { SetTimer(hwnd, TIMER_EYE_ANIMATION, 32, None) };
}

fn handle_noxy_timer(hwnd: HWND, timer_id: usize) {
    if unsafe { IsWindowVisible(hwnd) } == 0
        || !COMPANION_VIEW.load(Ordering::Relaxed)
        || (GAME_FOREGROUND.load(Ordering::Relaxed)
            && APP_CONFIG
                .get()
                .and_then(|config| {
                    config.lock().ok().map(|config| config.gaming.pause_nonessential_surfaces)
                })
                .unwrap_or(false))
    {
        sync_noxy_animation_timers(hwnd);
        return;
    }
    match timer_id {
        TIMER_EYE_BLINK => {
            if let Some(eyes) = NOXY_EYES.get()
                && let Ok(mut eyes) = eyes.lock()
            {
                eyes.blink_step = 1;
            }
            unsafe { SetTimer(hwnd, TIMER_EYE_ANIMATION, 32, None) };
        }
        TIMER_EYE_ANIMATION => {
            let mut keep_animating = false;
            if let Some(eyes) = NOXY_EYES.get()
                && let Ok(mut eyes) = eyes.lock()
            {
                eyes.pupil_x += (eyes.target_x - eyes.pupil_x) / 2;
                eyes.pupil_y += (eyes.target_y - eyes.pupil_y) / 2;
                if (eyes.target_x - eyes.pupil_x).abs() > 1 {
                    keep_animating = true;
                } else {
                    eyes.pupil_x = eyes.target_x;
                }
                if (eyes.target_y - eyes.pupil_y).abs() > 1 {
                    keep_animating = true;
                } else {
                    eyes.pupil_y = eyes.target_y;
                }
                if eyes.blink_step > 0 {
                    eyes.blink_step += 1;
                    if eyes.blink_step > 8 {
                        eyes.blink_step = 0;
                    } else {
                        keep_animating = true;
                    }
                }
            }
            if !keep_animating {
                unsafe { KillTimer(hwnd, TIMER_EYE_ANIMATION) };
            }
            unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
        }
        TIMER_MOOD_RESET => {
            unsafe { KillTimer(hwnd, TIMER_MOOD_RESET) };
            if let Some(eyes) = NOXY_EYES.get()
                && let Ok(mut eyes) = eyes.lock()
            {
                eyes.mood = NoxyMood::Idle;
                eyes.target_x = 0;
                eyes.target_y = 0;
            }
            unsafe {
                SetTimer(hwnd, TIMER_EYE_ANIMATION, 32, None);
                InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        _ => {}
    }
}

unsafe fn draw_noxy_eye(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    center_x: i32,
    center_y: i32,
    pupil_x: i32,
    pupil_y: i32,
    blink_amount: i32,
    background: u32,
) {
    let white = unsafe { CreateSolidBrush(color(244, 242, 247)) };
    let outline = unsafe { CreatePen(PS_SOLID, 2, color(115, 96, 121)) };
    let old_brush = unsafe { SelectObject(hdc, white) };
    let old_pen = unsafe { SelectObject(hdc, outline) };
    unsafe {
        Ellipse(hdc, center_x - 43, center_y - 29, center_x + 43, center_y + 29);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        DeleteObject(white);
        DeleteObject(outline);
    }

    let iris = unsafe { CreateSolidBrush(color(30, 20, 37)) };
    let iris_pen = unsafe { CreatePen(PS_SOLID, 2, color(255, 20, 94)) };
    let old_iris = unsafe { SelectObject(hdc, iris) };
    let old_iris_pen = unsafe { SelectObject(hdc, iris_pen) };
    let px = center_x + pupil_x;
    let py = center_y + pupil_y;
    unsafe {
        Ellipse(hdc, px - 18, py - 20, px + 18, py + 20);
        SelectObject(hdc, old_iris);
        SelectObject(hdc, old_iris_pen);
        DeleteObject(iris);
        DeleteObject(iris_pen);
    }

    let glint = unsafe { CreateSolidBrush(color(255, 255, 255)) };
    let old_glint = unsafe { SelectObject(hdc, glint) };
    unsafe {
        Ellipse(hdc, px - 8, py - 11, px - 1, py - 4);
        SelectObject(hdc, old_glint);
        DeleteObject(glint);
    }

    if blink_amount > 0 {
        let lid = unsafe { CreateSolidBrush(background) };
        let old_lid = unsafe { SelectObject(hdc, lid) };
        let cover_height = 56 * blink_amount / 100;
        unsafe {
            windows_sys::Win32::Graphics::Gdi::Rectangle(
                hdc,
                center_x - 45,
                center_y - 31,
                center_x + 45,
                center_y - 31 + cover_height,
            );
            SelectObject(hdc, old_lid);
            DeleteObject(lid);
        }
    }
}

unsafe fn draw_noxy_face(hdc: windows_sys::Win32::Graphics::Gdi::HDC, eyes: NoxyEyes) {
    let panel = RECT { left: 780, top: 145, right: 1110, bottom: 355 };
    round_panel(hdc, &panel, color(14, 13, 19), color(83, 33, 58));

    let blink_amount = if eyes.blink_step == 0 {
        0
    } else if eyes.blink_step <= 4 {
        i32::from(eyes.blink_step) * 25
    } else {
        i32::from(8 - eyes.blink_step) * 25
    };

    let brow_color = match eyes.mood {
        NoxyMood::Concerned => color(255, 132, 158),
        NoxyMood::Thinking => color(255, 20, 94),
        _ => color(207, 186, 207),
    };
    let brow = unsafe { CreatePen(PS_SOLID, 4, brow_color) };
    let old_brow = unsafe { SelectObject(hdc, brow) };
    unsafe {
        MoveToEx(hdc, 850, 185, ptr::null_mut());
        LineTo(hdc, 920, if eyes.mood == NoxyMood::Concerned { 177 } else { 181 });
        MoveToEx(
            hdc,
            970,
            if eyes.mood == NoxyMood::Concerned { 177 } else { 181 },
            ptr::null_mut(),
        );
        LineTo(hdc, 1040, 185);
        SelectObject(hdc, old_brow);
        DeleteObject(brow);
    }

    unsafe {
        draw_noxy_eye(hdc, 890, 235, eyes.pupil_x, eyes.pupil_y, blink_amount, color(14, 13, 19));
        draw_noxy_eye(hdc, 1000, 235, eyes.pupil_x, eyes.pupil_y, blink_amount, color(14, 13, 19));
    }

    let mood_label = match eyes.mood {
        NoxyMood::Idle => "JUST HANGING OUT",
        NoxyMood::Focused => "I'M LISTENING",
        NoxyMood::Thinking => "THINKING...",
        NoxyMood::Speaking => "TALKING WITH YOU",
        NoxyMood::Concerned => "OOPS. ONE SEC.",
    };
    draw_text(hdc, 865, 310, mood_label, 8, FW_BOLD, color(255, 20, 94));
}

unsafe fn paint_noxy_dashboard(hwnd: HWND) {
    let mut paint: PAINTSTRUCT = unsafe { mem::zeroed() };
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    if hdc.is_null() {
        return;
    }
    let mut client: RECT = unsafe { mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    let width = client.right - client.left;
    let height = client.bottom - client.top;
    let right = width - 40;

    fill_rect(hdc, &client, color(8, 8, 12));
    let sidebar = RECT { left: 0, top: 0, right: 224, bottom: height };
    fill_rect(hdc, &sidebar, color(12, 12, 16));
    draw_text(hdc, 30, 30, "NOXIUM", 24, FW_BOLD, color(245, 245, 248));
    draw_text(hdc, 31, 62, "DESKTOP / CONTROL", 9, FW_BOLD, color(255, 20, 94));
    draw_nav_item(hdc, 18, 116, "Overview", false);
    draw_nav_item(hdc, 18, 164, "Gaming", false);
    draw_nav_item(hdc, 18, 212, "Noxy", true);
    draw_nav_item(hdc, 18, 260, "Integrations", false);
    draw_nav_item(hdc, 18, 308, "Preferences", false);

    draw_text(hdc, 264, 40, "YOUR LITTLE CORNER OF THE DESKTOP.", 10, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, 264, 67, "Meet Noxy.", 32, FW_BOLD, color(245, 245, 248));
    draw_text(
        hdc,
        264,
        111,
        "No agenda. No productivity lecture. Just a conversation.",
        12,
        FW_NORMAL,
        color(154, 150, 164),
    );

    let hero = RECT { left: 264, top: 140, right, bottom: 365 };
    round_panel(hdc, &hero, color(18, 17, 24), color(48, 35, 51));
    draw_text(hdc, 300, 190, "A FRIENDLY FACE, ALWAYS AROUND.", 10, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, 300, 226, "Talk about anything.", 25, FW_BOLD, color(245, 245, 248));
    draw_text(
        hdc,
        300,
        266,
        "The serious stuff, the silly stuff, or absolutely nothing in particular.",
        11,
        FW_NORMAL,
        color(158, 154, 168),
    );
    draw_text(
        hdc,
        300,
        292,
        "Noxy is here to listen, react, wonder, and chat.",
        11,
        FW_NORMAL,
        color(158, 154, 168),
    );

    let eyes =
        NOXY_EYES.get().and_then(|state| state.lock().ok().map(|state| *state)).unwrap_or_default();
    unsafe { draw_noxy_face(hdc, eyes) };

    let chat_panel = RECT { left: 264, top: 388, right, bottom: height - 38 };
    round_panel(hdc, &chat_panel, color(15, 15, 21), color(42, 35, 46));
    draw_text(hdc, 292, 410, "THE CONVERSATION", 9, FW_BOLD, color(255, 20, 94));
    draw_text(
        hdc,
        292,
        430,
        if COMPANION_READY.load(Ordering::Relaxed) {
            "Say whatever's on your mind."
        } else {
            "Connect your Google AI Studio key and we'll say hello."
        },
        10,
        FW_NORMAL,
        color(145, 145, 158),
    );
    if !COMPANION_READY.load(Ordering::Relaxed) {
        draw_text(
            hdc,
            292,
            610,
            "YOUR KEY STAYS ON THIS DEVICE IN WINDOWS CREDENTIAL MANAGER.",
            8,
            FW_BOLD,
            color(121, 115, 133),
        );
    }
    draw_text(hdc, 292, height - 18, &current_status(), 8, FW_NORMAL, color(114, 110, 126));

    unsafe { EndPaint(hwnd, &paint) };
}

fn current_foreground_application() -> Option<ForegroundProcess> {
    FOREGROUND_APP
        .get()
        .and_then(|current| current.lock().ok().and_then(|current| current.clone()))
}

fn current_foreground_executable() -> Option<String> {
    current_foreground_application()
        .and_then(|process| process.executable_name().map(str::to_owned))
}

fn is_known_game(executable: &str) -> bool {
    APP_CONFIG
        .get()
        .and_then(|config| {
            config.lock().ok().map(|config| {
                config.gaming.known_games.iter().any(|profile| profile.matches(executable))
            })
        })
        .unwrap_or(false)
}

fn current_game_is_active() -> bool {
    GAME_FOREGROUND.load(Ordering::Relaxed)
}

fn update_foreground_application(hwnd: HWND, foreground_window: HWND) {
    let Some(process) = windows_foreground::inspect_window(foreground_window) else {
        ACTIVE_FOREGROUND_PID.store(0, Ordering::Relaxed);
        GAME_FOREGROUND.store(false, Ordering::Relaxed);
        sync_noxy_animation_timers(hwnd);
        return;
    };
    ACTIVE_FOREGROUND_PID.store(process.process_id, Ordering::Relaxed);

    // When Noxium itself becomes foreground, preserve the last external app so the user can
    // add that app to the allow-list from the Gaming page without racing focus changes.
    if process.process_id == std::process::id() {
        GAME_FOREGROUND.store(false, Ordering::Relaxed);
        sync_noxy_animation_timers(hwnd);
        return;
    }

    if let Some(foreground) = FOREGROUND_APP.get()
        && let Ok(mut foreground) = foreground.lock()
    {
        *foreground = Some(process.clone());
    }

    let executable = process.executable_name().unwrap_or("unknown.exe");
    let game_active = game_mode_enabled() && is_known_game(executable);
    GAME_FOREGROUND.store(game_active, Ordering::Relaxed);
    sync_noxy_animation_timers(hwnd);

    if game_active {
        set_status_and_redraw(hwnd, &format!("GAME PROFILE ACTIVE / {executable}"));
    } else {
        set_status_and_redraw(hwnd, &format!("FOREGROUND APPLICATION / {executable}"));
    }
}

fn refresh_game_detection(hwnd: HWND) {
    let active_pid = ACTIVE_FOREGROUND_PID.load(Ordering::Relaxed);
    let app = current_foreground_application();
    let active = app.as_ref().is_some_and(|process| {
        process.process_id == active_pid
            && active_pid != std::process::id()
            && process
                .executable_name()
                .is_some_and(|executable| game_mode_enabled() && is_known_game(executable))
    });
    GAME_FOREGROUND.store(active, Ordering::Relaxed);
    sync_noxy_animation_timers(hwnd);
}

fn add_current_foreground_game(hwnd: HWND) {
    let Some(process) = current_foreground_application() else {
        set_status_and_redraw(hwnd, "NO EXTERNAL APPLICATION IS AVAILABLE TO ADD");
        return;
    };
    if process.process_id == std::process::id() {
        set_status_and_redraw(hwnd, "SWITCH TO THE APPLICATION YOU WANT TO ADD FIRST");
        return;
    }
    let Some(executable) = process.executable_name().map(str::to_owned) else {
        set_status_and_redraw(hwnd, "COULD NOT READ THE APPLICATION EXECUTABLE NAME");
        return;
    };
    let (Some(config_lock), Some(path)) = (APP_CONFIG.get(), CONFIG_PATH.get()) else {
        set_status_and_redraw(hwnd, "GAME PROFILE STORAGE IS NOT READY");
        return;
    };
    let Ok(mut config) = config_lock.lock() else {
        set_status_and_redraw(hwnd, "GAME PROFILE STORAGE IS BUSY");
        return;
    };
    if config.gaming.known_games.iter().any(|profile| profile.matches(&executable)) {
        set_status_and_redraw(hwnd, &format!("ALREADY IN GAME PROFILES / {executable}"));
        return;
    }
    let Some(profile) = GameProfile::new(&executable) else {
        set_status_and_redraw(hwnd, "EXECUTABLE NAME IS NOT VALID");
        return;
    };
    config.gaming.known_games.push(profile);
    if let Err(error) = config.save_atomic(path) {
        config.gaming.known_games.pop();
        set_status_and_redraw(hwnd, &format!("COULD NOT SAVE GAME PROFILE / {error}"));
        return;
    }
    drop(config);
    refresh_game_detection(hwnd);
    unsafe { layout_companion_controls(hwnd) };
    set_status_and_redraw(hwnd, &format!("ADDED GAME PROFILE / {executable}"));
}

fn remove_current_foreground_game(hwnd: HWND) {
    let Some(executable) = current_foreground_executable() else {
        set_status_and_redraw(hwnd, "NO EXTERNAL APPLICATION IS AVAILABLE");
        return;
    };
    let (Some(config_lock), Some(path)) = (APP_CONFIG.get(), CONFIG_PATH.get()) else {
        set_status_and_redraw(hwnd, "GAME PROFILE STORAGE IS NOT READY");
        return;
    };
    let Ok(mut config) = config_lock.lock() else {
        set_status_and_redraw(hwnd, "GAME PROFILE STORAGE IS BUSY");
        return;
    };
    let Some(index) = config.gaming.known_games.iter().position(|profile| profile.matches(&executable)) else {
        set_status_and_redraw(hwnd, &format!("NO PROFILE FOUND / {executable}"));
        return;
    };
    let removed = config.gaming.known_games.remove(index);
    if let Err(error) = config.save_atomic(path) {
        config.gaming.known_games.insert(index, removed);
        set_status_and_redraw(hwnd, &format!("COULD NOT SAVE GAME PROFILE / {error}"));
        return;
    }
    drop(config);
    refresh_game_detection(hwnd);
    unsafe { layout_companion_controls(hwnd) };
    set_status_and_redraw(hwnd, &format!("REMOVED GAME PROFILE / {executable}"));
}

fn sync_noxy_animation_timers(hwnd: HWND) {
    let pause_for_game = GAME_FOREGROUND.load(Ordering::Relaxed)
        && APP_CONFIG
            .get()
            .and_then(|config| {
                config
                    .lock()
                    .ok()
                    .map(|config| config.gaming.pause_nonessential_surfaces)
            })
            .unwrap_or(false);
    let should_animate = unsafe { IsWindowVisible(hwnd) } != 0
        && COMPANION_VIEW.load(Ordering::Relaxed)
        && !pause_for_game;
    unsafe {
        if should_animate {
            SetTimer(hwnd, TIMER_EYE_BLINK, 4_300, None);
        } else {
            KillTimer(hwnd, TIMER_EYE_BLINK);
            KillTimer(hwnd, TIMER_EYE_ANIMATION);
            KillTimer(hwnd, TIMER_MOOD_RESET);
            if let Some(eyes) = NOXY_EYES.get()
                && let Ok(mut eyes) = eyes.lock()
            {
                eyes.mood = NoxyMood::Idle;
                eyes.target_x = 0;
                eyes.target_y = 0;
                eyes.blink_step = 0;
            }
        }
    }
}

unsafe fn paint_gaming_dashboard(hwnd: HWND) {
    let mut paint: PAINTSTRUCT = unsafe { mem::zeroed() };
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    if hdc.is_null() {
        return;
    }
    let mut client: RECT = unsafe { mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    let height = client.bottom - client.top;
    let right = client.right - 40;

    fill_rect(hdc, &client, color(8, 8, 12));
    fill_rect(
        hdc,
        &RECT { left: 0, top: 0, right: 224, bottom: height },
        color(12, 12, 16),
    );
    draw_text(hdc, 30, 30, "NOXIUM", 24, FW_BOLD, color(245, 245, 248));
    draw_text(hdc, 31, 62, "DESKTOP / CONTROL", 9, FW_BOLD, color(255, 20, 94));
    draw_nav_item(hdc, 18, 116, "Overview", false);
    draw_nav_item(hdc, 18, 164, "Gaming", true);
    draw_nav_item(hdc, 18, 212, "Noxy", false);
    draw_nav_item(hdc, 18, 260, "Integrations", false);
    draw_nav_item(hdc, 18, 308, "Preferences", false);

    draw_text(hdc, 264, 40, "FOREGROUND INTELLIGENCE", 10, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, 264, 67, "Gaming profiles", 32, FW_BOLD, color(245, 245, 248));
    draw_text(
        hdc,
        264,
        111,
        "Event-driven detection. Only saved executable names are matched.",
        12,
        FW_NORMAL,
        color(154, 150, 164),
    );

    let detection = RECT { left: 264, top: 148, right, bottom: 270 };
    round_panel(hdc, &detection, color(18, 17, 24), color(48, 35, 51));
    draw_text(hdc, 292, 178, "AUTOMATIC DETECTION", 9, FW_BOLD, color(255, 20, 94));
    draw_text(
        hdc,
        292,
        210,
        if !FOREGROUND_MONITOR_READY.load(Ordering::Relaxed) {
            "UNAVAILABLE"
        } else if game_mode_enabled() {
            "ENABLED"
        } else {
            "DISABLED"
        },
        19,
        FW_BOLD,
        if game_mode_enabled() && FOREGROUND_MONITOR_READY.load(Ordering::Relaxed) {
            color(255, 20, 94)
        } else {
            color(170, 165, 178)
        },
    );
    draw_text(
        hdc,
        292,
        244,
        if current_game_is_active() {
            "A SAVED GAME PROFILE IS CURRENTLY ACTIVE"
        } else {
            "No saved game profile is currently active"
        },
        10,
        FW_NORMAL,
        color(145, 145, 158),
    );

    let foreground = current_foreground_executable().unwrap_or_else(|| "Unknown".to_owned());
    let current = RECT { left: 264, top: 288, right, bottom: 402 };
    round_panel(hdc, &current, color(18, 17, 24), color(48, 35, 51));
    draw_text(hdc, 292, 316, "LAST EXTERNAL APPLICATION", 9, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, 292, 350, &foreground, 17, FW_BOLD, color(245, 245, 248));

    let add = RECT { left: 264, top: 420, right: 456, bottom: 464 };
    let remove = RECT { left: 470, top: 420, right: 662, bottom: 464 };
    round_panel(hdc, &add, color(34, 19, 29), color(94, 36, 60));
    round_panel(hdc, &remove, color(18, 17, 24), color(66, 54, 68));
    draw_text(hdc, 282, 435, "ADD CURRENT APP", 9, FW_BOLD, color(255, 225, 234));
    draw_text(hdc, 487, 435, "REMOVE PROFILE", 9, FW_BOLD, color(195, 188, 202));

    let profiles = APP_CONFIG
        .get()
        .and_then(|config| config.lock().ok().map(|config| config.gaming.known_games.clone()))
        .unwrap_or_default();
    draw_text(
        hdc,
        264,
        510,
        &format!("SAVED GAME EXECUTABLES / {}", profiles.len()),
        9,
        FW_BOLD,
        color(255, 20, 94),
    );
    for (index, profile) in profiles.iter().take(7).enumerate() {
        draw_text(
            hdc,
            292,
            540 + index as i32 * 24,
            &profile.executable,
            10,
            FW_NORMAL,
            color(165, 160, 174),
        );
    }

    draw_text(hdc, 264, height - 24, &current_status(), 8, FW_NORMAL, color(114, 110, 126));
    unsafe { EndPaint(hwnd, &paint) };
}

unsafe fn paint_preferences_dashboard(hwnd: HWND) {
    let mut paint: PAINTSTRUCT = unsafe { mem::zeroed() };
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    if hdc.is_null() {
        return;
    }
    let mut client: RECT = unsafe { mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    let height = client.bottom - client.top;
    let right = client.right - 40;

    fill_rect(hdc, &client, color(8, 8, 12));
    fill_rect(
        hdc,
        &RECT { left: 0, top: 0, right: 224, bottom: height },
        color(12, 12, 16),
    );
    draw_text(hdc, 30, 30, "NOXIUM", 24, FW_BOLD, color(245, 245, 248));
    draw_text(hdc, 31, 62, "DESKTOP / CONTROL", 9, FW_BOLD, color(255, 20, 94));
    draw_nav_item(hdc, 18, 116, "Overview", false);
    draw_nav_item(hdc, 18, 164, "Gaming", false);
    draw_nav_item(hdc, 18, 212, "Noxy", false);
    draw_nav_item(hdc, 18, 260, "Integrations", false);
    draw_nav_item(hdc, 18, 308, "Preferences", true);

    draw_text(hdc, 264, 40, "APP BEHAVIOUR", 10, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, 264, 67, "Preferences", 32, FW_BOLD, color(245, 245, 248));
    draw_text(
        hdc,
        264,
        111,
        "Choose how Noxium starts and stays available.",
        12,
        FW_NORMAL,
        color(154, 150, 164),
    );

    let startup = RECT { left: 264, top: 150, right, bottom: 300 };
    round_panel(hdc, &startup, color(18, 17, 24), color(48, 35, 51));
    draw_text(hdc, 292, 180, "STARTUP", 9, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, 292, 202, "Launch with Windows", 18, FW_BOLD, color(245, 245, 248));
    draw_text(
        hdc,
        292,
        268,
        "Starts quietly in the system tray. You can change this at any time.",
        10,
        FW_NORMAL,
        color(145, 145, 158),
    );

    let shortcut = RECT { left: 264, top: 322, right, bottom: 470 };
    round_panel(hdc, &shortcut, color(18, 17, 24), color(48, 35, 51));
    draw_text(hdc, 292, 352, "GLOBAL SHORTCUT", 9, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, 292, 390, "Ctrl + Shift + Space", 19, FW_BOLD, color(245, 245, 248));
    draw_text(
        hdc,
        292,
        425,
        "Show or hide Noxium from anywhere on your desktop.",
        10,
        FW_NORMAL,
        color(145, 145, 158),
    );

    let status = current_status();
    draw_text(hdc, 264, height - 38, &status, 8, FW_NORMAL, color(114, 110, 126));
    unsafe { EndPaint(hwnd, &paint) };
}

fn set_launch_on_startup(hwnd: HWND, enabled: bool) {
    let Some(config_lock) = APP_CONFIG.get() else {
        set_status_and_redraw(hwnd, "STARTUP SETTING UNAVAILABLE / CONFIGURATION NOT READY");
        return;
    };
    let Some(path) = CONFIG_PATH.get() else {
        set_status_and_redraw(hwnd, "STARTUP SETTING UNAVAILABLE / CONFIGURATION PATH NOT READY");
        return;
    };
    let Ok(mut config) = config_lock.lock() else {
        set_status_and_redraw(hwnd, "STARTUP SETTING UNAVAILABLE / CONFIGURATION LOCK FAILED");
        return;
    };

    let previous = config.launch_on_startup;
    if previous == enabled {
        return;
    }

    if let Err(error) = windows_lifecycle::set_launch_on_startup(enabled) {
        unsafe {
            let checkbox = GetDlgItem(hwnd, STARTUP_TOGGLE_ID as i32);
            if !checkbox.is_null() {
                SendMessageW(
                    checkbox,
                    BM_SETCHECK,
                    if previous { BST_CHECKED } else { 0 },
                    0,
                );
            }
        }
        set_status_and_redraw(hwnd, &format!("COULD NOT UPDATE STARTUP ENTRY / {error}"));
        return;
    }

    config.launch_on_startup = enabled;
    if let Err(error) = config.save_atomic(path) {
        config.launch_on_startup = previous;
        let _ = windows_lifecycle::set_launch_on_startup(previous);
        unsafe {
            let checkbox = GetDlgItem(hwnd, STARTUP_TOGGLE_ID as i32);
            if !checkbox.is_null() {
                SendMessageW(
                    checkbox,
                    BM_SETCHECK,
                    if previous { BST_CHECKED } else { 0 },
                    0,
                );
            }
        }
        set_status_and_redraw(hwnd, &format!("COULD NOT SAVE STARTUP PREFERENCE / {error}"));
        return;
    }

    set_status_and_redraw(
        hwnd,
        if enabled {
            "STARTUP ENABLED / NOXIUM WILL OPEN IN THE SYSTEM TRAY"
        } else {
            "STARTUP DISABLED / NOXIUM WILL NOT OPEN AT SIGN-IN"
        },
    );
}

fn initialize_config() -> Result<(), Box<dyn std::error::Error>> {
    let app_data = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is unavailable"))?;
    let path = app_data.join("Noxium").join("config.json");
    let config = AppConfig::load(&path)?;
    if !path.exists() {
        config.save_atomic(&path)?;
    }

    CONFIG_PATH
        .set(path)
        .map_err(|_| io::Error::other("configuration path was initialized more than once"))?;
    APP_CONFIG.set(Mutex::new(config)).map_err(|_| {
        io::Error::other("application configuration was initialized more than once")
    })?;
    STATUS
        .set(Mutex::new("READY / LOCAL CONFIGURATION".to_owned()))
        .map_err(|_| io::Error::other("application status was initialized more than once"))?;
    CHAT_LOG
        .set(Mutex::new(String::new()))
        .map_err(|_| io::Error::other("Noxy chat log was initialized more than once"))?;
    NOXY_SESSION
        .set(Mutex::new(None))
        .map_err(|_| io::Error::other("Noxy session was initialized more than once"))?;
    NOXY_EYES
        .set(Mutex::new(NoxyEyes::default()))
        .map_err(|_| io::Error::other("Noxy eyes were initialized more than once"))?;
    FOREGROUND_APP
        .set(Mutex::new(None))
        .map_err(|_| io::Error::other("foreground application state was initialized more than once"))?;
    ACTIVE_FOREGROUND_PID.store(0, Ordering::Relaxed);

    let has_key = WindowsCredentialStore.read_gemini_key().ok().flatten().is_some();
    COMPANION_READY.store(has_key, Ordering::Relaxed);
    if has_key {
        set_chat_log("Noxy: Hey. Good to see you. No agenda today — what's on your mind?");
        set_status("NOXY IS HERE WHEN YOU ARE");
    } else {
        set_status("NOXY IS WAITING TO MEET YOU");
    }
    let launch_on_startup = APP_CONFIG
        .get()
        .and_then(|config| config.lock().ok().map(|config| config.launch_on_startup))
        .unwrap_or(false);
    if launch_on_startup
        && let Err(error) = windows_lifecycle::set_launch_on_startup(true)
    {
        set_status(&format!("STARTUP ENTRY NEEDS ATTENTION / {error}"));
    }

    Ok(())
}

fn point_in_game_button(x: i32, y: i32) -> bool {
    x >= GAME_BUTTON.0 && x <= GAME_BUTTON.2 && y >= GAME_BUTTON.1 && y <= GAME_BUTTON.3
}

fn game_mode_enabled() -> bool {
    APP_CONFIG
        .get()
        .and_then(|config| config.lock().ok().map(|config| config.gaming.enabled))
        .unwrap_or(false)
}

fn toggle_game_mode(hwnd: HWND) {
    let Some(config_lock) = APP_CONFIG.get() else {
        set_status("ERROR / CONFIGURATION NOT READY");
        return;
    };
    let Some(path) = CONFIG_PATH.get() else {
        set_status("ERROR / CONFIGURATION PATH NOT READY");
        return;
    };

    let Ok(mut config) = config_lock.lock() else {
        set_status("ERROR / CONFIGURATION LOCK UNAVAILABLE");
        return;
    };

    let previous = config.gaming.enabled;
    config.gaming.enabled = !previous;

    let save_result = config.save_atomic(path);
    if let Err(error) = save_result {
        config.gaming.enabled = previous;
        set_status(&format!("SAVE FAILED / {error}"));
    } else {
        set_status(if config.gaming.enabled {
            "GAME PROFILE DETECTION ENABLED"
        } else {
            "GAME PROFILE DETECTION DISABLED"
        });
    }
    drop(config);
    refresh_game_detection(hwnd);
}

fn set_status(message: &str) {
    if let Some(status) = STATUS.get()
        && let Ok(mut current) = status.lock()
    {
        *current = message.to_owned();
    }
}

fn current_status() -> String {
    STATUS
        .get()
        .and_then(|status| status.lock().ok().map(|message| message.clone()))
        .unwrap_or_else(|| "STATUS UNAVAILABLE".to_owned())
}

unsafe fn paint_dashboard(hwnd: HWND) {
    let mut paint: PAINTSTRUCT = unsafe { mem::zeroed() };
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    if hdc.is_null() {
        return;
    }

    let mut client: RECT = unsafe { mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    let width = client.right - client.left;
    let height = client.bottom - client.top;

    fill_rect(
        hdc,
        &client,
        color(NOXIUM_DARK.background.0, NOXIUM_DARK.background.1, NOXIUM_DARK.background.2),
    );

    let sidebar = RECT { left: 0, top: 0, right: 224, bottom: height };
    fill_rect(hdc, &sidebar, color(12, 12, 16));
    draw_text(hdc, 30, 30, "NOXIUM", 24, FW_BOLD, color(245, 245, 248));
    draw_text(hdc, 31, 62, "DESKTOP / CONTROL", 9, FW_BOLD, color(255, 20, 94));

    draw_nav_item(hdc, 18, 116, "Overview", true);
    draw_nav_item(hdc, 18, 164, "Gaming", false);
    draw_nav_item(hdc, 18, 212, "Noxy", false);
    draw_nav_item(hdc, 18, 260, "Integrations", false);
    draw_nav_item(hdc, 18, 308, "Preferences", false);

    draw_text(hdc, 30, height - 68, "NOXIUM / EARLY ACCESS", 9, FW_BOLD, color(111, 111, 126));
    draw_text(hdc, 30, height - 48, "BUILD 0.1.0", 9, FW_NORMAL, color(91, 91, 106));

    let content_left = 264;
    let content_right = width - 40;
    draw_text(hdc, content_left, 38, "YOUR DESKTOP, REIMAGINED.", 10, FW_BOLD, color(255, 20, 94));
    draw_text(hdc, content_left, 62, "Everything in its place.", 30, FW_BOLD, color(245, 245, 248));
    draw_text(
        hdc,
        content_left,
        108,
        "A calmer workspace. A sharper gaming setup.",
        12,
        FW_NORMAL,
        color(145, 145, 158),
    );

    let hero = RECT { left: content_left, top: 158, right: content_right, bottom: 330 };
    round_panel(hdc, &hero, color(19, 19, 26), color(42, 35, 46));
    draw_text(hdc, content_left + 26, 184, "THE CONTROL CENTRE", 9, FW_BOLD, color(255, 20, 94));
    draw_text(
        hdc,
        content_left + 26,
        218,
        "One place. Your entire flow.",
        23,
        FW_BOLD,
        color(245, 245, 248),
    );
    draw_text(
        hdc,
        content_left + 26,
        258,
        "Gaming, communication, music and focus — without the noise.",
        11,
        FW_NORMAL,
        color(158, 158, 171),
    );

    let gap = 18;
    let available = (content_right - content_left - gap).max(300);
    let left_width = available * 56 / 100;
    let gaming =
        RECT { left: content_left, top: 350, right: content_left + left_width, bottom: 570 };
    let companion = RECT { left: gaming.right + gap, top: 350, right: content_right, bottom: 570 };
    round_panel(hdc, &gaming, color(17, 17, 23), color(42, 35, 46));
    round_panel(hdc, &companion, color(17, 17, 23), color(42, 35, 46));

    draw_text(
        hdc,
        gaming.left + 22,
        gaming.top + 22,
        "01 / GAME MODE",
        9,
        FW_BOLD,
        color(255, 20, 94),
    );
    draw_text(
        hdc,
        gaming.left + 22,
        gaming.top + 58,
        "Ready when you are.",
        19,
        FW_BOLD,
        color(245, 245, 248),
    );
    draw_text(
        hdc,
        gaming.left + 22,
        gaming.top + 96,
        "Profiles that quiet Noxium while you play.",
        10,
        FW_NORMAL,
        color(145, 145, 158),
    );
    let game_enabled = game_mode_enabled();
    let game_button = RECT {
        left: gaming.left + 22,
        top: gaming.top + 146,
        right: gaming.left + 224,
        bottom: gaming.top + 188,
    };
    round_panel(
        hdc,
        &game_button,
        if game_enabled { color(255, 20, 94) } else { color(34, 19, 29) },
        if game_enabled { color(255, 20, 94) } else { color(94, 36, 60) },
    );
    draw_text(
        hdc,
        game_button.left + 18,
        game_button.top + 13,
        if game_enabled { "DISABLE GAME MODE" } else { "ENABLE GAME MODE" },
        10,
        FW_BOLD,
        color(255, 245, 248),
    );
    draw_text(
        hdc,
        gaming.left + 22,
        gaming.top + 198,
        if game_enabled {
            "PROFILE SAVED / NO OS SETTINGS CHANGED"
        } else {
            "APP-LEVEL PROFILE / OS TUNING NOT CONNECTED"
        },
        8,
        FW_BOLD,
        color(145, 145, 158),
    );

    draw_text(
        hdc,
        companion.left + 22,
        companion.top + 22,
        "02 / AI COMPANION",
        9,
        FW_BOLD,
        color(255, 20, 94),
    );
    draw_text(
        hdc,
        companion.left + 22,
        companion.top + 58,
        "A friend to talk to.",
        17,
        FW_BOLD,
        color(245, 245, 248),
    );
    draw_text(
        hdc,
        companion.left + 22,
        companion.top + 96,
        "Meet Noxy. Your new desktop companion.",
        10,
        FW_NORMAL,
        color(145, 145, 158),
    );
    draw_text(
        hdc,
        companion.left + 22,
        companion.top + 120,
        "TAP NOXY IN THE SIDEBAR TO SAY HELLO",
        7,
        FW_BOLD,
        color(111, 111, 126),
    );

    let footer = height - 70;
    draw_text(
        hdc,
        content_left,
        footer,
        "BUILT FOR THE SPACE BETWEEN WORK AND PLAY.",
        9,
        FW_BOLD,
        color(111, 111, 126),
    );
    draw_text(
        hdc,
        content_left,
        footer + 20,
        &current_status(),
        8,
        FW_NORMAL,
        color(145, 145, 158),
    );

    unsafe { EndPaint(hwnd, &paint) };
}

fn draw_nav_item(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    x: i32,
    y: i32,
    label: &str,
    active: bool,
) {
    let rect = RECT { left: x, top: y, right: x + 188, bottom: y + 38 };
    if active {
        round_panel(hdc, &rect, color(34, 19, 29), color(72, 29, 47));
        fill_rect(
            hdc,
            &RECT { left: x, top: y + 9, right: x + 3, bottom: y + 29 },
            color(255, 20, 94),
        );
    }
    draw_text(
        hdc,
        x + 16,
        y + 11,
        label,
        11,
        if active { FW_BOLD } else { FW_NORMAL },
        if active { color(255, 224, 234) } else { color(145, 145, 158) },
    );
}

fn draw_text(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    x: i32,
    y: i32,
    value: &str,
    size: i32,
    weight: u32,
    foreground: u32,
) {
    let face = wide("Segoe UI");
    let font = unsafe {
        CreateFontW(
            -size,
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            face.as_ptr(),
        )
    };
    if font.is_null() {
        return;
    }

    unsafe {
        let old_font = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, foreground);
        let text = wide(value);
        TextOutW(hdc, x, y, text.as_ptr(), (text.len() - 1) as i32);
        SelectObject(hdc, old_font);
        DeleteObject(font);
    }
}

fn fill_rect(hdc: windows_sys::Win32::Graphics::Gdi::HDC, rect: &RECT, fill: u32) {
    let brush = unsafe { CreateSolidBrush(fill) };
    if !brush.is_null() {
        unsafe {
            FillRect(hdc, rect, brush);
            DeleteObject(brush);
        }
    }
}

fn round_panel(hdc: windows_sys::Win32::Graphics::Gdi::HDC, rect: &RECT, fill: u32, stroke: u32) {
    let brush = unsafe { CreateSolidBrush(fill) };
    let pen = unsafe { CreatePen(PS_SOLID, 1, stroke) };
    if brush.is_null() || pen.is_null() {
        if !brush.is_null() {
            unsafe { DeleteObject(brush) };
        }
        if !pen.is_null() {
            unsafe { DeleteObject(pen) };
        }
        return;
    }

    unsafe {
        let old_brush = SelectObject(hdc, brush);
        let old_pen = SelectObject(hdc, pen);
        RoundRect(hdc, rect.left, rect.top, rect.right, rect.bottom, 14, 14);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(Some(0)).collect()
}

fn color(red: u8, green: u8, blue: u8) -> u32 {
    (red as u32) | ((green as u32) << 8) | ((blue as u32) << 16)
}
