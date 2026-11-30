//! The fixture script: writes every test fixture (plan-attachments 10) to a folder, to
//! look at or to try by hand. The tests make the same files in code.
//!
//! `cargo run -p low-attach --example make_fixtures -- <folder>`

#[path = "../tests/common/mod.rs"]
mod common;

fn main() {
    let Some(dir) = std::env::args_os().nth(1) else {
        eprintln!("usage: make_fixtures <folder>");
        std::process::exit(2);
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("create the folder");
    for (name, bytes) in common::all() {
        std::fs::write(dir.join(name), &bytes).expect("write a fixture");
        println!("{name}\t{} bytes", bytes.len());
    }
}
