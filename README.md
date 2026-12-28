<div align="center">

<img src="./public/logo.png" alt="LD FDPI Logo" width="88" height="88" />

# LD FDPI

**Windows 10/11 için 7/24 kesintisiz, hız kayıpsız yerel DPI bypass aracı • 24/7 local proxy, Wintun TUN & DPI bypass desktop app for Windows**

[![License: MIT](https://img.shields.io/badge/License-MIT-10B981?style=for-the-badge)](./LICENSE)
[![Version](https://img.shields.io/badge/Version-v1.8.27-0EA5E9?style=for-the-badge)](https://github.com/LilDosto/LD-FDPI/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=for-the-badge)](https://github.com/LilDosto/LD-FDPI/releases/latest)
[![Stack](https://img.shields.io/badge/Stack-Tauri%20v2%20%7C%20Rust%20%7C%20Go%20%7C%20React%2018-F97316?style=for-the-badge)](https://v2.tauri.app)

[🇹🇷 Türkçe](#-türkçe) • [🇬🇧 English](#-english) • [📦 Releases](https://github.com/LilDosto/LD-FDPI/releases/latest) • [🏗 Mimari / Architecture](./docs/ARCHITECTURE.md)

</div>

> **Not / Note:** Bu proje eğitim ve kişisel kullanım içindir; bulunduğunuz ülkenin yasalarına ve hizmet koşullarına uymak kullanıcının sorumluluğundadır. • Intended for educational and personal use; users are responsible for complying with local laws and terms of service.

---

## 🇹🇷 Türkçe

**LD FDPI**, Windows 10/11 x64 üzerinde trafiği uzak VPN sunucularına göndermek yerine yerel `127.0.0.1` HTTP/TLS proxy veya **Wintun TUN (`LD-TUN`)** arayüzü üzerinden ClientHello parçalama ve Akıllı DoH ile yönlendiren, **Tauri v2 + Rust + Go** tabanlı 7/24 masaüstü DPI bypass aracıdır.

### Öne Çıkan Özellikler

- **Sabit Dikey Arayüz (`400 × 740`):** Tüm çözünürlük ve DPI ölçeklerinde aynı oranda açılan sade arayüz; tek kartta 3 yatay anahtar (**Oyun Modu**, **Uyumluluk Modu**, **Mağaza ve Xbox**), üst barda canlı gecikme (`ms`) rozeti, yan yana **Bağlantıyı Test Et** ve **Onar** düğmeleri.
- **4 Sekmeli Ayarlar:** **Genel**, **Bağlantı**, **Onarım** (tek kartta onarım, canlı test ve gizli tanılama araçları) ve **Gelişmiş** (paket parçalama boyutu, yerel portlar, yedek/sıfırlama).
- **SpoofDPI 1.5.3 + Wintun TUN Motoru:** SHA-256 doğrulamalı yerel sidecar (`spoofdpi.exe`) ve resmi `wintun.dll` doğrulaması. Desteklenen ortamlarda Oyun Modu **Wintun TUN** ile çalışır; gerektiğinde otomatik **WinINet + WinHTTP** proxy moduna düşer.
- **Xbox, Microsoft Store & Oyun CDN Desteği:**
  - `WinHTTP` `[::1]` baypas düzeltmesi (`0x80070057` indirme hatası giderildi) ve eski bozuk WinHTTP ayarını otomatik onarma.
  - Xbox, Game Pass, Microsoft Store, Steam, Epic, Riot, Battle.net, EA ve Ubisoft indirme/oturum açma alan adları için doğrudan (bypass) geçiş.
  - Dar kapsamlı ve geri alınabilir **Mağaza ve Xbox (UWP loopback)** izin yönetimi (`Microsoft.WindowsStore`, `XboxIdentityProvider`, `AAD.BrokerPlugin`, `AccountsControl`, `CloudExperienceHost`, `ContentDeliveryManager`).
- **Akıllı DoH & Türkiye İSS Profilleri:** TurkNet, Superonline, Türk Telekom, Kablonet, Vodafone ve Millenicom profilleri; Cloudflare, Google ve AdGuard DoH sunucuları arasında otomatik hız ölçümü ve ağ değişiminde önbellek temizliği.
- **7/24 Dayanıklılık & Güvenli Kapanış:** Görev Zamanlayıcısı (`LD_FDPI_AutoStart`), `KILL_ON_JOB_CLOSE` Job Object, `RunOnce --cleanup-stale`, uyku/uyanma (`WM_POWERBROADCAST`) kurtarma, 15 sn supervisor ve üçüncü parti proxy'lere dokunmayan sentinel geri yükleme.
- **Tek Tıkla Ağ Onarımı & İmzalı Güncelleme:** Bozuk proxy, DNS, WFP ve Wintun kalıntılarını temizleyen onarım merkezi; Minisign imza doğrulamalı Tauri updater.
- **Sıfır Telemetri & TR/EN Dil Desteği:** Tüm ayarlar yalnızca `%LOCALAPPDATA%\LD-FDPI` altında saklanır; anlık Türkçe / İngilizce arayüz geçişi.

### Kurulum

1. [Releases](https://github.com/LilDosto/LD-FDPI/releases/latest) sayfasından **`LD-FDPI_1.8.27_x64-setup.exe`** dosyasını indirin ve yönetici olarak çalıştırın (Windows 10 22H2 / Windows 11 x64).
2. İsteğe bağlı SHA-256 doğrulama (`SHA256SUMS.txt` dosyası release ekindedir):
   ```powershell
   Get-FileHash .\LD-FDPI_1.8.27_x64-setup.exe -Algorithm SHA256
   ```
3. Windows SmartScreen uyarısı normaldir (ücretsiz açık kaynak olduğu için Authenticode sertifikası yoktur; updater paketleri **Minisign** ile imzalıdır).
4. Zorla kapatma sonrasında sistem proxy'si takılı kalırsa manuel temizleme:
   ```powershell
   & "C:\Program Files\LD FDPI\ld-fdpi.exe" --restore-only
   ```

### Kaynaktan Derleme

Gereksinimler: Windows 10/11 x64, Node.js 20+, Rust stable (MSVC), Go 1.24+, Visual Studio C++ Build Tools, WebView2 Runtime.

```powershell
npm ci
npm run check:rust                 # Rust tip/derleme kontrolü
node scripts/cargo.js test --lib   # Rust birim testleri (23 test)
cd engine-spoofdpi && go test ./... && cd ..
npm run build                      # Frontend üretim paketi
npm test                           # Uçtan uca doğrulama paketi (24 kontrol)
npm run tauri -- build             # NSIS kurulum paketi
```

---

## 🇬🇧 English

**LD FDPI** is a 24/7 Windows 10/11 x64 DPI bypass desktop application built with **Tauri v2, Rust, Go, and React 18**. Instead of routing your connection through remote VPN servers, it splits TLS ClientHello packets locally via a `127.0.0.1` proxy or **Wintun TUN (`LD-TUN`)** with Smart DoH.

### Key Features

- **Fixed Portrait UI (`400 × 740`):** Consistent sizing across all resolutions and DPI scales, 3 horizontal quick toggles in a single card (**Game Mode**, **Compatibility Mode**, **Store & Xbox**), top-bar latency (`ms`) badge, and side-by-side **Test Connection** / **Repair** actions.
- **4-Tab Settings:** **General**, **Connection**, **Repair** (unified repair, live connectivity check, and tucked-away diagnostics), and **Advanced** (chunk size, local ports, backup/reset).
- **SpoofDPI 1.5.3 + Wintun TUN Engine:** SHA-256-verified sidecar (`spoofdpi.exe`) and official `wintun.dll` integrity check, with automatic fallback from **Wintun TUN** to **WinINet + WinHTTP** proxy mode.
- **Xbox, Microsoft Store & Game CDN Compatibility:**
  - Fixed WinHTTP `[::1]` bypass syntax (`0x80070057` download error) with automatic self-healing for legacy broken entries.
  - Direct bypasses for Xbox, Game Pass, Microsoft Store, Steam, Epic, Riot, Battle.net, EA, and Ubisoft CDNs and auth hosts.
  - Narrow, reversible **Store & Xbox (UWP loopback)** exemptions auto-synced on connect.
- **Smart DoH & ISP Presets:** Benchmarks Cloudflare, Google, and AdGuard DoH resolvers, invalidates cache on network changes, and includes Turkey ISP presets.
- **24/7 Resilience & Crash-Safe Restore:** Task Scheduler (`LD_FDPI_AutoStart`), `KILL_ON_JOB_CLOSE` Job Object, `RunOnce --cleanup-stale`, `WM_POWERBROADCAST` wake recovery, 15s supervisor, and sentinel proxy backups that never overwrite third-party proxies.
- **1-Click Repair & Signed Updates:** Full network repair center, Minisign-verified Tauri updater, zero telemetry, and instant TR/EN switching.

### Installation

1. Download **`LD-FDPI_1.8.27_x64-setup.exe`** from [Releases](https://github.com/LilDosto/LD-FDPI/releases/latest) and run it as Administrator (Windows 10 22H2 / Windows 11 x64).
2. Optional integrity check using `SHA256SUMS.txt` attached to the release:
   ```powershell
   Get-FileHash .\LD-FDPI_1.8.27_x64-setup.exe -Algorithm SHA256
   ```
3. Windows SmartScreen may warn because the open-source binary has no Authenticode certificate; updater payloads are signed with **Minisign**.
4. Manual recovery if a forced shutdown ever leaves a proxy behind:
   ```powershell
   & "C:\Program Files\LD FDPI\ld-fdpi.exe" --restore-only
   ```

### Build from Source

```powershell
npm ci
npm run check:rust                 # Rust compile check
node scripts/cargo.js test --lib   # Rust unit tests (23 tests)
cd engine-spoofdpi && go test ./... && cd ..
npm run build                      # Production Vite bundle
npm test                           # Verification suite (24 checks)
npm run tauri -- build             # NSIS Windows installer
```

---

## 📁 Proje Yapısı / Repository Layout

```text
LD-FDPI/
├── src/                  # React 18 + Tailwind arayüzü (App.jsx, SettingsView, i18n)
├── src-tauri/            # Tauri v2 + Rust çekirdeği (proxy_sentinel, winhttp, uwp, wintun, wfp, updater)
│   ├── binaries/         # SHA-256 doğrulamalı SpoofDPI 1.5.3 sidecar ve wintun.dll
│   ├── licenses/         # Üçüncü parti lisans bildirimleri
│   └── nsis/             # Kurulum/kaldırma güvenli temizlik kancaları (hooks.nsh)
├── engine-spoofdpi/      # Özelleştirilmiş SpoofDPI 1.5.3 + Wintun TUN Go motoru ve testleri
├── scripts/              # Sürüm senkronu, derleme, manifest yaması, checksum ve verify-all.mjs
├── docs/                 # Teknik mimari dokümantasyonu (ARCHITECTURE.md)
└── .github/workflows/    # GitHub Actions CI & imzalı release hattı
```

## 📚 Belgeler / Documentation

- [Teknik Mimari / Architecture](./docs/ARCHITECTURE.md)
- [Güvenlik Politikası / Security Policy](./SECURITY.md)
- [Gizlilik Politikası / Privacy Policy](./PRIVACY.md)
- [Katkı Rehberi / Contributing](./CONTRIBUTING.md)
- [Lisans / License](./LICENSE) (MIT)

---

## Other Projects by LilDosto

- **[Velavox](https://github.com/LilDosto/Velavox)** — Lightweight, end-to-end encrypted desktop voice, video & chat app built with Rust + Tauri v2 (Zero Electron, 60 FPS screen share, Double Ratchet v3 & OpenMLS). [Website](https://ttmadethat.shop/velavox/) · [Releases](https://github.com/LilDosto/Velavox/releases/latest)
