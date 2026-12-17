// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;
use dictus_app_lib::CliArgs;

fn main() {
    let cli_args = CliArgs::parse();

    #[cfg(target_os = "linux")]
    {
        // DMABUF renderer causes crashes on various GPU/display server configurations
        // See: https://github.com/tauri-apps/tauri/issues/9394
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        // Move JavaScriptCore's GC off SIGUSR1, which Dictus reads as a remote control
        // (#132). Must run before any thread and before WebKit starts.
        dictus_app_lib::webkit_gc_signal::set_default_gc_signal();
    }

    dictus_app_lib::run(cli_args)
}
