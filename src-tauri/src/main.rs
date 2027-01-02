// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use openalgo_desktop_lib::agent::engines::bridge::child as bridge;
use openalgo_desktop_lib::agent::engines::programs::guard;
use openalgo_desktop_lib::mcp::stdio;
use std::ffi::OsString;

fn main() {
    // The subcommands start neither Tauri nor anything of the app, and never
    // open the data directory.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some((command, rest)) = args.split_first() {
        // `openalgo-desktop mcp ...`: the MCP stdio server for AI clients. It
        // talks to the running app over loopback (crate::mcp::stdio).
        if command == "mcp" {
            let text = |a: &OsString| a.to_string_lossy().into_owned();
            let rest: Vec<String> = rest.iter().map(text).collect();
            std::process::exit(stdio::main(&rest));
        }
        // `openalgo-desktop engine-guard ...`: stands between the app and an
        // AI engine's program, and ends it when the app is gone
        // (crate::agent::engines::programs::guard).
        if command == guard::COMMAND {
            std::process::exit(guard::main(rest));
        }
        // `openalgo-desktop engine-bridge`: OpenAlgo's tools, as an AI engine
        // starts them (crate::agent::engines::bridge::child).
        if command == bridge::COMMAND {
            std::process::exit(bridge::main());
        }
    }
    openalgo_desktop_lib::run()
}
