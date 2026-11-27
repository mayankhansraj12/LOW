// No console window on Windows: this is the desktop app.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    let started = std::time::Instant::now();
    let args = std::env::args().skip(1).collect();
    match low_app::native::main(args, started) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("low-app: {e:#}");
            ExitCode::from(1)
        }
    }
}
