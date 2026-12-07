#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod config;
#[cfg(any(windows, test))]
mod engine;
#[cfg(any(windows, test))]
mod probe;
#[cfg(any(windows, test))]
mod runtime;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    std::process::exit(win::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("SOCD Desk requires Windows x64.");
}
