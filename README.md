<div align="center">
  <img src="./app-icon.png" width="128" height="128" alt="LD FDPI logo" />
  <h1>LD FDPI</h1>
  <p><strong>Windows için yerel proxy + DPI bypass aracı.</strong><br/>
  Rust (Tauri v2) çekirdeği, React arayüzü ve gerçek <b>SpoofDPI 0.12.2</b> motoru.</p>
  <p>
    <a href="https://github.com/LilDosto/LD-FDPI/releases/latest">
      <img src="https://img.shields.io/badge/İndir-v1.0.0-2ea44f?style=for-the-badge&logo=windows" alt="Download" />
    </a>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%20%7C%2011-0078D6?style=for-the-badge&logo=windows" alt="Windows" />
    <img src="https://img.shields.io/badge/Security-Hardened-ef4444?style=for-the-badge&logo=shield" alt="Hardened" />
    <img src="https://img.shields.io/badge/License-MIT-10B981?style=for-the-badge" alt="MIT" />
  </p>
</div>

**Windows için yerel proxy + DPI bypass aracı.** Rust (Tauri v2) çekirdeği, React arayüzü ve gerçek **SpoofDPI 0.12.2** motoru ile Discord, tarayıcı ve HTTPS trafiğindeki SNI/DPI engellerini aşar. Trafik hiçbir uzak sunucuya gitmez.

> **Bu sürüm:** sadeleştirilmiş arayüz, "kur ve unut" otomasyonu (açılışta otomatik bağlanma + 15 sn'lik kendi kendini onarma), yönetici (UAC) manifestosu, UAC sormadan açılış için **Görev Zamanlayıcı + RL HIGHEST** ve sıfır güvenlik açığı hedefli sıkılaştırma.

---

## Kur ve unut

İlk kurulumda üç ayar **açık** gelir ve `%LOCALAPPDATA%\LD-FDPI\config.json` dosyasına yazılır:

1. **Windows açıldığında otomatik başlat** — Görev Zamanlayıcı'da `LD_FDPI_AutoStart` görevi, `RunLevel = HighestAvailable` ile oluşturulur. Böylece uygulama açılışta **UAC sormadan** yönetici olarak, sistem tepsisinde başlar.
2. **Uygulama açıldığında otomatik bağlan** — Rust, webview/React yüklenmeden `config.json`'daki son mod, DNS ve bypass ayarlarıyla motoru ve sistem proxy'sini başlatır.
3. **Pencere kapatılınca tepsiye küçült** — X'e basmak bağlantıyı kesmez.

Ek olarak **15 saniyelik supervisor** döngüsü motoru izler: süreç çökmüşse veya bilgisayar uykudan uyanmışsa kullanıcıya hata göstermeden motoru yeniden başlatır. Harici bir araç (Clash/v2rayN) proxy'yi ele geçirdiyse onunla kavga etmez.

`config.json` örneği:

```json
{
  "version": 1,
  "autoStart": true,
  "autoConnect": true,
  "minimizeToTray": true,
  "lanSharing": false,
  "connectionMode": "normal",
  "bypassMode": 1,
  "chunkSize": 8,
  "dohProvider": "cloudflare",
  "proxyPort": 8080,
  "pacPort": 8081
}
```

---

## Güvenlik sıkılaştırması

| Katman | Uygulama |
| :--- | :--- |
| **1. Ağ izolasyonu** | LAN kapalıyken motor **yalnızca `127.0.0.1`** dinler; açılışta LAN hiçbir zaman geri yüklenmez. LAN açıkken PAC sunucusu **sadece loopback / RFC1918 / link-local** peer'leri kabul eder; public IP'ler anında düşürülür. Güvenlik duvarı kuralı `remoteip=localsubnet`. PAC istekleri **4 KB** ve **5 sn** ile sınırlıdır (Slowloris/bellek koruması). |
| **2. Sidecar bütünlüğü** | `spoofdpi.exe` başlatılmadan önce **SHA-256** hesaplanır ve kodda gömülü resmî hash (`16a5c8…ea5e`) ile karşılaştırılır. Uyuşmazsa motor **kesinlikle çalıştırılmaz**; spawn öncesi tekrar doğrulanır. |
| **3. Komut enjeksiyonu** | Hiçbir yerde `cmd.exe` / `powershell.exe` yok. `netsh`/`schtasks` **System32 tam yolu** ile çağrılır (PATH/CWD ele geçirme engeli). IPC'den gelen mod, DNS, chunk ve portlar katı beyaz liste ile doğrulanır; serbest metin CLI argümanı kabul edilmez. |
| **4. EoP / dosya** | Görev yolu tırnaklanır ve doğrulanır; `config.json` ve sentinel JSON'ları **boyut sınırlı + tipli** ayrıştırılır (`deny_unknown_fields`, 64 KB). `LOCALAPPDATA` ve `System32` env değişkeninden değil **Win32 API**'den alınır. |
| **5. WebView** | CSP: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost`. Webview'e **sıfır capability** verilir; FS/shell/process/notification/opener yoktur. |
| **6. DNS + fail-safe** | Yalnızca **`-enable-doh`** kullanılır; `-dns-port` hiç gönderilmez, düz port-53 DNS'e düşülmez. Panic hook motoru PID ile öldürür, proxy/WinHTTP'yi geri yükler ve süreci sonlandırır. |
| **7. Rust** | `.unwrap()` / `.expect()` **sıfır**; tüm hatalar `Result`/`?`/`match` ile. `npm audit`: **0 vulnerability**, `cargo check`: temiz. |

Doğrulama: **16 statik güvenlik testi**, **7 canlı ağ güvenliği testi**, **24 GUI testi**, **12 self-test**. Ayrıntılar aşağıda.

---

## Arayüz

- **Bağlantı:** Ortada büyük **BAĞLAN / BAĞLANTIYI KES** düğmesi ve durum göstergesi. Altında yalnızca üç seçim: **Çalışma Modu**, **Bypass Gücü**, **DNS (DoH)**.
- **Ayarlar:** Otomatik başlatma, otomatik bağlanma, tepsiye küçültme ve LAN paylaşımı anahtarları. LAN açıkken yalnızca yerel IP:port, PAC adresi ve QR kod gösterilir.
- **Günlük:** Ana ekranı kalabalıklaştırmaz; üst çubuktaki **Günlük** düğmesiyle alttan açılan bir çekmecede tutulur.
- **Gelişmiş:** Portlar, gerçek motor komutu, tanılama ve acil proxy onarımı katlanır kutuda gizlidir.

### Çalışma modları

| Mod | Ne yapar |
| :--- | :--- |
| **Normal Mod** | WinINet sistem proxy'si: tarayıcılar, Discord ve günlük uygulamalar. |
| **Oyun Modu** | Ek olarak **WinHTTP** proxy'sini de ayarlar (Windows servisleri, oyun başlatıcıları). Yönetici izni gerektirir; mevcut bir kurumsal WinHTTP proxy'si varsa dokunmaz. |

> **Wintun notu:** SpoofDPI 0.12.2 kullanıcı alanında çalışan bir HTTP CONNECT proxy'sidir; TUN/Wintun sürücüsü içermez. Sahte bir "Wintun" anahtarı koymak yerine Oyun Modu, gerçekten uygulanan **sistem geneli (WinHTTP + WinINet)** modu olarak çalışır. UDP oyun sesi sistem proxy'sinden geçmez.

### Bypass gücü (gerçek `-window-size` değerleri)

| Ayar | SpoofDPI argümanı | Açıklama |
| :--- | :--- | :--- |
| **Turbo** | `-window-size 0` | ClientHello'yu 1. bayttan sonra böler (legacy SNI split). En düşük gecikme. |
| **Dengeli** | `-window-size 4/8/16` | Seçilen chunk boyutunda parçalar. Önerilen. |
| **Güçlü** | `-window-size 4` | Çok küçük parçalar; katı DPI. |

> SpoofDPI 0.12.2'de `--disorder`, `--mode` veya `--chunk-size` **yoktur**. Yalnızca gerçek bayraklar kullanılır: `-listen-addr`, `-listen-port`, `-dns-addr`, `-enable-doh`, `-window-size`, `-system-proxy=false`, `-silent`. `-dns-port` **bilerek kullanılmaz**: uygulama yalnızca şifreli DoH kullanır, düz port-53 DNS'e hiç düşmez.

### DoH sağlayıcıları

SpoofDPI, DoH adresini `https://<dns-addr>/dns-query` olarak kurar ve `-dns-addr` yalnızca IP kabul eder. IP sertifikası geçerli olan üç çözücü sunulur: **Cloudflare (1.1.1.1)**, **Google (8.8.8.8)**, **AdGuard (94.140.14.14)**. Quad9/OpenDNS IP tabanlı URL'de 502 döndürdüğü için kaldırıldı.

---

## Yönetici izni (UAC)

- Derlenen `LD-FDPI.exe` **`requireAdministrator`** manifestosu içerir; çift tıklandığında Windows UAC sorar.
- **Açılışta UAC sorulmaz:** `HKCU\...\Run` yerine Görev Zamanlayıcı kullanılır:
  ```bat
  schtasks /Create /TN "LD_FDPI_AutoStart" /TR "\"C:\...\ld-fdpi.exe\" --minimized" /SC ONLOGON /RL HIGHEST /DELAY 0000:20 /F
  ```
  Görev `HighestAvailable` olarak çalıştığı için logon sırasında UAC istemez. Ayar kapatıldığında görev silinir.
- Uygulama `--minimized` ile başlarsa pencere hiç gösterilmez; tepsi simgesine tıklanınca açılır.

> **GNU toolchain notu:** MinGW CRT kendi `asInvoker` manifestosunu gömer ve `ld` iki manifestoyu birleştirir; bu durumda Windows asInvoker'ı uygular. `npm run tauri build` sarmalayıcısı derleme sonrası `rcedit` ile manifest kaynağını tek `requireAdministrator` olarak değiştirir ve installer'ı bu düzeltilmiş exe ile yeniden paketler. **Doğrudan `npx tauri build` kullanmayın**; `npm run tauri build` kullanın.

---

## Nasıl çalışır?

```
Uygulamalar (Discord, Edge, Chrome, ...)
        │  Windows sistem proxy: 127.0.0.1:8080
        ▼
SpoofDPI 0.12.2 (127.0.0.1:8080)
        │  TLS ClientHello parçalama
        ▼
İnternet
```

- **Gerçek sağlık kontrolü:** Bağlantı, motor dinlemeye başladıktan ve proxy üzerinden `CONNECT discord.com:443` + gerçek TLS el sıkışması (SChannel, sertifika doğrulamalı) başarılı olduktan sonra kurulur.
- **Güvenli geri yükleme:** `ProxyEnable`, `ProxyServer`, `ProxyOverride`, `AutoConfigURL`, `AutoDetect` ve (kullanıldıysa) WinHTTP yedeklenir; kesme/çıkış/çökme sonrası aynen geri yazılır. Yedek yoksa kayıt defterine dokunulmaz.
- **Dirty-State Sentinel:** BSOD/elektrik kesintisi sonrası açılışta yedekten onarım.
- **Clash/v2rayN koruması:** Harici proxy değişikliği algılanırsa üzerine yazılmaz.
- **LAN paylaşımı:** Yalnızca açıkken motor `0.0.0.0` üzerinde dinler; tokio tabanlı, `Semaphore(50)` ile sınırlı PAC sunucusu telefon/tablet/konsol için `proxy.pac` servis eder. Peer'ler RFC1918 ile filtrelenir.

---

## Derleme

Gereksinimler: Node.js 20+, Rust (GNU toolchain), WebView2.

```bash
npm install
npm run setup:sidecar      # gerçek SpoofDPI 0.12.2 ikilisini indirir + SHA-256 doğrular
npm run icon:make          # public/logo.svg -> 1024x1024 app-icon.png
node scripts/tauri.js icon app-icon.png   # tüm .ico/.png/.icns/Store ikonları
npm run tauri build        # exe + NSIS installer (manifest rcedit ile düzeltilir)
```

Çıktılar:

- `.ld-fdpi-target/release/ld-fdpi.exe`
- `.ld-fdpi-target/release/bundle/nsis/LD FDPI_1.0.0_x64-setup.exe`

### Test

```bash
npm test                   # 16 statik/güvenlik testi: hash, CSP, capability, PAC limiti, UAC, supervisor
npm run test:gui           # 24 GUI testi: WebView2 IPC, BAĞLAN/KES, LAN, config, sessiz başlangıç
node scripts/security-e2e.mjs   # 7 canlı ağ testi: loopback, PAC 413/408, LAN rebind
npm run tauri build -- --no-bundle   # test için asInvoker derlemesi: LD_FDPI_NO_ADMIN=1 ekleyin
```

Test derlemesi:

```bash
LD_FDPI_NO_ADMIN=1 npm run tauri build -- --no-bundle
```

Bu, UAC istemeyen `asInvoker` bir exe üretir (manifest değiştirilmez); üretim derlemesi her zaman `requireAdministrator` içerir.

`--self-test` gerçek motoru geçici bir portta başlatır, proxy üzerinden TLS doğrular, registry yaz/oku/geri yükle ve config round-trip yapar (12 test).

`npm audit` → **0 vulnerability**; `cargo check` → temiz; Rust kaynaklarında `.unwrap()` / `.expect()` yoktur.

---

## Hazır çıktılar (`release/`)

- `LD FDPI_1.0.0_x64-setup.exe` — NSIS kurulumu (motor + WebView2Loader + yönetici manifestosu + yeni ikon).
- `LD-FDPI.exe` + `spoofdpi.exe` + `WebView2Loader.dll` — taşınabilir klasör; üç dosya birlikte taşınmalıdır.
- `LD-FDPI-portable.zip` — üç dosyanın paketlenmiş hâli (GitHub Releases için).
- İndirme: **https://github.com/LilDosto/LD-FDPI/releases/latest**

> Eski `C:\Program Files\LD FDPI` kurulumu eski/bozuk sürümdür. Yeni setup'ı **yönetici olarak** çalıştırıp üzerine kurun. İlk açılışta UAC onayı verin; sonraki Windows açılışlarında görev sayesinde UAC sorulmaz.

### Kaldırma

NSIS kaldırıcısı sırasıyla: uygulamayı kapatır → `--restore-only` ile proxy'yi yedekten geri yükler → `schtasks /Delete /TN LD_FDPI_AutoStart /F` ile görevi siler → motoru kapatır.

---

## Sorun giderme

| Belirti | Çözüm |
| :--- | :--- |
| UAC istemi gelmiyor | Exe `requireAdministrator` değilse `npm run tauri build` ile (rcedit'li) yeniden derleyin. |
| Açılışta başlamıyor | Ayarlar → otomatik başlatmayı kapatıp açın; Görev Zamanlayıcı'da `LD_FDPI_AutoStart` görünmeli. |
| "SpoofDPI motoru bulunamadı" | `npm run setup:sidecar`; dosya ~6 MB olmalı. |
| Port zaten kullanımda | Clash/v2rayN 8080'i tutuyor; Gelişmiş → port değiştirin. |
| discord.com doğrulanamıyor | Güçlü / 4 bayt deneyin. |
| İnternet kesildi | Tepsi → "Acil Proxy Onarımı" veya uygulamayı yeniden açın (Sentinel onarır). |

---

## Gizlilik

%100 yerel; telemetri yok. Arayüz günlükleri RAM'de tutulur. Motor logu `%LOCALAPPDATA%\LD-FDPI\spoofdpi.log`, proxy yedeği `sentinel_proxy_backup.json`, ayarlar `config.json`.

## Lisans

MIT
