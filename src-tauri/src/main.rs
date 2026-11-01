// Prevents an additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The NSIS uninstaller calls `ld-fdpi.exe --restore-only` while the app is being
    // removed; it must run before the Tauri single-instance plugin can swallow the args.
    if std::env::args().any(|a| a == "--restore-only") {
        std::process::exit(ld_fdpi_lib::restore_only());
    }

    // Headless end-to-end verification of the real engine + registry + config pipeline.
    if std::env::args().any(|a| a == "--self-test") {
        std::process::exit(ld_fdpi_lib::self_test());
    }

    // Prints the exact Task Scheduler command and tries to apply it (quoting check).
    if std::env::args().any(|a| a == "--print-autostart") {
        std::process::exit(ld_fdpi_lib::print_autostart());
    }

    ld_fdpi_lib::run();
}
