//! LD FDPI v2.0.0 — Pure-Rust GPUI + `gpui-component` library root (zero Tauri).

pub mod auto_bypass;
pub mod autostart;
pub mod captive;
pub mod config;
pub mod core;
pub mod eduroam;
pub mod engine;
pub mod pac_server;
pub mod platform;
pub mod proxy_sentinel;
pub mod redaction;
pub mod supervisor;
pub mod ui;
pub mod updater;
pub mod uwp;
pub mod wfp_killswitch;
pub mod winhttp;
pub mod wintun;

pub use core::{cleanup_stale, print_autostart, restore_only, self_test};

pub fn install_panic_hook_public() {
    core::install_panic_hook();
}

pub fn run() {
    core::install_panic_hook();
    core::install_shutdown_handler();

    let silent = std::env::args().any(|a| a == "--silent" || a == "--minimized");

    if !platform::try_acquire_single_instance(silent) {
        return;
    }

    let core = core::CoreController::bootstrap();
    let start_en = core.config().language.eq_ignore_ascii_case("en");
    platform::set_ui_lang_en(start_en);
    let rx = platform::start_platform_services(start_en);

    ui::run_gui(std::sync::Arc::clone(&core), rx, silent);

    core.shutdown_all();
    platform::release_active_instance_mutex();
}
