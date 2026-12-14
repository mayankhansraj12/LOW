// No console window on Windows: this is the desktop app.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    // Started as the sandbox's probe: run it, and nothing else.
    if let Some(code) = low_core::sandbox::probe_child() {
        return code;
    }
    // Started as the sandbox's network relay (the allowlist inside bubblewrap): the same.
    if let Some(code) = low_core::sandbox::shim_child() {
        return code;
    }
    // Started as a reader of an attached file: do the one job, and nothing else.
    if let Some(code) = low_attach::worker::child() {
        return code;
    }
    let started = std::time::Instant::now();
    // Opened from the desktop, the app gets a minimal PATH: take the login shell's, so MCP
    // servers, hooks and tools find `npx` and the like. Before any thread starts.
    low_core::login_path::adopt();
    let args = std::env::args().skip(1).collect();
    match low_app::native::main(args, started) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("low-app: {e:#}");
            ExitCode::from(1)
        }
    }
}
