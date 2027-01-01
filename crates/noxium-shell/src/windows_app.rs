//! Minimal Win32 shell. The custom renderer is a later milestone.

use std::{ffi::OsString, mem, os::windows::ffi::OsStringExt, ptr};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{BeginPaint, EndPaint, FillRect, CreateSolidBrush, PAINTSTRUCT, SetBkMode, SetTextColor, TextOutW, TRANSPARENT},
    UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, LoadCursorW, PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WM_DESTROY, WM_PAINT, WNDCLASSW, WS_OVERLAPPEDWINDOW},
};
use noxium_core::theme::NOXIUM_DARK;

const CLASS: &str = "NoxiumNativeWindow";
const TITLE: &str = "Noxium";

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let instance = 0 as HINSTANCE;
        let class_name = wide(CLASS);
        let window_title = wide(TITLE);
        let wnd = WNDCLASSW { style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(window_proc), hInstance: instance,
            lpszClassName: class_name.as_ptr(), hCursor: LoadCursorW(0, IDC_ARROW), hIcon: 0, hbrBackground: 0,
            cbClsExtra: 0, cbWndExtra: 0, lpszMenuName: ptr::null() };
        if RegisterClassW(&wnd) == 0 { return Err(std::io::Error::last_os_error().into()); }
        let hwnd = CreateWindowExW(0, class_name.as_ptr(), window_title.as_ptr(), WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT, CW_USEDEFAULT, 1180, 760, 0, 0, instance, ptr::null());
        if hwnd == 0 { return Err(std::io::Error::last_os_error().into()); }
        ShowWindow(hwnd, SW_SHOW);
        let mut msg: MSG = mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 { TranslateMessage(&msg); DispatchMessageW(&msg); }
    }
    Ok(())
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { mem::zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let bg = unsafe { CreateSolidBrush(rgb(NO XIUM_DARK.background.0, NOXIUM_DARK.background.1, NOXIUM_DARK.background.2)) };
            let mut rect = ps.rcPaint;
            unsafe { FillRect(hdc, &rect, bg); }
            let title = wide("NOXIUM");
            unsafe { SetBkMode(hdc, TRANSPARENT); SetTextColor(hdc, rgb(245,245,248)); TextOutW(hdc, 56, 52, title.as_ptr(), (title.len()-1) as i32); EndPaint(hwnd, &ps); }
            0
        }
        WM_DESTROY => { unsafe { PostQuitMessage(0); } 0 }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn wide(value: &str) -> Vec<u16> { OsString::from(value).encode_wide().chain(Some(0)).collect() }
fn rgb(r: u8, g: u8, b: u8) -> u32 { (r as u32) | ((g as u32) << 8) | ((b as u32) << 16) }
