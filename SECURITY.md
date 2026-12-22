# Güvenlik Politikası / Security Policy

## Desteklenen sürümler / Supported versions

| Sürüm / Version | Destek / Supported |
|---|---|
| 1.8.x | ✅ |
| 1.7.x ve öncesi / & earlier | ❌ |

## Güvenlik açığı bildirimi / Reporting a vulnerability

**Türkçe:**
Lütfen güvenlik açıklarını **herkese açık issue olarak açmayın**.
GitHub deposunun **Security → Advisories** bölümünden özel olarak bildirin:
- Depo: <https://github.com/LilDosto/LD-FDPI/security>
- Etkilenen sürümü, yeniden üretim adımlarını ve olası etkiyi ekleyin.

**English:**
Please do **not** report security vulnerabilities as public issues.
Submit a private report via GitHub Security Advisories:
- Repository: <https://github.com/LilDosto/LD-FDPI/security>
- Include the affected version, reproduction steps, and potential impact.

## Kapsam / Scope

- FDPI QUIC/WFP uyumluluk kurallarının atlatılması veya kalıcı kilit bırakması (WFP filter bypass or leftover locks)
- Proxy sentinel'in ölü proxy bırakması veya üçüncü parti proxy'yi ezmesi (Proxy sentinel leaving stale loopback proxies or overwriting third-party proxies)
- Updater Minisign imza doğrulamasının atlatılması (Updater signature verification bypass)
- Path traversal, komut enjeksiyonu, ayrıcalık yükseltme (Path traversal, command injection, privilege escalation)
- Hassas anahtar/token sızıntısı (Secret/token leakage)

## Bilinen tasarım sınırları / Known design boundaries

- Authenticode kod imzası yoktur; Windows SmartScreen uyarısı görülebilir. (No Authenticode signing; SmartScreen warning is expected.)
- Normal ve Eduroam modları sistem proxy'sini (`WinINet` / `WinHTTP`) kullanan uygulamaları kapsar; Oyun Modu desteklenen ortamlarda `wintun.dll` üzerinden Wintun TUN (`LD-TUN`) kullanır ve başarısız olursa otomatik Oyun Proxy moduna düşer.
- Windows Sandbox, host proxy politikası nedeniyle desteklenmez.

## Yanıt süreci / Response process

- Bildirimler 72 saat içinde değerlendirilir. / Reports are triaged within 72 hours.
- Düzeltme yayınlanana kadar ayrıntılar gizli tutulur. / Details remain private until a fix is released.
