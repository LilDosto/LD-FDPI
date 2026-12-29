// Prevents an additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Fail-safe must be armed before any CLI or GUI path can panic (panic=abort).
    ld_fdpi_lib::install_panic_hook_public();

    // The NSIS uninstaller/installer calls `ld-fdpi.exe --restore-only` while the app is
    // being upgraded or removed; it must run before single-instance mutex acquisition.
    if std::env::args().any(|a| a == "--restore-only") {
        std::process::exit(ld_fdpi_lib::restore_only());
    }

    // RunOnce self-healing after sudden crash/power loss: only touches stale proxy/TUN
    // if no live LD FDPI instance owns `Local\LD_FDPI_ActiveInstance`.
    if std::env::args().any(|a| a == "--cleanup-stale") {
        std::process::exit(ld_fdpi_lib::cleanup_stale());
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
