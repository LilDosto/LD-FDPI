# LD FDPI — Teknik Mimari

## 1. Katmanlar

- **Arayüz (`src/`):** React 18 + Tailwind. `src/utils/engineArgs.js` saf yardımcılar (CLI argümanları, PAC, Tauri tespiti), `src/utils/tauriBridge.js` ise `invoke` sarmalayıcısı ve DOMPurify süzgeci. Simülasyon/mock dalı yoktur; Tauri yoksa açık hata verir.
- **Ayarlar (`src-tauri/src/config.rs`):** `%LOCALAPPDATA%\LD-FDPI\config.json`; `autoStart`, `autoConnect`, `minimizeToTray` varsayılan olarak `true`. Webview yüklenmeden Rust tarafından okunur.
- **Otomatik başlatma (`src-tauri/src/autostart.rs`):** `schtasks /Create /TN LD_FDPI_AutoStart /SC ONLOGON /RL HIGHEST /DELAY 0000:20 /F`. `HKCU\...\Run` kullanılmaz; `requireAdministrator` bir exe oradan UAC'siz başlayamaz.
- **Durum & komutlar (`src-tauri/src/lib.rs`):** `AppState` → `Runtime` + `AppConfig` + `PacHandle`. Uzun işler `spawn_blocking`; UI `get_status` ile 2,5 sn'de bir hafif durum okur.
- **Motor (`src-tauri/src/engine.rs`):** SpoofDPI 0.12.2 sidecar'ı (exe dizini → `binaries/` → manifest), PE + ≥1.5 MB doğrulama, gerçek bayraklar, port bekleme, CONNECT + SChannel TLS probu.
- **Sistem proxy (`src-tauri/src/proxy_sentinel.rs`):** Tam yedek (ProxyEnable, ProxyServer, ProxyOverride, AutoConfigURL, AutoDetect), PAC/WPAD'i devre dışı bırakma, `InternetSetOptionW` + `WM_SETTINGCHANGE`, yedek yoksa no-op, dış değişiklik koruması, WinHTTP bayrağı.
- **WinHTTP (`src-tauri/src/winhttp.rs`):** Oyun Modu'nda yalnızca mevcut ayar "Direct access" ise `netsh winhttp set proxy`; geri yüklemede `reset proxy`.
- **PAC (`src-tauri/src/pac_server.rs`):** `0.0.0.0:<port>`, tokio, `Semaphore(50)`, RFC1918 + `.local` için DIRECT.

## 2. "Kur ve unut" akışı

1. `run()` açılmadan önce `run_startup_sentinel_check()` + zombi temizliği.
2. `config.json` okunur, normalize edilir, yazılır.
3. `autostart::apply(auto_start)` görevi oluşturur/siler.
4. `setup`:
   - `--minimized`/`--autostart` yoksa pencere gösterilir (config'te `visible:false`).
   - `auto_connect` ise **React'ten önce** bir iş parçacığı `do_start` çağırır.
   - `lan_sharing` ise PAC sunucusu arka planda başlatılır.
   - 15 sn'lik supervisor başlatılır.
5. Supervisor her turda: `desired_connected`, `connecting`, çocuk süreç, sistem proxy yönlendirmesi ve uyanma (`sleep > 45 sn`) kontrolü. Gerekiyorsa `do_restart`/`do_start`; hata olursa 30 sn backoff.

## 3. Bağlanma akışı

1. Config doğrulanır; zombi `spoofdpi` süreçleri öldürülür.
2. Port boş mu? (gerçek bind testi)
3. Sidecar spawn + log; 8 sn içinde dinlemezse/çıkarsa hata (log tail'i ile).
4. Proxy üzerinden `discord.com:443` ve `www.cloudflare.com:443` TLS probu (retry'lı).
5. Başarılıysa WinINet proxy'si yazılır; Oyun Modu'nda WinHTTP de denenir.
6. State güncellenir, watchdog kurulur.

Herhangi bir adım başarısızsa çocuk süreç öldürülür ve sistem proxy'sine dokunulmaz; kısmi yazma olduysa `restore_system_proxy(true)` ile geri alınır.

## 4. Geri yükleme

- Normal kesme: yalnızca `dirty_sentinel = true` ve `ProxyServer` hâlâ bizim yazdığımız değer ise geri yüklenir; başka araç değiştirdiyse dokunulmaz.
- Zorla: acil onarım / kaldırma / çökme sonrası; WinHTTP de sıfırlanır.
- Yedek yoksa veya oturum temizse: hiçbir yazma yapılmaz (`noBackup` / `alreadyClean`).

## 5. UAC manifestosu

- `src-tauri/windows-app-manifest.xml`: `requestedExecutionLevel level="requireAdministrator"`, Common Controls v6, DPI ve long path.
- `build.rs`: `tauri_build::WindowsAttributes::app_manifest(...)`.
- **GNU ld sorunu:** MinGW CRT kendi `asInvoker` manifestosunu gömer; iki RT_MANIFEST birleşir ve Windows asInvoker'ı uygular. `scripts/patch-manifest.mjs`, `rcedit` ile exe'nin manifest kaynağını tek `requireAdministrator` olarak değiştirir.
- `scripts/tauri.js`: `build --no-bundle` → `rcedit` → `tauri bundle`. `LD_FDPI_NO_ADMIN=1` test derlemesinde bu adım atlanır.

## 6. Kaldırma

`nsis/hooks.nsh` → `taskkill ld-fdpi.exe` → `ld-fdpi.exe --restore-only` → `schtasks /Delete /TN LD_FDPI_AutoStart /F` → `taskkill spoofdpi.exe`.

## 7. Test kapsamı

- `npm test` (16): sidecar SHA-256 + `-v`, CLI bayrak eşleşmesi, DoH listesi, CSP/IPC, simülasyon yokluğu, PAC eşliği, sentinel güvenliği, **canlı TLS**, i18n, config varsayılanları, UAC/`RL HIGHEST`, 15 sn supervisor, **hash pin + shell/unwrap yokluğu**, **PAC 4 KB/5 sn/peer filtresi**, **sıfır capability + panic hook**.
- `npm run test:gui` (24): WebView2 IPC, sade arayüz, BAĞLAN/KES, LAN rebind, config.json, autostart uyarısı, `--minimized` + auto-connect + gizli pencere.
- `node scripts/security-e2e.mjs` (7): LAN kapalı loopback, LAN açık erişim, PAC 200/413/408, LAN kapatınca geri dönüş.
- `ld-fdpi.exe --self-test` (12): motor + registry + WinHTTP bayrağı + config round-trip.

## 8. Güvenlik sıkılaştırması

- **Ağ:** LAN kapalıyken `127.0.0.1`; LAN açıkken `0.0.0.0` + RFC1918 peer filtresi; PAC 4 KB/5 sn; firewall `remoteip=localsubnet`; açılışta LAN zorla kapalı.
- **Sidecar:** SHA-256 pin (`16a5c8…ea5e`), spawn öncesi tekrar doğrulama; uyuşmazsa hard fail.
- **Süreç:** shell yok; `netsh`/`schtasks` System32 tam yolu; `schtasks /TR` tırnaklı; katı config whitelist.
- **Dosya:** config/sentinel 64 KB + typed serde; `LOCALAPPDATA`/`System32` Win32 API'den.
- **WebView:** katı CSP + sıfır capability.
- **DNS:** yalnızca DoH (`-enable-doh`, `-dns-port` yok).
- **Fail-safe:** panic hook motoru PID ile öldürür, proxy/WinHTTP'yi geri yükler, exit(1).
- **Rust:** `.unwrap()`/`.expect()` yok; `npm audit` 0; `cargo check` temiz.

## 9. Logo / ikon

`public/logo.svg` (vektör) → `npm run icon:make` → `app-icon.png` (1024) → `node scripts/tauri.js icon app-icon.png` → `src-tauri/icons/*` (ico/png/icns/Store). `tauri.conf.json` `bundle.icon` bu dosyaları gösterir; tray `default_window_icon()` kullanır.
