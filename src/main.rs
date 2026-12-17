#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::{ffi::OsString, path::PathBuf};

fn main() -> std::process::ExitCode {
    let mut options = vault_peek::server::Options::default();
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--demo") => options.demo = true,
            Some("--serve-only") => options.serve_only = true,
            Some("--version") => {
                println!("Vault Peek {}", env!("CARGO_PKG_VERSION"));
                return std::process::ExitCode::SUCCESS;
            }
            Some("--help" | "-h") => {
                println!(
                    "Vault Peek {}\nUsage: VaultPeek.exe [--serve-only] [--demo] [FILE_OR_FOLDER...]",
                    env!("CARGO_PKG_VERSION")
                );
                return std::process::ExitCode::SUCCESS;
            }
            _ if invalid(&arg) => {
                eprintln!("Invalid argument. See --help.");
                return std::process::ExitCode::FAILURE;
            }
            _ if options.path.is_none() => options.path = Some(PathBuf::from(arg)),
            _ => options.more.push(PathBuf::from(arg)),
        }
    }
    match vault_peek::server::run(options) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn invalid(arg: &OsString) -> bool {
    arg.to_str().is_some_and(|value| value.starts_with('-'))
}
