#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod windows_lifecycle;

#[cfg(windows)]
mod windows_foreground;

#[cfg(windows)]
mod windows_app;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    windows_app::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Noxium is currently a Windows-only application.");
}
