/**
 * Classifies raw Rust/OS/engine errors into user-friendly TR/EN guidance and
 * one-click contextual recovery actions.
 */
export function explainError(rawError, lang = "tr") {
  const msg = String(rawError || "");
  const lower = msg.toLowerCase();
  const tr = lang === "tr";

  if (!msg) return null;

  if (
    lower.includes("port") ||
    lower.includes("10048") ||
    lower.includes("address already in use") ||
    lower.includes("kullanımda") ||
    lower.includes("boşaltılamadı")
  ) {
    return {
      title: tr ? "Yerel port başka bir uygulama tarafından kullanılıyor" : "Local port is busy",
      hint: tr
        ? "Başka bir proxy (Clash/v2rayN) veya takılı kalmış bir süreç aynı portu tutuyor olabilir. Portları değiştirebilir ya da Tek Tıkla Onarım çalıştırabilirsiniz."
        : "Another proxy or a leftover process is holding this port. Change ports or run One-Click Repair.",
      actions: ["repair", "ports", "report"],
    };
  }

  if (
    lower.includes("yönetici") ||
    lower.includes("admin") ||
    lower.includes("erişim engellendi") ||
    lower.includes("access is denied") ||
    lower.includes("privilege")
  ) {
    return {
      title: tr ? "Yönetici (UAC) yetkisi gerekiyor" : "Administrator permission required",
      hint: tr
        ? "WinHTTP, Wintun TUN veya Görev Zamanlayıcı işlemleri yükseltilmiş yetki ister. Uygulamayı yönetici olarak başlatın."
        : "WinHTTP, Wintun TUN, and logon task actions require elevated rights. Relaunch as Administrator.",
      actions: ["repair", "report"],
    };
  }

  if (lower.includes("wintun") || lower.includes("tun adaptör")) {
    return {
      title: tr ? "Wintun TUN sürücüsü hazırlanamadı" : "Wintun TUN could not be initialized",
      hint: tr
        ? "Tam Ağ Onarımı ile eski sanal adaptör ve rotaları temizleyip Normal veya Proxy tabanlı Oyun Modunu deneyebilirsiniz."
        : "Run Full Network Repair to clear stale TUN routes/adapters and retry.",
      actions: ["repair", "report"],
    };
  }

  if (
    lower.includes("dns") ||
    lower.includes("doh") ||
    lower.includes("502") ||
    lower.includes("timed out") ||
    lower.includes("timeout")
  ) {
    return {
      title: tr ? "DoH / DNS çözümleme zaman aşımı" : "DoH / DNS lookup timed out",
      hint: tr
        ? "Seçili DoH sunucusu veya ağ geçidi yanıt vermedi. En hızlı DoH çözücüsünü ölçebilir veya Otomatik Bypass testi çalıştırabilirsiniz."
        : "The active DoH resolver timed out. Benchmark DNS resolvers or run Auto-Bypass test.",
      actions: ["autoBypass", "repair", "report"],
    };
  }

  if (
    lower.includes("sha-256") ||
    lower.includes("bulunamadı") ||
    lower.includes("başlatılamadı") ||
    lower.includes("antivir") ||
    lower.includes("defender")
  ) {
    return {
      title: tr ? "Motor ikilisi çalıştırılamadı" : "Engine binary could not be started",
      hint: tr
        ? "Windows Defender veya bir güvenlik yazılımı `spoofdpi.exe` dosyasını engelliyor olabilir; istisna ekleyin veya Ağı Onar'ı deneyin."
        : "Windows Defender or antivirus software may be blocking spoofdpi.exe.",
      actions: ["repair", "report"],
    };
  }

  if (
    lower.includes("tls") ||
    lower.includes("handshake") ||
    lower.includes("el sıkışma") ||
    lower.includes("discord") ||
    lower.includes("reset")
  ) {
    return {
      title: tr ? "ISS DPI filtresi el sıkışmayı kesti" : "ISP DPI blocked the TLS handshake",
      hint: tr
        ? "Mevcut parçalama modu bu ağ için hafif kalmış olabilir. Otomatik Bypass testi ile hattınıza uygun profili bulabilirsiniz."
        : "Your current split mode may be too light for this ISP. Run Auto-Bypass Test to find the right preset.",
      actions: ["autoBypass", "repair", "report"],
    };
  }

  return {
    title: tr ? "Bağlantı hatası" : "Connection error",
    hint: null,
    actions: ["repair", "report"],
  };
}
