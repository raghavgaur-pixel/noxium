//! Lightweight Win32 bootstrap UI. The production renderer will move to Direct2D/DirectWrite.

use std::{
    ffi::OsStr,
    io, mem,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    sync::{Mutex, OnceLock},
};

use noxium_core::{config::AppConfig, theme::NOXIUM_DARK};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreatePen,
        CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, EndPaint, FF_DONTCARE,
        FW_BOLD, FW_NORMAL, FillRect, InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
        PS_SOLID, RoundRect,
        SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        GetClientRect, GetMessageW, IDC_ARROW, LoadCursorW, MSG, PostQuitMessage,
        RegisterClassW, SW_SHOW, ShowWindow, TranslateMessage, WM_DESTROY, WM_ERASEBKGND,
        WM_LBUTTONUP, WM_PAINT, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    },
};

const CLASS_NAME: &str = "NoxiumNativeWindow";
const WINDOW_TITLE: &str = "Noxium";
const GAME_BUTTON: (i32, i32, i32, i32) = (286, 496, 488, 538);

static APP_CONFIG: OnceLock<Mutex<AppConfig>> = OnceLock::new();
static CONFIG_PATH: OnceLock<PathBuf> = OnceLock::new();
static STATUS: OnceLock<Mutex<String>> = OnceLock::new();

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

        ShowWindow(hwnd, SW_SHOW);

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
    match message {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            unsafe { paint_dashboard(hwnd) };
            0
        }
        WM_LBUTTONUP => {
            let packed = lparam as u32;
            let x = (packed & 0xFFFF) as u16 as i16 as i32;
            let y = ((packed >> 16) & 0xFFFF) as u16 as i16 as i32;
            if point_in_game_button(x, y) {
                toggle_game_mode();
                unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
                0
            } else {
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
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

fn toggle_game_mode() {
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

    match config.save_atomic(path) {
        Ok(()) => set_status(if config.gaming.enabled {
            "GAME PROFILE ENABLED / SAVED LOCALLY"
        } else {
            "GAME PROFILE DISABLED / SAVED LOCALLY"
        }),
        Err(error) => {
            config.gaming.enabled = previous;
            set_status(&format!("SAVE FAILED / {error}"));
        }
    }
}

fn set_status(message: &str) {
    if let Some(status) = STATUS.get() {
        if let Ok(mut current) = status.lock() {
            *current = message.to_owned();
        }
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
    draw_nav_item(hdc, 18, 212, "Companion", false);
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
        "A little more intelligence.",
        17,
        FW_BOLD,
        color(245, 245, 248),
    );
    draw_text(
        hdc,
        companion.left + 22,
        companion.top + 96,
        "Bring your own Gemini API key.",
        10,
        FW_NORMAL,
        color(145, 145, 158),
    );
    draw_text(
        hdc,
        companion.left + 22,
        companion.top + 148,
        "PRIVATE BY DESIGN",
        8,
        FW_BOLD,
        color(111, 111, 126),
    );
    draw_text(
        hdc,
        companion.left + 22,
        companion.top + 168,
        "KEYS STORED LOCALLY",
        9,
        FW_BOLD,
        color(190, 190, 201),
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
