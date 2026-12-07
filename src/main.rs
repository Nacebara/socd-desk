#![cfg_attr(windows, windows_subsystem = "windows")]
mod engine;
#[cfg(windows)] mod hook;
#[cfg(any(windows,test))] mod runtime;
#[cfg(windows)] extern "C" { fn desktop_main() -> i32; }
#[cfg(windows)] fn main() {
    // A panic inside the state transition is handled outside the callback's normal path.
    // Avoid the standard panic printer in a GUI process.
    std::panic::set_hook(Box::new(|_| {}));
    std::process::exit(unsafe { desktop_main() });
}
#[cfg(not(windows))] fn main() { eprintln!("Windows x64 desktop application. Use cargo test for portable tests."); }
