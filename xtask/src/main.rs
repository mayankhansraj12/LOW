//! `cargo xtask`: build tasks that are more than one cargo command, written in Rust so
//! they need nothing installed. `cargo xtask help` lists them.

mod args;
mod cmd;
mod icon;
mod mac;
mod macho;
mod plist;

use args::Command;
use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect();
    let Ok(argv) = argv else {
        eprintln!("xtask: arguments must be UTF-8");
        return ExitCode::from(2);
    };
    let command = match args::parse(&argv, |key| std::env::var(key).ok()) {
        Ok(command) => command,
        Err(e) => {
            eprintln!("xtask: {e}");
            return ExitCode::from(2);
        }
    };
    let repo = mac::Repo::locate();
    let result = match command {
        Command::Help => {
            println!("{}", args::USAGE);
            Ok(())
        }
        Command::BundleMac(o) => mac::bundle_mac(&repo, &o),
        Command::Dmg(o) => mac::dmg(&repo, &o),
        Command::Notarize(o) => mac::notarize(&repo, &o),
        Command::Icon(o) => mac::icon(&repo, &o),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}
