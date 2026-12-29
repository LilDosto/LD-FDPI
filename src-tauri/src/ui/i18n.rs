//! Turkish & English UI copy plus Turkish ISP bypass presets.
//! Mirrors the verified v1.8.27 human-friendly copy verbatim.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Tr,
    En,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        if code.eq_ignore_ascii_case("en") {
            Self::En
        } else {
            Self::Tr
        }
    }

    pub fn as_code(self) -> &'static str {
        match self {
            Self::Tr => "tr",
            Self::En => "en",
        }
    }

    pub fn is_tr(self) -> bool {
        self == Self::Tr
    }
}

#[derive(Debug, Clone, Copy)]
pub struct IspPresetValues {
    pub bypass_mode: u8,
    pub chunk_size: u16,
    pub doh_provider: &'static str,
    pub quic_block: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct IspProfile {
    pub id: &'static str,
    pub name_tr: &'static str,
    pub name_en: &'static str,
    pub desc_tr: &'static str,
    pub desc_en: &'static str,
    pub preset: Option<IspPresetValues>,
}

impl IspProfile {
    pub fn name(&self, lang: Lang) -> &'static str {
        if lang.is_tr() { self.name_tr } else { self.name_en }
    }

    pub fn desc(&self, lang: Lang) -> &'static str {
        if lang.is_tr() { self.desc_tr } else { self.desc_en }
    }
}

pub const ISP_PROFILES: &[IspProfile] = &[
    IspProfile {
        id: "auto",
        name_tr: "Otomatik (Önerilen)",
        name_en: "Automatic (Recommended)",
        desc_tr: "Ağa göre en hızlı DoH ve çalışan bypass profilini otomatik belirler.",
        desc_en: "Automatically picks the fastest DoH resolver and working bypass profile.",
        preset: Some(IspPresetValues {
            bypass_mode: 1,
            chunk_size: 4,
            doh_provider: "auto",
            quic_block: false,
        }),
    },
    IspProfile {
        id: "turknet",
        name_tr: "TurkNet",
        name_en: "TurkNet",
        desc_tr: "Hafif SNI bölme + Cloudflare DoH ile minimum gecikme.",
        desc_en: "Light SNI split + Cloudflare DoH for minimal latency.",
        preset: Some(IspPresetValues {
            bypass_mode: 0,
            chunk_size: 4,
            doh_provider: "cloudflare",
            quic_block: false,
        }),
    },
    IspProfile {
        id: "superonline",
        name_tr: "Turkcell Superonline",
        name_en: "Turkcell Superonline",
        desc_tr: "Güçlü parçalama + QUIC (UDP/443) uyumluluk filtresi + Cloudflare DoH.",
        desc_en: "Strong fragmentation + QUIC (UDP/443) filter + Cloudflare DoH.",
        preset: Some(IspPresetValues {
            bypass_mode: 2,
            chunk_size: 4,
            doh_provider: "cloudflare",
            quic_block: true,
        }),
    },
    IspProfile {
        id: "turktelekom",
        name_tr: "Türk Telekom",
        name_en: "Türk Telekom",
        desc_tr: "Güçlü parçalama + QUIC (UDP/443) filtresi ile sıkı SNI denetimini aşar.",
        desc_en: "Strong fragmentation + QUIC (UDP/443) filter for strict SNI filtering.",
        preset: Some(IspPresetValues {
            bypass_mode: 2,
            chunk_size: 4,
            doh_provider: "cloudflare",
            quic_block: true,
        }),
    },
    IspProfile {
        id: "kablonet",
        name_tr: "Kablonet / Türksat",
        name_en: "Kablonet / Türksat",
        desc_tr: "Güçlü parçalama + Google DoH + QUIC (UDP/443) uyumluluğu.",
        desc_en: "Strong fragmentation + Google DoH + QUIC (UDP/443) compatibility.",
        preset: Some(IspPresetValues {
            bypass_mode: 2,
            chunk_size: 4,
            doh_provider: "google",
            quic_block: true,
        }),
    },
    IspProfile {
        id: "vodafone",
        name_tr: "Vodafone Ev / Mobil",
        name_en: "Vodafone Home / Mobile",
        desc_tr: "Dengeli 4 bayt parçalama + Cloudflare DoH.",
        desc_en: "Balanced 4-byte fragmentation + Cloudflare DoH.",
        preset: Some(IspPresetValues {
            bypass_mode: 1,
            chunk_size: 4,
            doh_provider: "cloudflare",
            quic_block: false,
        }),
    },
    IspProfile {
        id: "millenicom",
        name_tr: "Millenicom",
        name_en: "Millenicom",
        desc_tr: "Güçlü parçalama + Cloudflare DoH.",
        desc_en: "Strong fragmentation + Cloudflare DoH.",
        preset: Some(IspPresetValues {
            bypass_mode: 2,
            chunk_size: 4,
            doh_provider: "cloudflare",
            quic_block: false,
        }),
    },
    IspProfile {
        id: "custom",
        name_tr: "Özel / Manuel",
        name_en: "Custom / Manual",
        desc_tr: "Aşağıdaki bypass gücü, chunk ve DoH ayarlarını elle yönetin.",
        desc_en: "Control bypass strength, chunk size, and DoH settings manually below.",
        preset: None,
    },
];

pub fn find_isp(id: &str) -> &'static IspProfile {
    ISP_PROFILES
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&ISP_PROFILES[0])
}

#[derive(Debug, Clone, Copy)]
pub struct Copy {
    pub nav_home: &'static str,
    pub nav_settings: &'static str,
    pub nav_about: &'static str,
    pub nav_logs: &'static str,

    pub status_connected: &'static str,
    pub status_disconnected: &'static str,
    pub status_connecting: &'static str,
    pub status_auto_connecting: &'static str,
    pub status_restarting: &'static str,

    pub action_connect: &'static str,
    pub action_disconnect: &'static str,
    pub action_test: &'static str,
    pub action_repair_short: &'static str,
    pub action_copy: &'static str,
    pub action_copied: &'static str,
    pub action_clear: &'static str,
    pub action_close: &'static str,
    pub action_save: &'static str,
    pub action_open: &'static str,
    pub action_skip: &'static str,

    pub hero_connected_sub: &'static str,
    pub hero_disconnected_sub: &'static str,

    pub toggle_game: &'static str,
    pub toggle_game_desc: &'static str,
    pub toggle_compat: &'static str,
    pub toggle_compat_desc: &'static str,
    pub toggle_store: &'static str,
    pub toggle_store_desc: &'static str,

    pub settings_search: &'static str,
    pub tab_general: &'static str,
    pub tab_connection: &'static str,
    pub tab_repair: &'static str,
    pub tab_advanced: &'static str,

    pub group_startup: &'static str,
    pub group_app_update: &'static str,
    pub group_isp: &'static str,
    pub group_access: &'static str,
    pub group_games_apps: &'static str,
    pub group_support: &'static str,
    pub group_advanced: &'static str,

    pub auto_start: &'static str,
    pub auto_start_desc: &'static str,
    pub auto_connect: &'static str,
    pub auto_connect_desc: &'static str,
    pub minimize_to_tray: &'static str,
    pub minimize_to_tray_desc: &'static str,
    pub language: &'static str,
    pub language_desc: &'static str,
    pub wizard: &'static str,
    pub wizard_desc: &'static str,

    pub update_title: &'static str,
    pub update_current: &'static str,
    pub update_check: &'static str,
    pub update_checking: &'static str,
    pub update_up_to_date: &'static str,
    pub update_available: &'static str,
    pub update_install: &'static str,
    pub update_downloading: &'static str,
    pub update_retry: &'static str,
    pub update_failed: &'static str,

    pub isp_label: &'static str,
    pub isp_desc: &'static str,
    pub power_title: &'static str,
    pub power_desc: &'static str,
    pub power_turbo: &'static str,
    pub power_balanced: &'static str,
    pub power_strong: &'static str,
    pub power_auto: &'static str,
    pub power_auto_desc: &'static str,
    pub power_test_now: &'static str,
    pub power_testing: &'static str,
    pub compat_long: &'static str,
    pub compat_long_desc: &'static str,
    pub dns_title: &'static str,
    pub dns_desc: &'static str,
    pub dns_auto: &'static str,
    pub dns_ping: &'static str,
    pub dns_fastest: &'static str,
    pub game_long_desc: &'static str,
    pub tun_badge: &'static str,
    pub proxy_badge: &'static str,
    pub store_long: &'static str,
    pub store_long_desc: &'static str,
    pub captive_title: &'static str,
    pub captive_desc: &'static str,
    pub captive_btn: &'static str,

    pub repair_title: &'static str,
    pub repair_desc: &'static str,
    pub repair_btn: &'static str,
    pub repair_running: &'static str,
    pub repair_more: &'static str,
    pub repair_proxy_only: &'static str,
    pub repair_clean_wfp: &'static str,
    pub repair_verify_desc: &'static str,
    pub repair_report: &'static str,
    pub repair_report_desc: &'static str,
    pub repair_diag: &'static str,
    pub repair_diag_desc: &'static str,
    pub repair_copy_diag: &'static str,

    pub adv_notice: &'static str,
    pub adv_chunk: &'static str,
    pub adv_chunk_desc: &'static str,
    pub adv_ports: &'static str,
    pub adv_proxy_port: &'static str,
    pub adv_pac_port: &'static str,
    pub adv_cli: &'static str,
    pub adv_backup: &'static str,
    pub adv_copy_json: &'static str,
    pub adv_open_folder: &'static str,
    pub adv_reset: &'static str,
    pub adv_reset_confirm: &'static str,

    pub about_desc: &'static str,
    pub about_privacy: &'static str,
    pub about_engine: &'static str,
    pub about_version: &'static str,
    pub about_admin: &'static str,
    pub about_admin_yes: &'static str,
    pub about_admin_no: &'static str,
    pub about_github: &'static str,
    pub about_website: &'static str,

    pub logs_title: &'static str,
    pub logs_empty: &'static str,
    pub logs_search: &'static str,

    pub modal_firstrun_title: &'static str,
    pub modal_firstrun_desc: &'static str,
    pub modal_firstrun_apply: &'static str,
    pub modal_issue_title: &'static str,
    pub modal_issue_desc: &'static str,
    pub modal_issue_site: &'static str,
    pub modal_issue_body: &'static str,
    pub modal_issue_included: &'static str,
    pub modal_issue_preview: &'static str,
    pub modal_issue_open: &'static str,
}

pub const COPY_TR: Copy = Copy {
    nav_home: "Bağlantı",
    nav_settings: "Ayarlar",
    nav_about: "Hakkında",
    nav_logs: "Günlük",

    status_connected: "FDPI Bağlı",
    status_disconnected: "Bağlı Değil",
    status_connecting: "Bağlanıyor...",
    status_auto_connecting: "Otomatik bağlanıyor...",
    status_restarting: "Yenileniyor...",

    action_connect: "BAĞLAN",
    action_disconnect: "BAĞLANTIYI KES",
    action_test: "Bağlantıyı Test Et",
    action_repair_short: "Onar",
    action_copy: "Kopyala",
    action_copied: "Kopyalandı",
    action_clear: "Temizle",
    action_close: "Kapat",
    action_save: "Kaydet",
    action_open: "Aç",
    action_skip: "Atla",

    hero_connected_sub: "İnternet trafiğin yerel SpoofDPI üzerinden akıyor.",
    hero_disconnected_sub: "Bağlanmak için aşağıdaki düğmeye bas.",

    toggle_game: "Oyun Modu",
    toggle_game_desc: "Oyunlar ve masaüstü istemcileri için",
    toggle_compat: "Uyumluluk Modu",
    toggle_compat_desc: "Siteler yavaş veya bozuk açılıyorsa",
    toggle_store: "Mağaza ve Xbox",
    toggle_store_desc: "Microsoft Store, Xbox ve Windows uygulamaları için",

    settings_search: "Ayarlarda ara...",
    tab_general: "Genel",
    tab_connection: "Bağlantı",
    tab_repair: "Onarım",
    tab_advanced: "Gelişmiş",

    group_startup: "BAŞLANGIÇ VE KAPANIŞ",
    group_app_update: "UYGULAMA VE GÜNCELLEME",
    group_isp: "İNTERNET SAĞLAYICIM",
    group_access: "ERİŞİM VE UYUMLULUK",
    group_games_apps: "OYUNLAR VE UYGULAMALAR",
    group_support: "KONTROL VE DESTEK",
    group_advanced: "İLERİ DÜZEY AYARLAR",

    auto_start: "Bilgisayar açıldığında başlat",
    auto_start_desc: "Windows açıldığında arka planda sessizce hazır bekler.",
    auto_connect: "Uygulama açılınca otomatik bağlan",
    auto_connect_desc: "Uygulamayı açtığınızda tek tık beklemeden bağlanır.",
    minimize_to_tray: "Pencereyi kapatınca arka planda çalış",
    minimize_to_tray_desc: "X'e bassanız bile bağlantı kopmaz, tepside sürer.",
    language: "Dil (TR / EN)",
    language_desc: "Uygulama dilini anında değiştirir.",
    wizard: "Hızlı Kurulum Sihirbazı",
    wizard_desc: "İnternet sağlayıcınıza göre önerilen ayarları seçin.",

    update_title: "Uygulama Güncellemeleri",
    update_current: "Mevcut sürüm",
    update_check: "Güncellemeleri Kontrol Et",
    update_checking: "Kontrol ediliyor...",
    update_up_to_date: "En son sürümdesiniz",
    update_available: "Yeni sürüm hazır",
    update_install: "Şimdi Güncelle",
    update_downloading: "İndiriliyor ve doğrulanıyor...",
    update_retry: "Tekrar Dene",
    update_failed: "Güncelleme kontrolü yapılamadı.",

    isp_label: "İnternet Sağlayıcısı (İSS)",
    isp_desc: "Sağlayıcınızı seçin, en iyi ayarlar otomatik uygulansın.",
    power_title: "Erişim Gücü",
    power_desc: "Çoğu ağ için Dengeli önerilir. Açılmıyorsa Güçlü'yü deneyin.",
    power_turbo: "Turbo",
    power_balanced: "Dengeli",
    power_strong: "Güçlü",
    power_auto: "En Hızlı Ayarı Otomatik Bul",
    power_auto_desc: "Her bağlandığınızda en hızlı ayarı seçer.",
    power_test_now: "Şimdi Test Et",
    power_testing: "Deneniyor...",
    compat_long: "Uyumluluk Modu",
    compat_long_desc: "Siteler yavaş veya bozuk açılıyorsa bunu açın.",
    dns_title: "Güvenli DNS (DoH)",
    dns_desc: "İSS DNS engelini aşmak için kullanılır.",
    dns_auto: "Otomatik",
    dns_ping: "Ping",
    dns_fastest: "En Hızlı",
    game_long_desc: "Roblox, Steam veya masaüstü oyunlar açılmıyorsa açın.",
    tun_badge: "TUN Aktif",
    proxy_badge: "Proxy Modu",
    store_long: "Mağaza ve Xbox",
    store_long_desc: "Microsoft Store, Xbox ve Windows uygulamaları için.",
    captive_title: "Kafe / Otel Wi-Fi Giriş Yardımı",
    captive_desc: "Giriş ekranlı ortak Wi-Fi ağlarını kontrol eder.",
    captive_btn: "Kontrol Et",

    repair_title: "İnternetiniz Kesildiyse veya Siteler Açılmıyorsa",
    repair_desc: "Tek tıkla bozuk ağ ayarlarını, takılı bağlantıları ve DNS önbelleğini temizler.",
    repair_btn: "İnterneti Onar (Önerilen)",
    repair_running: "Onarılıyor...",
    repair_more: "Diğer Onarım Seçenekleri",
    repair_proxy_only: "Yalnızca Proxy Ayarını Sıfırla",
    repair_clean_wfp: "WFP / QUIC Kurallarını Temizle",
    repair_verify_desc: "Discord ve internet erişimini kontrol eder.",
    repair_report: "Sorun Bildir",
    repair_report_desc: "Kişisel verileri gizleyerek geliştiriciye rapor gönderin.",
    repair_diag: "Detaylı Sistem Taraması",
    repair_diag_desc: "Motor, proxy, kayıt defteri ve DNS kontrolleri.",
    repair_copy_diag: "Raporu Kopyala",

    adv_notice: "Bu ayarlar ileri düzey kullanıcılar içindir. Sorun yoksa varsayılanlarda bırakın.",
    adv_chunk: "Paket Parçalama Boyutu (Chunk)",
    adv_chunk_desc: "Dengeli mod için ince ayar.",
    adv_ports: "Yerel Portlar ve Motor Komutu",
    adv_proxy_port: "Proxy",
    adv_pac_port: "PAC",
    adv_cli: "Motor komutu",
    adv_backup: "Ayar Yedeği ve Sıfırlama",
    adv_copy_json: "JSON Kopyala",
    adv_open_folder: "Veri Klasörü",
    adv_reset: "Varsayılanlara Dön",
    adv_reset_confirm: "Emin misin? Tekrar tıkla",

    about_desc: "Windows için yerel proxy, Wintun TUN ve DPI bypass aracı. Trafiğiniz uzak bir sunucuya gitmez.",
    about_privacy: "Telemetri yok. Günlükler yalnızca RAM'de tutulur; ayarlar yerel disktedir. Güncellemeler Minisign ile doğrulanır.",
    about_engine: "Motor",
    about_version: "Sürüm",
    about_admin: "Yetki",
    about_admin_yes: "Yönetici",
    about_admin_no: "Sınırlı",
    about_github: "GitHub Deposu",
    about_website: "Web Sitesi",

    logs_title: "Canlı Günlük",
    logs_empty: "Henüz kayıt yok.",
    logs_search: "Günlükte ara...",

    modal_firstrun_title: "Hızlı Kurulum Sihirbazı",
    modal_firstrun_desc: "İnternet sağlayıcınızı seçin; önerilen ayarlar hemen uygulansın.",
    modal_firstrun_apply: "Uygula ve Bağlan",
    modal_issue_title: "Gizlilik Korumalı Sorun Bildir",
    modal_issue_desc: "Ham günlük, kullanıcı adı ve yerel IP eklenmez.",
    modal_issue_site: "Etkilenen site (isteğe bağlı)",
    modal_issue_body: "Ne yaşandı? (en az 10 karakter)",
    modal_issue_included: "Rapora Neler Dahil Edilir?",
    modal_issue_preview: "Önizleme",
    modal_issue_open: "Sorun Sayfasını Aç",
};

pub const COPY_EN: Copy = Copy {
    nav_home: "Home",
    nav_settings: "Settings",
    nav_about: "About",
    nav_logs: "Logs",

    status_connected: "FDPI Connected",
    status_disconnected: "Disconnected",
    status_connecting: "Connecting...",
    status_auto_connecting: "Auto-connecting...",
    status_restarting: "Restarting...",

    action_connect: "CONNECT",
    action_disconnect: "DISCONNECT",
    action_test: "Test Connection",
    action_repair_short: "Repair",
    action_copy: "Copy",
    action_copied: "Copied",
    action_clear: "Clear",
    action_close: "Close",
    action_save: "Save",
    action_open: "Open",
    action_skip: "Skip",

    hero_connected_sub: "Your traffic flows through the local SpoofDPI engine.",
    hero_disconnected_sub: "Press the button below to connect.",

    toggle_game: "Game Mode",
    toggle_game_desc: "For games and desktop clients",
    toggle_compat: "Compatibility Mode",
    toggle_compat_desc: "If sites load slowly or broken",
    toggle_store: "Store & Xbox",
    toggle_store_desc: "For Microsoft Store, Xbox and Windows apps",

    settings_search: "Search settings...",
    tab_general: "General",
    tab_connection: "Connection",
    tab_repair: "Repair",
    tab_advanced: "Advanced",

    group_startup: "STARTUP & CLOSING",
    group_app_update: "APP & UPDATES",
    group_isp: "MY INTERNET PROVIDER",
    group_access: "ACCESS & COMPATIBILITY",
    group_games_apps: "GAMES & APPS",
    group_support: "CHECKS & SUPPORT",
    group_advanced: "ADVANCED SETTINGS",

    auto_start: "Start when Windows starts",
    auto_start_desc: "Starts silently in the background on boot.",
    auto_connect: "Connect automatically on launch",
    auto_connect_desc: "Starts protection right away without waiting.",
    minimize_to_tray: "Keep running in background when closed",
    minimize_to_tray_desc: "Closing keeps your connection active in the tray.",
    language: "Language (TR / EN)",
    language_desc: "Switches the app language immediately.",
    wizard: "Quick Setup Wizard",
    wizard_desc: "Re-pick recommended settings for your ISP.",

    update_title: "App Updates",
    update_current: "Current version",
    update_check: "Check for Updates",
    update_checking: "Checking...",
    update_up_to_date: "You are on the latest version",
    update_available: "New version ready",
    update_install: "Update Now",
    update_downloading: "Downloading & verifying...",
    update_retry: "Try Again",
    update_failed: "Could not check for updates.",

    isp_label: "Internet Provider (ISP)",
    isp_desc: "Pick your provider to apply calibrated defaults.",
    power_title: "Access Strength",
    power_desc: "Balanced fits most networks. Try Strong if blocked.",
    power_turbo: "Turbo",
    power_balanced: "Balanced",
    power_strong: "Strong",
    power_auto: "Auto-Find Fastest Setting",
    power_auto_desc: "Selects the fastest working mode on connect.",
    power_test_now: "Test Now",
    power_testing: "Testing...",
    compat_long: "Compatibility Mode",
    compat_long_desc: "Enable if sites load slowly or appear broken.",
    dns_title: "Secure DNS (DoH)",
    dns_desc: "Bypasses ISP DNS filtering securely.",
    dns_auto: "Auto",
    dns_ping: "Ping",
    dns_fastest: "Fastest",
    game_long_desc: "Enable if Roblox, Steam, or desktop games fail.",
    tun_badge: "TUN Active",
    proxy_badge: "Proxy Mode",
    store_long: "Store & Xbox",
    store_long_desc: "For Microsoft Store, Xbox and Windows apps.",
    captive_title: "Cafe / Hotel Wi-Fi Helper",
    captive_desc: "Checks public Wi-Fi networks with a login wall.",
    captive_btn: "Check",

    repair_title: "If Your Internet Stopped or Sites Won't Open",
    repair_desc: "One click clears broken network settings, stuck connections, and DNS cache.",
    repair_btn: "Repair Internet (Recommended)",
    repair_running: "Repairing...",
    repair_more: "Other Repair Options",
    repair_proxy_only: "Reset Proxy Setting Only",
    repair_clean_wfp: "Clean WFP / QUIC Rules",
    repair_verify_desc: "Checks Discord and general internet reachability.",
    repair_report: "Report Issue",
    repair_report_desc: "Send a privacy-masked report to the developer.",
    repair_diag: "Detailed System Scan",
    repair_diag_desc: "Engine, proxy, registry, and DNS checks.",
    repair_copy_diag: "Copy Report",

    adv_notice: "These settings are for advanced users. Leave on defaults if everything works.",
    adv_chunk: "Packet Split Size (Chunk)",
    adv_chunk_desc: "Fine-tuning for Balanced mode.",
    adv_ports: "Local Ports & Engine Command",
    adv_proxy_port: "Proxy",
    adv_pac_port: "PAC",
    adv_cli: "Engine command",
    adv_backup: "Settings Backup & Reset",
    adv_copy_json: "Copy JSON",
    adv_open_folder: "Data Folder",
    adv_reset: "Restore Defaults",
    adv_reset_confirm: "Are you sure? Click again",

    about_desc: "Local proxy, Wintun TUN, and DPI bypass for Windows. Traffic never leaves to a remote server.",
    about_privacy: "No telemetry. Logs stay in RAM; settings stay on disk. Updates are verified with Minisign.",
    about_engine: "Engine",
    about_version: "Version",
    about_admin: "Privilege",
    about_admin_yes: "Administrator",
    about_admin_no: "Limited",
    about_github: "GitHub Repo",
    about_website: "Website",

    logs_title: "Live Logs",
    logs_empty: "No entries yet.",
    logs_search: "Filter logs...",

    modal_firstrun_title: "Quick Setup Wizard",
    modal_firstrun_desc: "Pick your internet provider to apply recommended settings.",
    modal_firstrun_apply: "Apply & Connect",
    modal_issue_title: "Privacy-First Issue Report",
    modal_issue_desc: "No raw logs, usernames, or private IPs included.",
    modal_issue_site: "Affected site (optional)",
    modal_issue_body: "What happened? (min 10 chars)",
    modal_issue_included: "What Is Included",
    modal_issue_preview: "Preview",
    modal_issue_open: "Open Issue Page",
};

pub fn copy(lang: Lang) -> &'static Copy {
    if lang.is_tr() { &COPY_TR } else { &COPY_EN }
}
