# LD FDPI — Teknik Mimari

## 1. Katmanlar

- **Arayüz (`src/`):** React 18 + Tailwind CSS, tüm çözünürlük ve DPI ölçeklerinde sabit dikey `400 × 740` pencere. Ana ekranda tek kartta 3 yatay anahtar (**Oyun Modu**, **Uyumluluk Modu**, **Mağaza ve Xbox**), üst barda canlı gecikme (`ms`) rozeti, yan yana **Bağlantıyı Test Et** / **Onar** düğmeleri ve 4 ikonlu alt gezinme bulunur. [SettingsView.jsx](src/components/SettingsView.jsx) 4 sekmeli ayarları (**Genel**, **Bağlantı**, **Onarım**, **Gelişmiş**), [NetworkRepairPanel.jsx](src/components/NetworkRepairPanel.jsx) tek kartlı onarım/test/tanılama merkezini, [engineArgs.js](src/utils/engineArgs.js) saf yardımcıları ve [tauriBridge.js](src/utils/tauriBridge.js) `invoke` sarmalayıcısı + DOMPurify süzgecini içerir. Simülasyon/mock dalı yoktur; Tauri dışında açık hata verir.
- **Ayarlar (`src-tauri/src/config.rs`):** `%LOCALAPPDATA%\LD-FDPI\config.json` (`version: 6`); `autoStart`, `autoConnect`, `minimizeToTray`, `autoOptimize`, `captiveAssistant` varsayılan olarak `true`; `language` (`"tr" | "en"`), `ispProfile`, `chunkSize` (`2 | 4 | 8 | 16`), `bypassMode` (`0..=2`), `dohProvider` kalıcıdır. Eski config JSON dosyalarındaki miras alanlar (`vpnAutoConnect`, `wfpDnsBlock`) deserializasyon öncesi ayıklanır ve sürüm `< 6` profilleri tek seferde "7/24 kur ve unut" varsayılanlarına geçirilir.
- **Otomatik başlatma (`src-tauri/src/autostart.rs`):** Program Files dışı dizinler (`is_admin_protected_dir`) reddedildikten sonra Görev Zamanlayıcısı XML kaydı (`LD_FDPI_AutoStart`, `LogonTrigger` `PT3S` gecikme, `HighestAvailable`, `DisallowStartIfOnBatteries=false`, `StopIfGoingOnBatteries=false`, `ExecutionTimeLimit=PT0S`, `RunOnlyIfNetworkAvailable=false`, `RestartOnFailure` 1 dk × 5; XML başarısız olursa `/SC ONLOGON /RL HIGHEST /DELAY 0000:05` fallback).
- **Durum & komutlar (`src-tauri/src/lib.rs`):** `AppState` → `Runtime` + `AppConfig` + `PacHandle` + dinamik tepsi menüsü (`TrayMenuItems`). Uzun işler `spawn_blocking`; UI `get_status` ile 2,5 sn'de bir hafif durum okur. Windows kapanış/oturum kapatma sinyallerinde (`WM_QUERYENDSESSION`/`WM_ENDSESSION` + `SetConsoleCtrlHandler` + `RunEvent::Exit`) motor, TUN ve sistem proxy'si güvenle temizlenir.
- **Motor (`src-tauri/src/engine.rs` & `engine-spoofdpi/`):** Özel derlenmiş **SpoofDPI 1.5.3 + Wintun TUN (`LD-TUN`)** sidecar'ı (exe dizini → `binaries/` → yalnızca debug derlemede manifest dizini). PE + SHA-256 (`2170f90c597eb0be01b4d8e2524c283295d7012c433899031cb1914772916d16`) doğrulama, `--https-auto` uyarlamalı merdiven + hedefli chunk (`--https-chunk-size`), IP adresli DoH (`--dns-addr`, `--dns-mode https`, `--dns-cache`), `--policy-auto`, Oyun Modunda `--app-mode tun --auto-configure-network`, 10 dakikalık DoH önbelleği ve ağ değişiminde `invalidate_doh_cache()`, hızlı fiziksel arayüz kontrolü (`physical_network_up()`).
- **WFP Uyumluluk (`src-tauri/src/wfp_killswitch.rs`):** İsteğe bağlı dinamik oturumlu (`FWPM_SESSION_FLAG_DYNAMIC`) FDPI QUIC/UDP-443 uyumluluk katmanı (`enable_fdpi_quic_block` / `disable_fdpi_quic_block`) ve eski kalıcı kuralları açılışta temizleyen `disable_killswitch()`.
- **Sistem proxy (`src-tauri/src/proxy_sentinel.rs`):** Tam yedek (`ProxyEnable`, `ProxyServer`, `ProxyOverride`, `AutoConfigURL`, `AutoDetect`), Xbox/Game Pass/Microsoft Store/oyun CDN'leri ve giriş alan adları için doğrudan geçiş (`PROXY_OVERRIDE_LIST`), PAC/WPAD'i devre dışı bırakma, `InternetSetOptionW` + `WM_SETTINGCHANGE`, yedek yoksa üçüncü parti yerel proxy'lere dokunmama, `RunOnce` (`LD_FDPI_StaleCleanup`) kendini iyileştirme ve WinHTTP bayrağı.
- **WinHTTP (`src-tauri/src/winhttp.rs`):** Oyun Modu proxy yedeğinde ve Eduroam Modunda yalnızca mevcut ayar doğrudan bağlantı ("Direct access") veya LD FDPI'ın kendi önceki loopback kaydı (`is_ld_fdpi_loopback_dump`, eski bozuk `;::1;` sözdizimini otomatik onarır) ise `%SystemRoot%\System32\netsh.exe winhttp set proxy`; `bypass-list` içinde IPv6 loopback köşeli parantezle `[::1]` yazılır (`0x80070057` / `ERROR_INVALID_PARAMETER` önlenir) ve Xbox/Microsoft Store/oyun CDN alan adları doğrudan geçer; geri yüklemede `reset proxy`.
- **UWP muafiyeti (`src-tauri/src/uwp.rs`):** Microsoft Store, Xbox (`GamingApp`, `GamingServices`, `XboxIdentityProvider`, `AAD.BrokerPlugin`, `AccountsControl`, `CloudExperienceHost`, `ContentDeliveryManager`) ve seçili oyun/mesajlaşma paketleri için dar kapsamlı ve geri alınabilir `CheckNetIsolation LoopbackExempt` yönetimi; bağlantı sırasında `ensure_scoped_exemptions_synced()` eksik paketleri otomatik eşitler.
- **PAC (`src-tauri/src/pac_server.rs`):** `0.0.0.0:<port>`, tokio, `Semaphore(50)`, RFC1918 + `.local` + `.localhost` + `.internal` + eğitim alan adları + oyun CDN'leri + Windows Delivery + NCSI için `DIRECT`; `GET /` adresinde mobil kurulum HTML sayfası ve durdurma/kapanışta kısa süreli `switch_to_direct()` (`max-age=0`).

## 2. "Kur ve unut" (7/24 kesintisiz) akışı

1. `run()` açılmadan önce `hunt_zombie_processes()` + eski WFP/QUIC/Wintun temizliği + `run_startup_sentinel_check()`.
2. `config.json` okunur, normalize/migrate edilir, yazılır; açılışta `lan_sharing` her zaman `false` yapılır.
3. `autostart::apply(auto_start)` Görev Zamanlayıcısı XML görevini oluşturur/siler.
4. `setup`:
   - `--minimized`/`--autostart` yoksa pencere gösterilir (`tauri.conf.json` içinde `visible: false` başlar).
   - `auto_connect` ise **React'ten önce** erken açılış döngüsü fiziksel ağ hazır olana dek (`physical_network_up()`, 30 sn / 3 sn aralık) bekleyip `do_start` çağırır ve `degraded` fallback başladıysa ağ gelince tam bağlantıya yükseltir.
   - `lan_sharing` açılışta başlatılmaz (kullanıcı oturum içinde açar).
   - 15 sn'lik 7/24 supervisor başlatılır.
5. Supervisor her turda: `desired_connected`, uykudan uyanma (`woke > 25 sn`), yerel IP değişikliği (Wi-Fi/Ethernet geçişi → `invalidate_doh_cache()` + yeniden bağlanma), çocuk süreç, sistem proxy'sinin LD FDPI'dan sapması ve ~60 sn'de bir (veya `degraded` durumda her turda) canlı bağlantı probu. Hata durumunda `do_restart` → `do_start` ile kurtarır; pencere gizliyken ağ açık kalıp kurtarma başarısız olursa tepsiden anti-spam uyarı balonu gönderir.

## 3. Bağlanma akışı

1. Config doğrulanır; zombi `spoofdpi` süreçleri temizlenir.
2. Oyun Modunda (ve LAN kapalıyken) yönetici + SHA-256 doğrulamalı `wintun.dll` mevcutsa 3 strateji profili önce **Wintun TUN (`LD-TUN`)** modunda denenir; üçü de başarısız olursa otomatik olarak **Oyun Proxy (WinHTTP + WinINet)** fallback'ine geçilir.
3. Proxy modunda port boşluğu test edilir, `spoofdpi.exe` başlatılır ve 8 sn içinde loopback/LAN portunu dinlemesi beklenir.
4. Proxy üzerinden `discord.com:443` ve `www.cloudflare.com:443` TLS probu çalıştırılır.
5. Başarılıysa WinINet (ve gerekiyorsa WinHTTP) yazılır, watchdog + Job Object (`KILL_ON_JOB_CLOSE`) bağlanır.

Herhangi bir adım başarısızsa çocuk süreç öldürülür ve sistem proxy'sine dokunulmaz; kısmi yazma olduysa `restore_system_proxy(true)` ile geri alınır.

## 4. Geri yükleme

- Normal kesme ve OS kapanışı: yalnızca `dirty_sentinel = true` ve `ProxyServer` hâlâ LD FDPI'ın yazdığı değer ise geri yüklenir; başka araç (`Clash`, `v2rayN`, `Fiddler`) değiştirdiyse veya aktif kirli oturum yoksa dokunulmaz.
- Zorla: tam ağ onarımı / kaldırma / çökme sonrası (`--restore-only`, `--cleanup-stale`); WinHTTP, WFP, Wintun, MTU ve UWP muafiyetleri de temizlenir.
- Yedek yoksa veya oturum temizse: hiçbir yazma yapılmaz (`noBackup` / `alreadyClean`).

## 5. UAC manifestosu

- `src-tauri/windows-app-manifest.xml`: `requestedExecutionLevel level="requireAdministrator"`, Common Controls v6, DPI ve long path.
- `build.rs`: `tauri_build::WindowsAttributes::app_manifest(...)`.
- **GNU ld sorunu:** MinGW CRT kendi `asInvoker` manifestosunu gömer; iki `RT_MANIFEST` birleşir ve Windows `asInvoker`'ı uygular. `scripts/patch-manifest.mjs`, `rcedit` ile exe'nin manifest kaynağını tek `requireAdministrator` olarak değiştirir.
- `scripts/tauri.js`: `build --no-bundle` → `rcedit` → `tauri bundle`. `LD_FDPI_NO_ADMIN=1` test derlemesinde bu adım atlanır.

## 6. Kaldırma

`src-tauri/nsis/hooks.nsh` → `taskkill ld-fdpi.exe` & `spoofdpi.exe` → `ld-fdpi.exe --restore-only` (veya exe silinmişse HKCU `127.0.0.1:` yedeği) → `RunOnce` temizliği → `schtasks /Delete /TN LD_FDPI_AutoStart /F` → LAN firewall kuralları + `ipconfig /flushdns`.

## 7. Test kapsamı

- `npm test` (`scripts/verify-all.mjs`, **24 kontrol**): SpoofDPI 1.5.3 + Wintun DLL SHA-256 & Authenticode, CLI bayrak uyumu, IP-SAN DoH doğrulaması, Tauri v2 güvenlik/capability kontrolü, mock yokluğu, Rust/JS PAC eşliği, sentinel güvenliği, **canlı proxy TLS el sıkışması**, TR/EN sözlük eşliği, scriptler, "Kur ve unut" v6 varsayılanları, UAC/`RL HIGHEST`, otomatik bağlantı + 15 sn supervisor, hash pin + `shell`/`.unwrap()` yokluğu, PAC limitleri, CSP & panic hook, Eduroam modu, Smart DoH/LTO, sürüm tutarlılığı, logo entegrasyonu, captive portal asistanı, saf FDPI, kapanış temizliği ve BypaxDPI entegrasyonu.
- `node scripts/cargo.js test --lib`: Rust çekirdeği birim testleri (config, sentinel HKCU round-trip, WinHTTP locale ayrıştırma, PAC HTML/rate-limit, autostart path koruması, Job Object sonlandırma, Wintun/WFP/Eduroam/UWP doğrulamaları).
- `go test ./...` (`engine-spoofdpi/`): Go motoru ve `dpisim` düşman DPI testleri.
- `npm run test:gui`: WebView2 arayüz ve IPC akışı kontrolü.
- `ld-fdpi.exe --self-test`: kurulu uygulama uçtan uca duman testi.

## 8. Güvenlik sıkılaştırması

- **Ağ:** LAN kapalıyken `127.0.0.1`; LAN açıkken `0.0.0.0` + RFC1918 peer filtresi; PAC 4 KB/5 sn + rate limit; firewall `remoteip=localsubnet`; açılışta LAN zorla kapalı.
- **Sidecar & Wintun:** SpoofDPI 1.5.3 SHA-256 pin (`2170f90c…16d16`) ve Wintun 0.14.1 SHA-256 pin (`e5da8447…afce`) + WireGuard LLC Authenticode doğrulaması; spawn öncesi tekrar kontrol, uyuşmazsa hard fail.
- **Süreç:** `@tauri-apps/plugin-shell` yok; `netsh`/`schtasks`/`ipconfig`/`curl` `%SystemRoot%\System32` tam yolu; URL açılışı `%WINDIR%\explorer.exe` üzerinden de-elevate; katı config whitelist.
- **Dosya:** config/sentinel 64 KB + typed serde; atomik `.tmp` + `.bak` yazım; `LOCALAPPDATA`/`System32` Win32 API'den.
- **WebView:** katı CSP + yalnızca `updater:default` capability + prototip dondurma.
- **Fail-safe:** panic hook motoru PID ile öldürür, TUN/MTU/WFP/proxy'yi geri yükler, exit(1).
- **Rust:** `.unwrap()`/`.expect()` yok; `cargo check` temiz.

## 9. Logo / ikon

`assets/branding/ld-fdpi-logo-source.png` → `npm run icon:make` → `app-icon.png` (1024) + `public/logo.png` (512) → `node scripts/tauri.js icon app-icon.png` → `src-tauri/icons/*` (ico/png/icns). `tauri.conf.json` `bundle.icon`, exe/installer/tepsi ve arayüz bu logoyu kullanır.

## 10. Eduroam Modu

- **Algılama:** `netsh wlan show interfaces` → SSID / arayüz / kimlik doğrulama; `is_eduroam` = SSID içinde `eduroam`.
- **Bağlantı:** `netsh wlan connect name=eduroam` (yalnızca kayıtlı Windows profili). 802.1X kimlik bilgileri uygulamaya girmez.
- **MTU:** Wi-Fi IPv4 MTU 1400; `eduroam_mtu_backup.json` ile çökme güvenli yedek; duruş/çökme/açılışta geri yükleme.
- **Proxy:** `eduroam`, WinHTTP + WinINet kapsamına girer (`is_system_wide`). PAC'ta `*.edu`, `*.edu.tr`, `*.ac.uk`, `eduroam.org` ve özel IP'ler `DIRECT`.
- **Tanılama:** SSID, 802.1X, MTU, `discord.com:443`, `discord.media:443/2087`, IPv4 öncelikli UDP/STUN.
- **Sınır:** Kurum güvenlik duvarı aşılmaz; Discord sesi UDP (19294-19344 / 50000-50100) HTTP proxy'den geçmez.

## 11. Performans

- Smart DoH: 3 sağlayıcı × 3 paralel TCP, medyan, 10 dk cache.
- PAC: `set_nodelay(true)`, `Cache-Control: public, max-age=3600` (durdurmada `no-store, max-age=0`).
- Süreç: `ABOVE_NORMAL_PRIORITY_CLASS`.
- Derleme: `opt-level=3`, `lto="fat"`, `codegen-units=1`, `panic="abort"`, `strip=true`.
- Geçiş kilidi (`TRANSITION`), supervisor `probe_local_port`, log ring buffer 150, pencere gizliyken UI timer duraklatma.
