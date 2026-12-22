/**
 * Turkish ISP bypass presets calibrated for LD FDPI's SpoofDPI engine.
 */
export const ISP_PROFILES = [
  {
    id: "auto",
    name: "Otomatik (Önerilen)",
    nameEn: "Automatic (Recommended)",
    tier: "auto",
    descTr: "Ağa göre en hızlı DoH ve çalışan bypass profilini otomatik belirler.",
    descEn: "Automatically picks the fastest DoH resolver and working bypass profile.",
    preset: { bypassMode: 1, chunkSize: 4, dohProvider: "auto", quicBlock: false },
  },
  {
    id: "turknet",
    name: "TurkNet",
    nameEn: "TurkNet",
    tier: "light",
    descTr: "Hafif SNI bölme + Cloudflare DoH ile minimum gecikme.",
    descEn: "Light SNI split + Cloudflare DoH for minimal latency.",
    preset: { bypassMode: 0, chunkSize: 4, dohProvider: "cloudflare", quicBlock: false },
  },
  {
    id: "superonline",
    name: "Turkcell Superonline",
    nameEn: "Turkcell Superonline",
    tier: "heavy",
    descTr: "Güçlü parçalama + QUIC (UDP/443) uyumluluk filtresi + Cloudflare DoH.",
    descEn: "Strong fragmentation + QUIC (UDP/443) filter + Cloudflare DoH.",
    preset: { bypassMode: 2, chunkSize: 4, dohProvider: "cloudflare", quicBlock: true },
  },
  {
    id: "turktelekom",
    name: "Türk Telekom",
    nameEn: "Türk Telekom",
    tier: "heavy",
    descTr: "Güçlü parçalama + QUIC (UDP/443) filtresi ile sıkı SNI denetimini aşar.",
    descEn: "Strong fragmentation + QUIC (UDP/443) filter for strict SNI filtering.",
    preset: { bypassMode: 2, chunkSize: 4, dohProvider: "cloudflare", quicBlock: true },
  },
  {
    id: "kablonet",
    name: "Kablonet / Türksat",
    nameEn: "Kablonet / Türksat",
    tier: "heavy",
    descTr: "Güçlü parçalama + Google DoH + QUIC (UDP/443) uyumluluğu.",
    descEn: "Strong fragmentation + Google DoH + QUIC (UDP/443) compatibility.",
    preset: { bypassMode: 2, chunkSize: 4, dohProvider: "google", quicBlock: true },
  },
  {
    id: "vodafone",
    name: "Vodafone Ev / Mobil",
    nameEn: "Vodafone Home / Mobile",
    tier: "mid",
    descTr: "Dengeli 4 bayt parçalama + Cloudflare DoH.",
    descEn: "Balanced 4-byte fragmentation + Cloudflare DoH.",
    preset: { bypassMode: 1, chunkSize: 4, dohProvider: "cloudflare", quicBlock: false },
  },
  {
    id: "millenicom",
    name: "Millenicom",
    nameEn: "Millenicom",
    tier: "heavy",
    descTr: "Güçlü parçalama + Cloudflare DoH.",
    descEn: "Strong fragmentation + Cloudflare DoH.",
    preset: { bypassMode: 2, chunkSize: 4, dohProvider: "cloudflare", quicBlock: false },
  },
  {
    id: "custom",
    name: "Özel / Manuel",
    nameEn: "Custom / Manual",
    tier: "custom",
    descTr: "Aşağıdaki bypass gücü, chunk ve DoH ayarlarını elle yönetin.",
    descEn: "Control bypass strength, chunk size, and DoH settings manually below.",
    preset: null,
  },
];

export function findIspProfile(id) {
  return ISP_PROFILES.find((item) => item.id === id) || ISP_PROFILES[0];
}
