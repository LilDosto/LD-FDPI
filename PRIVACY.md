# Gizlilik Politikası / Privacy Policy — LD FDPI

## Türkçe
- **Sıfır telemetri:** LD FDPI hiçbir kullanım istatistiği, ziyaret edilen alan adı, DNS sorgu geçmişi veya kimlik bilgisi toplamaz ve dış sunuculara göndermez.
- **Yerel çalışma:** Tüm ayarlar, proxy/MTU/WFP/TUN durum yedekleri ve loglar yalnızca `%LOCALAPPDATA%\LD-FDPI` dizininde cihazınızda saklanır.
- **Dış ağ bağlantıları:** Uygulama yalnızca açık kullanıcı eylemi veya bağlantı doğrulaması kapsamında şu uç noktalara istek gönderir:
  - Seçtiğiniz DoH (DNS-over-HTTPS) çözücüsü (`1.1.1.1`, `8.8.8.8`, `94.140.14.14`),
  - Bağlantı ve TLS doğrulama hedefleri (`discord.com`, `example.com`, `www.cloudflare.com`),
  - Captive portal ve Eduroam tanılama hedefleri (yalnızca ilgili araçlar çalıştırıldığında: `www.msftconnecttest.com`, `connectivitycheck.gstatic.com`, `discord.media`, `stun.l.google.com:19302`),
  - Minisign imza doğrulamalı güncelleme kontrolü (`https://ttmadethat.shop/ld-fdpi/latest.json`).
- **Sorun raporu:** "Sorun Bildir" aracı kullanıcı adınızı, gizli anahtarları, tokenları ve yerel IP'leri maskeleyerek yalnızca sizin manuel kopyalayacağınız veya tarayıcıda açacağınız yerel bir metin üretir; otomatik olarak hiçbir yere yüklemez.

## English
- **Zero telemetry:** LD FDPI collects no analytics, visited domains, DNS history, or user identifiers and never phones home.
- **Local storage:** All configuration, proxy/MTU/WFP/TUN state backups, and logs stay strictly on your device inside `%LOCALAPPDATA%\LD-FDPI`.
- **Outgoing network connections:** Outbound probes are restricted to your configured DNS-over-HTTPS resolver (`1.1.1.1`, `8.8.8.8`, `94.140.14.14`), TLS/connectivity checks (`discord.com`, `example.com`, `www.cloudflare.com`), on-demand captive/Eduroam diagnostics (`www.msftconnecttest.com`, `connectivitycheck.gstatic.com`, `discord.media`, `stun.l.google.com:19302`), and Minisign-verified update checks (`https://ttmadethat.shop/ld-fdpi/latest.json`).
- **Issue reports:** The privacy-safe Issue Report generator redacts Windows usernames, secrets, and private IPs into a local snippet for manual copying or opening a pre-filled issue in your browser; nothing is uploaded automatically.
