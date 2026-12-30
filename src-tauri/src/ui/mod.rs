//! Pure-Rust GPUI + `gpui-component` UI shell for LD FDPI v2.0.1.

pub mod about;
pub mod components;
pub mod home;
pub mod i18n;
pub mod logs;
pub mod modals;
pub mod settings;
pub mod theme;

use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext, Bounds, BoxShadow, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, rgba, size,
};
use gpui_component::input::{InputState, TextareaState};
use gpui_kit_assets::{AllAssets, IconName};

use crate::auto_bypass;
use crate::config::AppConfig;
use crate::core::{
    self, CoreController, CoreSnapshot, DiagnosticItem, LogEntry, RepairReport, VerifyResponse,
};
use crate::engine;
use crate::platform::{self, PlatformEvent};
use crate::updater::{self, AvailableUpdate};

pub use components::ui_icon;
use components::{ld_monogram};
use i18n::{Lang, find_isp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Settings,
    About,
    Logs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Connection,
    Repair,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFilter {
    All,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(AvailableUpdate),
    Downloading(u8),
    Error(String),
}

pub struct LdFdpiApp {
    pub core: Arc<CoreController>,
    pub snapshot: CoreSnapshot,
    pub logs: Vec<LogEntry>,
    pub active_tab: Tab,
    pub settings_tab: SettingsTab,
    pub log_filter: LogFilter,

    pub in_flight_action: bool,
    pub connecting_ui: bool,
    pub manual_connect_started: bool,
    pub uwp_busy: bool,
    pub verify_busy: bool,
    pub repair_busy: bool,
    pub diag_busy: bool,
    pub doh_busy: bool,
    pub bypass_busy: bool,
    pub captive_busy: bool,

    pub internet_ping_ms: Option<u64>,
    pub internet_ping_host: &'static str,
    pub last_ping_at: Option<Instant>,
    pub ping_in_flight: bool,

    pub toast: Option<(String, bool, u64)>,
    pub toast_seq: u64,
    pub verify_overlay: Option<VerifyResponse>,
    pub dismissed_error: Option<String>,
    pub repair_report: Option<RepairReport>,
    pub repair_extra_open: bool,
    pub diagnostics: Vec<DiagnosticItem>,
    pub doh_latencies: HashMap<String, Option<u64>>,
    pub update_state: UpdateState,
    pub reset_confirm_pending: bool,

    pub show_first_run: bool,
    pub wizard_isp: String,
    pub show_report_modal: bool,

    pub settings_search: Entity<InputState>,
    pub log_search: Entity<InputState>,
    pub issue_site: Entity<InputState>,
    pub issue_note: Entity<TextareaState>,
    pub proxy_port_input: Entity<InputState>,
    pub pac_port_input: Entity<InputState>,
}

impl LdFdpiApp {
    pub fn new(
        core: Arc<CoreController>,
        rx: mpsc::Receiver<PlatformEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let snapshot = core.snapshot();
        let logs = core.logs_snapshot();
        let lang = Lang::from_code(&snapshot.config.language);
        let t = i18n::copy(lang);

        let settings_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t.settings_search));
        let log_search = cx.new(|cx| InputState::new(window, cx).placeholder(t.logs_search));
        let issue_site = cx.new(|cx| InputState::new(window, cx).placeholder(t.modal_issue_site));
        let issue_note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(t.modal_issue_body)
        });
        let proxy_init = snapshot.config.proxy_port.to_string();
        let pac_init = snapshot.config.pac_port.to_string();
        let proxy_port_input = cx.new(|cx| InputState::new(window, cx).default_value(proxy_init));
        let pac_port_input = cx.new(|cx| InputState::new(window, cx).default_value(pac_init));

        let show_first_run = !snapshot.config.first_run_done;
        let wizard_isp = snapshot.config.isp_profile.clone();

        // Background auto-connect on boot if enabled (and wizard already done).
        let boot_auto_connecting = snapshot.config.auto_connect && snapshot.config.first_run_done;
        if boot_auto_connecting {
            let core_boot = Arc::clone(&core);
            std::thread::spawn(move || {
                let _ = core_boot.start_with_optional_optimize(None, false);
            });
        }

        // Capture native Win32 HWND for tray show/hide + DWM dark caption integration.
        #[cfg(target_os = "windows")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = HasWindowHandle::window_handle(window) {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    platform::set_main_hwnd(win32.hwnd.get());
                }
            }
        }

        // Register minimize-to-tray close handler.
        let core_close = Arc::clone(&core);
        window.on_window_should_close(cx, move |_window, cx| {
            let min_to_tray = core_close.config().minimize_to_tray;
            if min_to_tray {
                platform::hide_main_window_native();
                false
            } else {
                core_close.shutdown_all();
                platform::release_active_instance_mutex();
                cx.quit();
                true
            }
        });

        // 500ms poll loop: refreshes snapshot/logs and drains tray/platform events.
        let core_poll = Arc::clone(&core);
        cx.spawn(async move |this, cx| {
            let mut last_lang = String::new();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;

                let mut events = Vec::new();
                while let Ok(ev) = rx.try_recv() {
                    events.push(ev);
                }

                let snap = core_poll.snapshot();
                let logs = core_poll.logs_snapshot();
                let cur_lang = snap.config.language.clone();

                let keep_going = this
                    .update(cx, |app, cx| {
                        let mut changed = false;
                        if app.logs.len() != logs.len()
                            || app.logs.last().map(|l| l.id) != logs.last().map(|l| l.id)
                        {
                            app.logs = logs;
                            changed = true;
                        }
                        if app.snapshot.status.is_connected != snap.status.is_connected
                            || app.snapshot.status.connecting != snap.status.connecting
                            || app.snapshot.status.tun_active != snap.status.tun_active
                            || app.snapshot.status.latency_ms != snap.status.latency_ms
                            || app.snapshot.status.last_error != snap.status.last_error
                            || app.snapshot.config.connection_mode != snap.config.connection_mode
                            || app.snapshot.config.quic_block != snap.config.quic_block
                            || app.snapshot.config.uwp_loopback != snap.config.uwp_loopback
                            || app.snapshot.config.language != snap.config.language
                            || app.snapshot.log_count != snap.log_count
                        {
                            changed = true;
                        }
                        if app.connecting_ui && !app.in_flight_action && !snap.status.connecting {
                            app.connecting_ui = false;
                            changed = true;
                        }
                        let now_connected = snap.status.is_connected;
                        app.snapshot = snap;
                        if now_connected {
                            let due = app
                                .last_ping_at
                                .map(|t| t.elapsed() >= Duration::from_secs(12))
                                .unwrap_or(true);
                            if due && !app.ping_in_flight {
                                app.refresh_internet_ping(cx);
                            }
                        } else if app.internet_ping_ms.is_some() || app.last_ping_at.is_some() {
                            app.internet_ping_ms = None;
                            app.last_ping_at = None;
                            changed = true;
                        }
                        if cur_lang != last_lang {
                            last_lang = cur_lang;
                            changed = true;
                        }

                        for ev in events {
                            match ev {
                                PlatformEvent::ShowWindow => {
                                    platform::show_main_window_native();
                                }
                                PlatformEvent::Connect => {
                                    if !app.snapshot.status.is_connected && !app.in_flight_action {
                                        app.toggle_connection(cx);
                                    }
                                }
                                PlatformEvent::Disconnect => {
                                    if app.snapshot.status.is_connected && !app.in_flight_action {
                                        app.toggle_connection(cx);
                                    }
                                }
                                PlatformEvent::EmergencyRestore => {
                                    app.run_proxy_restore(cx);
                                }
                                PlatformEvent::Quit => {
                                    app.core.shutdown_all();
                                    platform::release_active_instance_mutex();
                                    cx.quit();
                                    return false;
                                }
                            }
                        }

                        if changed {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);

                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        Self {
            core,
            snapshot,
            logs,
            active_tab: Tab::Home,
            settings_tab: SettingsTab::General,
            log_filter: LogFilter::All,
            in_flight_action: false,
            connecting_ui: boot_auto_connecting,
            manual_connect_started: false,
            uwp_busy: false,
            verify_busy: false,
            repair_busy: false,
            diag_busy: false,
            doh_busy: false,
            bypass_busy: false,
            captive_busy: false,
            internet_ping_ms: None,
            internet_ping_host: "1.1.1.1",
            last_ping_at: None,
            ping_in_flight: false,
            toast: None,
            toast_seq: 0,
            verify_overlay: None,
            dismissed_error: None,
            repair_report: None,
            repair_extra_open: false,
            diagnostics: Vec::new(),
            doh_latencies: HashMap::new(),
            update_state: UpdateState::Idle,
            reset_confirm_pending: false,
            show_first_run,
            wizard_isp,
            show_report_modal: false,
            settings_search,
            log_search,
            issue_site,
            issue_note,
            proxy_port_input,
            pac_port_input,
        }
    }

    pub fn lang(&self) -> Lang {
        Lang::from_code(&self.snapshot.config.language)
    }

    pub fn set_toast(&mut self, msg: String, is_error: bool, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some((msg, is_error, seq));
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(4))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.toast.as_ref().map(|t| t.2) == Some(seq) {
                    app.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn toggle_connection(&mut self, cx: &mut Context<Self>) {
        if self.in_flight_action {
            return;
        }
        self.in_flight_action = true;
        self.manual_connect_started = true;
        self.dismissed_error = None;
        let is_connected = self.snapshot.status.is_connected;
        let core = Arc::clone(&self.core);
        if !is_connected {
            self.connecting_ui = true;
        }
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = if is_connected {
                core.do_stop().map(|r| (r.message, None))
            } else {
                core.start_with_optional_optimize(None, false)
                    .map(|r| (r.message, r.warning))
            };
            let _ = tx.send(res);
        });

        self.await_channel(rx, cx, |app, res, cx| {
            app.in_flight_action = false;
            app.connecting_ui = false;
            app.snapshot = app.core.snapshot();
            app.logs = app.core.logs_snapshot();
            if app.snapshot.status.is_connected {
                app.refresh_internet_ping(cx);
            } else {
                app.internet_ping_ms = None;
                app.last_ping_at = None;
            }
            match res {
                Ok((msg, warn)) => {
                    if let Some(w) = warn {
                        app.set_toast(w, true, cx);
                    } else {
                        app.set_toast(msg, false, cx);
                    }
                }
                Err(e) => {
                    app.set_toast(e, true, cx);
                }
            }
            cx.notify();
        });
    }

    pub fn refresh_internet_ping(&mut self, cx: &mut Context<Self>) {
        if self.ping_in_flight {
            return;
        }
        self.ping_in_flight = true;
        self.last_ping_at = Some(Instant::now());

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(engine::measure_direct_internet_rtt());
        });

        self.await_channel(rx, cx, |app, res, cx| {
            app.ping_in_flight = false;
            if app.snapshot.status.is_connected {
                if let Some((ms, host)) = res {
                    app.internet_ping_ms = Some(ms);
                    app.internet_ping_host = host;
                    cx.notify();
                }
            }
        });
    }

    pub fn set_game_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.mutate_config(
            move |c| {
                c.connection_mode = if enabled {
                    "game".to_string()
                } else {
                    "normal".to_string()
                };
            },
            true,
            cx,
        );
    }

    pub fn set_compat_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.mutate_config(move |c| c.quic_block = enabled, true, cx);
    }

    pub fn set_uwp_loopback(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.uwp_busy {
            return;
        }
        self.uwp_busy = true;
        let core = Arc::clone(&self.core);
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = core.toggle_uwp_loopback(enabled);
            let _ = tx.send(res);
        });

        self.await_channel(rx, cx, |app, res, cx| {
            app.uwp_busy = false;
            app.snapshot = app.core.snapshot();
            match res {
                Ok(r) => app.set_toast(r.message, false, cx),
                Err(e) => app.set_toast(e, true, cx),
            }
            cx.notify();
        });
    }

    pub fn mutate_config<F>(&mut self, f: F, restart_if_connected: bool, cx: &mut Context<Self>)
    where
        F: FnOnce(&mut AppConfig),
    {
        let mut cfg = self.core.config();
        f(&mut cfg);
        let should_restart = restart_if_connected && self.snapshot.status.is_connected;
        let core = Arc::clone(&self.core);
        match core.save_config(cfg.clone()) {
            Ok(saved) => {
                self.snapshot = core.snapshot();
                if let Some(warn) = saved.warning {
                    self.set_toast(warn, true, cx);
                }
                cx.notify();
                if should_restart && !self.in_flight_action {
                    self.in_flight_action = true;
                    let eng_cfg = saved.config.engine_config();
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let res = core.do_restart(eng_cfg, false);
                        let _ = tx.send(res);
                    });
                    self.await_channel(rx, cx, |app, res, cx| {
                        app.in_flight_action = false;
                        app.snapshot = app.core.snapshot();
                        app.logs = app.core.logs_snapshot();
                        match res {
                            Ok(r) => app.set_toast(r.message, false, cx),
                            Err(e) => app.set_toast(e, true, cx),
                        }
                        cx.notify();
                    });
                }
            }
            Err(e) => self.set_toast(e, true, cx),
        }
    }

    pub fn change_language(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.core.set_language(code);
        self.snapshot = self.core.snapshot();
        let lang = self.lang();
        let title = if lang.is_tr() {
            "LD FDPI - Yerel Proxy & DPI Bypass"
        } else {
            "LD FDPI - Local Proxy & DPI Bypass"
        };
        window.set_window_title(title);
        cx.notify();
    }

    pub fn apply_isp_profile(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let profile = find_isp(id);
        let preset = profile.preset;
        self.mutate_config(
            move |c| {
                c.isp_profile = id.to_string();
                if let Some(p) = preset {
                    c.bypass_mode = p.bypass_mode;
                    c.chunk_size = p.chunk_size;
                    c.doh_provider = p.doh_provider.to_string();
                    c.quic_block = p.quic_block;
                }
            },
            true,
            cx,
        );
    }

    pub fn skip_first_run(&mut self, cx: &mut Context<Self>) {
        self.show_first_run = false;
        self.mutate_config(|c| c.first_run_done = true, false, cx);
    }

    pub fn apply_first_run_and_connect(&mut self, cx: &mut Context<Self>) {
        self.show_first_run = false;
        let isp_id = self.wizard_isp.clone();
        let profile = find_isp(&isp_id);
        let mut cfg = self.core.config();
        cfg.first_run_done = true;
        cfg.isp_profile = isp_id;
        if let Some(p) = profile.preset {
            cfg.bypass_mode = p.bypass_mode;
            cfg.chunk_size = p.chunk_size;
            cfg.doh_provider = p.doh_provider.to_string();
            cfg.quic_block = p.quic_block;
        }
        if let Err(e) = self.core.save_config(cfg.clone()) {
            self.set_toast(e, true, cx);
            return;
        }
        self.snapshot = self.core.snapshot();
        if self.in_flight_action {
            cx.notify();
            return;
        }
        self.in_flight_action = true;
        self.connecting_ui = true;
        cx.notify();
        let core = Arc::clone(&self.core);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = core.start_with_optional_optimize(Some(cfg), true);
            let _ = tx.send(res);
        });
        self.await_channel(rx, cx, |app, res, cx| {
            app.in_flight_action = false;
            app.connecting_ui = false;
            app.snapshot = app.core.snapshot();
            app.logs = app.core.logs_snapshot();
            if app.snapshot.status.is_connected {
                app.refresh_internet_ping(cx);
            } else {
                app.internet_ping_ms = None;
                app.last_ping_at = None;
            }
            match res {
                Ok(r) => app.set_toast(r.warning.unwrap_or(r.message), false, cx),
                Err(e) => app.set_toast(e, true, cx),
            }
            cx.notify();
        });
    }

    pub fn run_verify_connectivity(&mut self, cx: &mut Context<Self>) {
        if self.verify_busy {
            return;
        }
        self.verify_busy = true;
        let core = Arc::clone(&self.core);
        cx.notify();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(core.verify_connectivity());
        });
        self.await_channel(rx, cx, |app, res, cx| {
            app.verify_busy = false;
            app.verify_overlay = Some(res);
            cx.notify();
        });
    }

    pub fn run_full_repair(&mut self, cx: &mut Context<Self>) {
        if self.repair_busy {
            return;
        }
        self.repair_busy = true;
        let core = Arc::clone(&self.core);
        cx.notify();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(core.full_network_repair());
        });
        self.await_channel(rx, cx, |app, report, cx| {
            app.repair_busy = false;
            app.snapshot = app.core.snapshot();
            app.logs = app.core.logs_snapshot();
            app.set_toast(report.summary.clone(), !report.success, cx);
            app.repair_report = Some(report);
            cx.notify();
        });
    }

    pub fn run_proxy_restore(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(core.emergency_sentinel_restore());
        });
        self.await_channel(rx, cx, |app, res, cx| {
            app.snapshot = app.core.snapshot();
            match res {
                Ok(msg) => app.set_toast(msg, false, cx),
                Err(e) => app.set_toast(e, true, cx),
            }
            cx.notify();
        });
    }

    pub fn run_clean_wfp(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(core.cleanup_wfp_residue());
        });
        self.await_channel(rx, cx, |app, res, cx| {
            match res {
                Ok(msg) => app.set_toast(msg, false, cx),
                Err(e) => app.set_toast(e, true, cx),
            }
            cx.notify();
        });
    }

    pub fn run_diagnostics(&mut self, cx: &mut Context<Self>) {
        if self.diag_busy {
            return;
        }
        self.diag_busy = true;
        let core = Arc::clone(&self.core);
        cx.notify();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(core.run_diagnostics());
        });
        self.await_channel(rx, cx, |app, items, cx| {
            app.diag_busy = false;
            app.diagnostics = items;
            cx.notify();
        });
    }

    pub fn run_doh_benchmark(&mut self, pick_fastest: bool, cx: &mut Context<Self>) {
        if self.doh_busy {
            return;
        }
        self.doh_busy = true;
        cx.notify();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(engine::benchmark_all_doh_resolvers());
        });
        self.await_channel(rx, cx, move |app, results, cx| {
            app.doh_busy = false;
            for r in &results {
                app.doh_latencies.insert(
                    r.id.clone(),
                    if r.reachable { Some(r.latency_ms) } else { None },
                );
            }
            if pick_fastest {
                if let Some(best) = results.iter().find(|r| r.reachable) {
                    let best_id = best.id.clone();
                    let best_msg = format!("{} ({} ms)", best.name, best.latency_ms);
                    app.mutate_config(move |c| c.doh_provider = best_id, true, cx);
                    app.set_toast(best_msg, false, cx);
                }
            }
            cx.notify();
        });
    }

    pub fn run_auto_bypass_test(&mut self, cx: &mut Context<Self>) {
        if self.bypass_busy || self.in_flight_action {
            return;
        }
        self.bypass_busy = true;
        cx.notify();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(auto_bypass::select());
        });
        self.await_channel(rx, cx, |app, res, cx| {
            app.bypass_busy = false;
            match res {
                Ok(b) if b.success => {
                    let mode = b.mode;
                    let msg = format!("{} ({} ms)", b.name, b.latency_ms);
                    app.mutate_config(move |c| c.bypass_mode = mode, true, cx);
                    app.set_toast(msg, false, cx);
                }
                Ok(_) => {
                    app.set_toast("Otomatik test uygun profil bulamadı.".to_string(), true, cx)
                }
                Err(e) => app.set_toast(e, true, cx),
            }
            cx.notify();
        });
    }

    pub fn run_captive_check(&mut self, cx: &mut Context<Self>) {
        if self.captive_busy {
            return;
        }
        self.captive_busy = true;
        let core = Arc::clone(&self.core);
        cx.notify();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(core.connect_without_login());
        });
        self.await_channel(rx, cx, |app, res, cx| {
            app.captive_busy = false;
            match res {
                Ok(r) => app.set_toast(r.detail, !r.internet, cx),
                Err(e) => app.set_toast(e, true, cx),
            }
            cx.notify();
        });
    }

    pub fn save_ports(&mut self, cx: &mut Context<Self>) {
        let proxy_s = self.proxy_port_input.read(cx).value().to_string();
        let pac_s = self.pac_port_input.read(cx).value().to_string();
        let (Ok(proxy_p), Ok(pac_p)) = (proxy_s.trim().parse::<u16>(), pac_s.trim().parse::<u16>())
        else {
            self.set_toast("Geçersiz port numarası.".to_string(), true, cx);
            return;
        };
        if proxy_p < 1024 || pac_p < 1024 || proxy_p == pac_p {
            self.set_toast(
                "Portlar 1024-65535 arasında ve farklı olmalı.".to_string(),
                true,
                cx,
            );
            return;
        }
        self.mutate_config(
            move |c| {
                c.proxy_port = proxy_p;
                c.pac_port = pac_p;
            },
            true,
            cx,
        );
        self.set_toast("Port ayarları kaydedildi.".to_string(), false, cx);
    }

    pub fn reset_all_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.core.reset_defaults() {
            Ok(cfg) => {
                let p = cfg.proxy_port.to_string();
                let pac = cfg.pac_port.to_string();
                self.proxy_port_input
                    .update(cx, |s, cx| s.set_value(p, window, cx));
                self.pac_port_input
                    .update(cx, |s, cx| s.set_value(pac, window, cx));
                self.snapshot = self.core.snapshot();
                self.set_toast("Ayarlar varsayılana sıfırlandı.".to_string(), false, cx);
            }
            Err(e) => self.set_toast(e, true, cx),
        }
    }

    pub fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        self.update_state = UpdateState::Checking;
        cx.notify();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(updater::check_for_update(core::APP_VERSION));
        });
        self.await_channel(rx, cx, |app, res, cx| {
            app.update_state = match res {
                Ok(Some(info)) => UpdateState::Available(info),
                Ok(None) => UpdateState::UpToDate,
                Err(e) => UpdateState::Error(e),
            };
            cx.notify();
        });
    }

    pub fn install_update(&mut self, info: AvailableUpdate, cx: &mut Context<Self>) {
        self.update_state = UpdateState::Downloading(0);
        let core = Arc::clone(&self.core);
        cx.notify();

        let (tx, rx) = mpsc::channel::<Result<u8, String>>();
        std::thread::spawn(move || {
            let tx_prog = tx.clone();
            let res = updater::download_and_install_update(
                &info,
                move |downloaded, total| {
                    let pct = total
                        .filter(|&t| t > 0)
                        .map(|t| ((downloaded.saturating_mul(100)) / t).min(100) as u8)
                        .unwrap_or(0);
                    let _ = tx_prog.send(Ok(pct));
                },
                move || core.prepare_for_update(),
            );
            match res {
                Ok(()) => {
                    let _ = tx.send(Ok(101));
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let mut done = false;
                let mut last_pct = None;
                let mut err_msg = None;
                loop {
                    match rx.try_recv() {
                        Ok(Ok(101)) => {
                            done = true;
                            break;
                        }
                        Ok(Ok(pct)) => last_pct = Some(pct),
                        Ok(Err(e)) => {
                            err_msg = Some(e);
                            done = true;
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            done = true;
                            break;
                        }
                    }
                }
                let ok = this
                    .update(cx, |app, cx| {
                        if let Some(e) = err_msg {
                            app.core.rearm_after_update_abort();
                            app.update_state = UpdateState::Error(e.clone());
                            app.set_toast(e, true, cx);
                            cx.notify();
                        } else if done {
                            cx.quit();
                        } else if let Some(p) = last_pct {
                            app.update_state = UpdateState::Downloading(p);
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !ok || done {
                    break;
                }
            }
        })
        .detach();
    }

    fn await_channel<T: 'static>(
        &self,
        rx: mpsc::Receiver<T>,
        cx: &mut Context<Self>,
        on_done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                match rx.try_recv() {
                    Ok(val) => {
                        let _ = this.update(cx, |app, cx| on_done(app, val, cx));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => continue,
                    Err(mpsc::TryRecvError::Disconnected) => break,
                }
            }
        })
        .detach();
    }
}

impl Render for LdFdpiApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let t = i18n::copy(lang);
        let status = &self.snapshot.status;
        let connected = status.is_connected;
        let direct_ping_ms = self
            .internet_ping_ms
            .or_else(|| (status.network_ms > 0).then_some(status.network_ms));
        let ping_tooltip = if lang.is_tr() {
            format!("İnternet gecikmesi ({})", self.internet_ping_host)
        } else {
            format!("Internet latency ({})", self.internet_ping_host)
        };
        let log_count = self.logs.len();

        // Top bar fused seamlessly with the `#0B1220` DWM Windows titlebar
        let top_bar = div()
            .w_full()
            .h(px(52.))
            .px_4()
            .bg(theme::bg_app())
            .border_b_1()
            .border_color(theme::border_divider())
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2p5()
                    .child(ld_monogram(28.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text_primary())
                                    .child(SharedString::from("LD FDPI")),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_md()
                                    .bg(theme::bg_card())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::text_muted())
                                    .child(SharedString::from(format!("v{}", core::APP_VERSION))),
                            ),
                    ),
            )
            .when(connected && direct_ping_ms.is_some(), |el| {
                let ms = direct_ping_ms.unwrap_or(0);
                let tip = ping_tooltip.clone();
                el.child(
                    div()
                        .id("top-latency-pill")
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .bg(theme::bg_card())
                        .border_1()
                        .border_color(theme::emerald_border())
                        .shadow(theme::button_shadows())
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                        })
                        .child(
                            div()
                                .w(px(6.))
                                .h(px(6.))
                                .rounded_full()
                                .bg(theme::emerald())
                                .shadow(vec![
                                    BoxShadow::new(px(0.), px(0.), rgba(0x10B981AA).into())
                                        .blur_radius(px(6.)),
                                ]),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::emerald_text())
                                .child(SharedString::from(format!("{ms} ms"))),
                        ),
                )
            });

        let error_strip = status.last_error.clone().filter(|err| {
            !err.is_empty() && self.dismissed_error.as_deref() != Some(err.as_str())
        });

        let main_content: gpui::AnyElement = match self.active_tab {
            Tab::Home => home::render_home(self, lang, cx),
            Tab::Settings => settings::render_settings(self, lang, cx),
            Tab::About => about::render_about(self, lang, cx),
            Tab::Logs => logs::render_logs(self, lang, cx),
        };

        let nav_items = [
            (Tab::Home, IconName::Zap, t.nav_home),
            (Tab::Settings, IconName::Settings, t.nav_settings),
            (Tab::About, IconName::Info, t.nav_about),
            (Tab::Logs, IconName::Terminal, t.nav_logs),
        ];

        // Refined bottom navigation bar with active sky pill background
        let mut bottom_nav = div()
            .w_full()
            .h(px(60.))
            .px_2()
            .bg(theme::bg_nav())
            .border_t_1()
            .border_color(theme::border_subtle())
            .flex()
            .flex_row()
            .items_center()
            .justify_around()
            .gap_1();

        for (tab, icon, label) in nav_items {
            let active = self.active_tab == tab;
            bottom_nav = bottom_nav.child(
                div()
                    .id(SharedString::from(format!("nav-{label}")))
                    .flex_1()
                    .h(px(44.))
                    .px_1p5()
                    .rounded_xl()
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .when(active, |el| {
                        el.bg(theme::sky_pill_bg())
                            .border_1()
                            .border_color(theme::sky_pill_border())
                    })
                    .when(!active, |el| {
                        el.border_1()
                            .border_color(gpui::transparent_black())
                            .hover(|s| s.bg(theme::bg_row_hover()))
                    })
                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                        this.active_tab = tab;
                        this.reset_confirm_pending = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(ui_icon(
                                icon,
                                17.,
                                if active {
                                    theme::sky()
                                } else {
                                    theme::text_muted()
                                },
                            ))
                            .when(tab == Tab::Logs && log_count > 0, |el| {
                                el.child(
                                    div()
                                        .px_1()
                                        .py(px(0.5))
                                        .rounded_full()
                                        .bg(if active {
                                            rgba(0x38BDF82E).into()
                                        } else {
                                            theme::bg_elevated()
                                        })
                                        .border_1()
                                        .border_color(if active {
                                            theme::sky_pill_border()
                                        } else {
                                            theme::border_subtle()
                                        })
                                        .text_size(px(9.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if active {
                                            theme::sky()
                                        } else {
                                            theme::text_secondary()
                                        })
                                        .child(SharedString::from(log_count.to_string())),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active {
                                theme::sky()
                            } else {
                                theme::text_muted()
                            })
                            .child(SharedString::from(label)),
                    ),
            );
        }

        div()
            .relative()
            .size_full()
            .bg(theme::bg_app())
            .text_color(theme::text_primary())
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(top_bar)
            .when_some(error_strip, |el, err| {
                let err_for_dismiss = err.clone();
                el.child(
                    div()
                        .mx_3()
                        .mt_2()
                        .rounded_xl()
                        .overflow_hidden()
                        .bg(theme::bg_card())
                        .border_1()
                        .border_color(theme::amber_border())
                        .shadow(theme::button_shadows())
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .child(div().w(px(3.)).bg(theme::amber()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_2p5()
                                .py_2()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap_2()
                                .child(ui_icon(IconName::TriangleAlert, 14., theme::amber_text()))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.))
                                        .text_color(theme::amber_text())
                                        .child(SharedString::from(err)),
                                )
                                .child(
                                    div()
                                        .id("dismiss-error-btn")
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.75))
                                        .on_click(cx.listener(move |this, _ev, _window, cx| {
                                            this.dismissed_error = Some(err_for_dismiss.clone());
                                            cx.notify();
                                        }))
                                        .child(ui_icon(IconName::X, 13., theme::amber_text())),
                                ),
                        ),
                )
            })
            .child(div().flex_1().min_h_0().w_full().child(main_content))
            .child(bottom_nav)
            // Floating non-layout-shifting verify overlay with colored left accent bar
            .when_some(self.verify_overlay.clone(), |el, v| {
                let ok = v.discord_ok && v.web_ok;
                let partial = !ok && v.web_ok;
                let (accent, icon, icon_color, summary) = if ok {
                    (
                        theme::emerald(),
                        IconName::CircleCheck,
                        theme::emerald_text(),
                        if lang.is_tr() {
                            format!("Bağlantı çalışıyor ({} ms)", v.latency_ms)
                        } else {
                            format!("Connection works ({} ms)", v.latency_ms)
                        },
                    )
                } else if partial {
                    (
                        theme::amber(),
                        IconName::TriangleAlert,
                        theme::amber_text(),
                        if lang.is_tr() {
                            "İnternet açık, ancak Discord'a ulaşılamadı.".to_string()
                        } else {
                            "Internet works, but Discord could not be reached.".to_string()
                        },
                    )
                } else {
                    (
                        theme::rose(),
                        IconName::CircleAlert,
                        theme::rose_text(),
                        if lang.is_tr() {
                            "Bağlantı başarısız. Onarım sekmesini deneyin.".to_string()
                        } else {
                            "Connection failed. Try the Repair tab.".to_string()
                        },
                    )
                };
                el.child(
                    div()
                        .absolute()
                        .top(px(58.))
                        .left_3()
                        .right_3()
                        .rounded_xl()
                        .overflow_hidden()
                        .bg(theme::bg_card())
                        .border_1()
                        .border_color(theme::border_modal())
                        .shadow(theme::toast_shadows())
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .child(div().w(px(3.)).bg(accent))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_3()
                                .py_2p5()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(ui_icon(icon, 16., icon_color))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme::text_primary())
                                                .child(SharedString::from(summary)),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("close-verify-overlay")
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.75))
                                        .on_click(cx.listener(|this, _ev, _window, cx| {
                                            this.verify_overlay = None;
                                            cx.notify();
                                        }))
                                        .child(ui_icon(IconName::X, 14., theme::text_muted())),
                                ),
                        ),
                )
            })
            // Floating transient toast with left status bar
            .when_some(self.toast.clone(), |el, (msg, is_err, _)| {
                el.when(self.verify_overlay.is_none(), |el| {
                    let accent = if is_err { theme::rose() } else { theme::sky() };
                    el.child(
                        div()
                            .absolute()
                            .top(px(58.))
                            .left_3()
                            .right_3()
                            .rounded_xl()
                            .overflow_hidden()
                            .bg(theme::bg_card())
                            .border_1()
                            .border_color(theme::border_modal())
                            .shadow(theme::toast_shadows())
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .child(div().w(px(3.)).bg(accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px_3()
                                    .py_2()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_err {
                                        theme::rose_text()
                                    } else {
                                        theme::text_primary()
                                    })
                                    .child(SharedString::from(msg)),
                            ),
                    )
                })
            })
            // Modals
            .when(self.show_first_run, |el| {
                el.child(modals::render_first_run_modal(self, lang, cx))
            })
            .when(self.show_report_modal && !self.show_first_run, |el| {
                el.child(modals::render_report_issue_modal(self, lang, cx))
            })
    }
}

/// Starts the GPUI application with friendly DirectX/GPU error fallback.
pub fn run_gui(core: Arc<CoreController>, rx: mpsc::Receiver<PlatformEvent>, silent: bool) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        gpui_platform::application()
            .with_assets(AllAssets)
            .run(move |cx: &mut App| {
                gpui_component::init(cx);
                theme::apply_ld_theme(cx);

                let bounds = Bounds::centered(None, size(px(400.), px(740.)), cx);
                let title = if core.config().language.eq_ignore_ascii_case("en") {
                    "LD FDPI - Local Proxy & DPI Bypass"
                } else {
                    "LD FDPI - Yerel Proxy & DPI Bypass"
                };

                let opts = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    is_resizable: false,
                    show: !silent,
                    titlebar: Some(TitlebarOptions {
                        title: Some(title.into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                };

                let core_for_win = Arc::clone(&core);
                let open_task = cx.open_window(opts, move |window, cx| {
                    let view = cx.new(|cx| LdFdpiApp::new(core_for_win, rx, window, cx));
                    cx.new(|cx| gpui_component::Root::new(view, window, cx))
                });

                platform::set_window_visible(!silent);
                if !silent {
                    cx.activate(true);
                }

                cx.spawn(async move |cx| {
                    if let Err(err) = open_task.await {
                        platform::show_fatal_gpu_error(&format!(
                            "LD FDPI pencere oluşturulamadı (DirectX/GPU hatası): {err}"
                        ));
                        let _ = cx.update(|cx| cx.quit());
                    }
                })
                .detach();
            });
    }));

    if result.is_err() {
        platform::show_fatal_gpu_error(
            "LD FDPI grafik sürücüsü başlatılırken beklenmedik bir hata oluştu (DirectX/GPU). \
             Uzak masaüstü (RDP) veya eski GPU kullanıyorsanız sürücülerinizi güncelleyin.",
        );
    }
}
