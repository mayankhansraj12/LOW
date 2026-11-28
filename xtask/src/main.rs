//! `cargo xtask`: build tasks that are more than one cargo command, written in Rust so
//! they need nothing installed: the macOS app and its disk image, the icons, and the
//! Linux and Windows packages, and the price table's age. `cargo xtask help` lists them.

mod args;
mod cmd;
mod fsx;
mod ico;
mod icon;
mod linux;
mod mac;
mod macho;
mod placeholder;
mod plist;
mod prices;
mod stage;
mod windows;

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
        Command::Icon(o) => icon::run(
            &icon::Source::pick(&repo.root, o.png.as_deref()),
            &o.out.unwrap_or_else(|| repo.dist.join("AppIcon.icns")),
            &o.icons.unwrap_or_else(|| repo.dist.join("icons")),
        ),
        Command::Linux(o) => linux::run(&repo, &o),
        Command::Windows(o) => windows::run(&repo, &o),
        Command::PricesCheck => prices::run(&repo.root),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}
