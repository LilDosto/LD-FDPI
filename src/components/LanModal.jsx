import { useEffect, useRef, useState } from "react";
import { AlertTriangle, Check, Copy, Maximize2, Smartphone, X } from "lucide-react";
import { QRCodeSVG } from "qrcode.react";
import { copyToClipboard } from "../utils/clipboard";

const PLATFORM_GUIDES = {
  ios: {
    label: "iOS",
    tr: [
      "Ayarlar -> Wi-Fi yolunu açın ve bağlı ağın yanındaki (i) simgesine dokunun.",
      "En altta Proxy Ayarla -> Otomatik (PAC) seçip yukarıdaki PAC URL'yi yapıştırın.",
      "Gerekirse Manuel sekmesine geçerek Sunucu ve Port alanlarını ayrı ayrı girin.",
    ],
    en: [
      "Open Settings -> Wi-Fi and tap the (i) icon next to your active network.",
      "Tap Configure Proxy -> Automatic and paste the PAC URL above.",
      "If an app ignores PAC, switch to Manual and enter Server & Port separately.",
    ],
  },
  android: {
    label: "Android",
    tr: [
      "Ayarlar -> İnternet/Wi-Fi -> bağlı ağa uzun basıp Ağı Düzenle / Gelişmiş'e girin.",
      "Proxy: Otomatik yapılandırma (PAC) seçip PAC adresini yapıştırın.",
      "Desteklemeyen cihazlarda Proxy: El ile (Manuel) seçip Sunucu ve Portu girin.",
    ],
    en: [
      "Open Settings -> Wi-Fi, tap edit/gear on the connected network -> Advanced.",
      "Set Proxy to Auto-Config (PAC) and paste the PAC URL above.",
      "If unavailable, pick Manual and enter Host and Port separately.",
    ],
  },
  console: {
    label: "PS5 / Xbox",
    tr: [
      "Ağ Ayarları -> İnternet Bağlantısını Kur -> Wi-Fi/LAN üzerinden Gelişmiş Ayarlar'a girin.",
      "Proxy Sunucusu: Kullan seçeneğini açın (konsollar genellikle PAC desteklemez).",
      "Manuel sekmesindeki Sunucu (IP) ve Port değerlerini girip kaydedin.",
    ],
    en: [
      "Go to Network Settings -> Set Up Internet Connection -> Advanced Settings.",
      "Enable Proxy Server -> Use (consoles typically require Manual Host & Port).",
      "Enter the Host IP and Port shown in the Manual tab.",
    ],
  },
  tv: {
    label: "Smart TV",
    tr: [
      "TV Ağ Ayarları -> Bağlı ağ -> Proxy Ayarları yolunu açın.",
      "HTTP Proxy'yi El ile / Manuel yapıp Sunucu IP ve Portunu girin.",
      "PC'de LD FDPI'ı kapattığınızda TV'de Proxy'yi Kapalı/Yok yapmayı unutmayın.",
    ],
    en: [
      "Open TV Network Settings -> active network -> Proxy Settings.",
      "Switch HTTP Proxy to Manual and enter Host IP and Port.",
      "Remember to disable Proxy on the TV if you stop LD FDPI on your PC.",
    ],
  },
};

export default function LanModal({
  open,
  lang = "tr",
  pacUrl,
  manualProxy,
  gameModeActive = false,
  firewallWarn = null,
  onClose,
}) {
  const [tab, setTab] = useState("pac");
  const [platform, setPlatform] = useState("ios");
  const [enlarged, setEnlarged] = useState(false);
  const [copied, setCopied] = useState(null);
  const prevFocusRef = useRef(null);
  const panelRef = useRef(null);
  const onCloseRef = useRef(onClose);
  const enlargedRef = useRef(enlarged);
  onCloseRef.current = onClose;
  enlargedRef.current = enlarged;

  useEffect(() => {
    if (!open) return;
    prevFocusRef.current = document.activeElement;
    panelRef.current?.focus();
    const selector =
      'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
    const onKeyDown = (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        if (enlargedRef.current) {
          setEnlarged(false);
        } else {
          onCloseRef.current();
        }
        return;
      }
      if (e.key === "Tab" && panelRef.current) {
        const nodes = Array.from(panelRef.current.querySelectorAll(selector)).filter(
          (el) => el.offsetParent !== null
        );
        if (nodes.length === 0) {
          e.preventDefault();
          panelRef.current.focus();
          return;
        }
        const first = nodes[0];
        const last = nodes[nodes.length - 1];
        if (e.shiftKey) {
          if (document.activeElement === first || document.activeElement === panelRef.current) {
            e.preventDefault();
            last.focus();
          }
        } else if (document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      prevFocusRef.current?.focus?.();
    };
  }, [open]);

  if (!open) return null;

  const tr = lang === "tr";
  const [hostPart = "127.0.0.1", portPart = "18080"] = String(manualProxy || "").split(":");
  const setupUrl = pacUrl.replace(/\/proxy\.pac(\?.*)?$/i, "/");

  const copyValue = async (key, value) => {
    const ok = await copyToClipboard(value);
    setCopied(ok ? key : "err");
    setTimeout(() => setCopied(null), 1600);
  };

  const guide = PLATFORM_GUIDES[platform] || PLATFORM_GUIDES.ios;

  return (
    <div
      className="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
      aria-label={tr ? "LAN Paylaşım Kılavuzu" : "LAN Sharing Guide"}
      onClick={onClose}
    >
      <div
        ref={panelRef}
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md max-h-[85vh] flex flex-col overflow-hidden rounded-2xl border border-slate-700 bg-slate-900 shadow-2xl"
      >
        <div className="shrink-0 flex items-start justify-between gap-3 px-5 pt-5 pb-3 border-b border-slate-800/80">
          <div className="flex items-center gap-2">
            <Smartphone className="w-4 h-4 text-emerald-400 shrink-0" />
            <div>
              <h2 className="text-sm font-bold text-slate-100">
                {tr ? "Diğer Cihazlardan Bağlanma" : "Connect Other Devices"}
              </h2>
              <p className="text-[10px] text-slate-400">
                {tr
                  ? "Telefon, tablet ve konsollarla aynı Wi-Fi üzerinden paylaşın (yalnızca RFC1918 yerel ağa açıktır)."
                  : "Share over local Wi-Fi with phones, tablets, and consoles (restricted to RFC1918 peers)."}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={tr ? "Kapat" : "Close"}
            className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 hover:text-slate-100"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-3">
          {gameModeActive && (
            <div className="rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-[10px] text-amber-200 leading-relaxed">
              {tr
                ? "Not: LAN paylaşımı etkinken Oyun Modu, diğer cihazların bağlanabilmesi için Wintun TUN yerine HTTP/WinHTTP Proxy üzerinden çalışır."
                : "Note: While LAN sharing is active, Game Mode runs over HTTP/WinHTTP Proxy instead of Wintun TUN so LAN peers can connect."}
            </div>
          )}

          {firewallWarn && (
            <div className="rounded-xl border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-[10px] text-rose-200 leading-relaxed flex items-start gap-2">
              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <span>{firewallWarn}</span>
            </div>
          )}

          <div className="grid grid-cols-2 gap-2">
            <button
              type="button"
              aria-pressed={tab === "pac"}
              onClick={() => setTab("pac")}
              className={`py-2 rounded-xl border text-xs font-semibold ${
                tab === "pac"
                  ? "border-cyan-400/50 bg-cyan-500/15 text-cyan-200"
                  : "border-slate-800 bg-slate-950/50 text-slate-400"
              }`}
            >
              {tr ? "Otomatik PAC (Önerilen)" : "Auto PAC (Recommended)"}
            </button>
            <button
              type="button"
              aria-pressed={tab === "manual"}
              onClick={() => setTab("manual")}
              className={`py-2 rounded-xl border text-xs font-semibold ${
                tab === "manual"
                  ? "border-cyan-400/50 bg-cyan-500/15 text-cyan-200"
                  : "border-slate-800 bg-slate-950/50 text-slate-400"
              }`}
            >
              {tr ? "Manuel Proxy" : "Manual Proxy"}
            </button>
          </div>

          {tab === "pac" ? (
            <div className="space-y-3">
              <div className="flex flex-col items-center gap-2 rounded-2xl border border-slate-800 bg-slate-950/70 p-4">
                <button
                  type="button"
                  onClick={() => setEnlarged(true)}
                  aria-label={tr ? "QR Kodunu Büyüt" : "Enlarge QR code"}
                  className="group relative rounded-xl bg-white p-3 transition-transform hover:scale-[1.02]"
                >
                  <QRCodeSVG value={setupUrl} size={148} level="M" />
                  <span className="mt-1.5 flex items-center justify-center gap-1 text-[10px] font-semibold text-slate-700">
                    <Maximize2 className="w-3 h-3" />
                    {tr ? "Tam Ekran QR (Kurulum Sayfası)" : "Enlarge QR (Setup Page)"}
                  </span>
                </button>
                <div className="w-full flex items-center justify-between gap-2 rounded-xl bg-slate-900 border border-slate-800 px-3 py-2">
                  <code className="text-[11px] font-mono text-cyan-300 truncate">{pacUrl}</code>
                  <button
                    type="button"
                    onClick={() => copyValue("pac", pacUrl)}
                    aria-label={tr ? "PAC URL kopyala" : "Copy PAC URL"}
                    className="shrink-0 text-slate-400 hover:text-white"
                  >
                    {copied === "pac" ? (
                      <Check className="w-4 h-4 text-emerald-400" />
                    ) : (
                      <Copy className="w-4 h-4" />
                    )}
                  </button>
                </div>
              </div>

              <div className="rounded-xl border border-rose-500/25 bg-rose-500/10 px-3 py-2 text-[10px] text-rose-200 leading-relaxed">
                {tr
                  ? "PC'de LD FDPI kapatıldığında telefondaki tarayıcı/uygulamalar önbellek nedeniyle takılırsa Wi-Fi'ı kapatıp açın."
                  : "If a phone stalls after stopping LD FDPI on your PC due to PAC caching, toggle Wi-Fi off and on."}
              </div>
            </div>
          ) : (
            <div className="space-y-2.5">
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                <div className="rounded-xl bg-slate-950/70 border border-slate-800 p-2.5 flex items-center justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[10px] text-slate-400">{tr ? "Sunucu (Host)" : "Server (Host)"}</div>
                    <code className="text-xs font-mono text-blue-300 break-all">{hostPart}</code>
                  </div>
                  <button
                    type="button"
                    onClick={() => copyValue("host", hostPart)}
                    aria-label={tr ? "Sunucu IP kopyala" : "Copy Host IP"}
                    className="shrink-0 p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200"
                  >
                    {copied === "host" ? (
                      <Check className="w-3.5 h-3.5 text-emerald-400" />
                    ) : (
                      <Copy className="w-3.5 h-3.5" />
                    )}
                  </button>
                </div>
                <div className="rounded-xl bg-slate-950/70 border border-slate-800 p-2.5 flex items-center justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[10px] text-slate-400">Port</div>
                    <code className="text-xs font-mono text-blue-300">{portPart}</code>
                  </div>
                  <button
                    type="button"
                    onClick={() => copyValue("port", portPart)}
                    aria-label={tr ? "Port kopyala" : "Copy Port"}
                    className="shrink-0 p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200"
                  >
                    {copied === "port" ? (
                      <Check className="w-3.5 h-3.5 text-emerald-400" />
                    ) : (
                      <Copy className="w-3.5 h-3.5" />
                    )}
                  </button>
                </div>
              </div>

              <div className="rounded-xl bg-slate-950/55 border border-slate-800 px-3 py-2 flex items-center justify-between gap-2">
                <code className="text-xs font-mono text-slate-300">{manualProxy}</code>
                <button
                  type="button"
                  onClick={() => copyValue("manual", manualProxy)}
                  className="flex items-center gap-1 px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-[10px] text-slate-200"
                >
                  {copied === "manual" ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                  {copied === "manual" ? (tr ? "Kopyalandı" : "Copied") : (tr ? "Birleşik Kopyala" : "Copy Both")}
                </button>
              </div>

              <div className="rounded-xl border border-rose-500/25 bg-rose-500/10 px-3 py-2 text-[10px] text-rose-200 leading-relaxed">
                {tr
                  ? "Dikkat: PC'deki LD FDPI kapatılırsa manuel proxy girilmiş cihazın interneti, proxy ayarı Yok/Kapalı yapılana kadar kesilir."
                  : "Warning: While Manual Proxy is configured on a peer device, stopping LD FDPI on PC stops its internet until reset to None."}
              </div>
            </div>
          )}

          <div className="rounded-xl border border-slate-800 bg-slate-950/50 p-3 space-y-2">
            <div className="flex flex-wrap gap-1.5">
              {Object.entries(PLATFORM_GUIDES).map(([id, item]) => (
                <button
                  key={id}
                  type="button"
                  aria-pressed={platform === id}
                  onClick={() => setPlatform(id)}
                  className={`px-2 py-1 rounded-lg border text-[10px] font-semibold ${
                    platform === id
                      ? "border-cyan-400/50 bg-cyan-500/15 text-cyan-200"
                      : "border-slate-800 bg-slate-900 text-slate-400 hover:text-slate-200"
                  }`}
                >
                  {item.label}
                </button>
              ))}
            </div>
            <ol className="list-decimal list-inside space-y-1 text-[10.5px] text-slate-300 leading-relaxed">
              {(tr ? guide.tr : guide.en).map((step, i) => (
                <li key={i}>{step}</li>
              ))}
            </ol>
          </div>
        </div>

        <div className="shrink-0 px-5 py-3 border-t border-slate-800/80 bg-slate-900/95 flex justify-end">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-200"
          >
            {tr ? "Kapat" : "Close"}
          </button>
        </div>
      </div>

      {enlarged && (
        <div
          className="fixed inset-0 z-[60] bg-slate-950/92 backdrop-blur-md flex flex-col items-center justify-center p-6 gap-4"
          onClick={(e) => {
            e.stopPropagation();
            setEnlarged(false);
          }}
        >
          <div className="rounded-2xl bg-white p-5 shadow-2xl" onClick={(e) => e.stopPropagation()}>
            <QRCodeSVG value={setupUrl} size={236} level="M" />
          </div>
          <code className="text-xs font-mono text-cyan-300 bg-slate-900 border border-slate-700 rounded-lg px-3 py-1.5">
            {setupUrl}
          </code>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              setEnlarged(false);
            }}
            className="text-xs text-slate-300 underline underline-offset-4 hover:text-white"
          >
            {tr ? "Kapatmak için dokunun (ESC)" : "Tap or press ESC to close"}
          </button>
        </div>
      )}
    </div>
  );
}
