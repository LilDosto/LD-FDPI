import { useEffect, useRef, useState } from "react";
import { Check, ShieldCheck, Sparkles, Wifi, X } from "lucide-react";
import { ISP_PROFILES } from "../utils/ispProfiles";

export default function FirstRunModal({
  open,
  lang = "tr",
  initialIsp = "auto",
  onApply,
  onSkip,
}) {
  const [selectedIsp, setSelectedIsp] = useState(initialIsp || "auto");
  const [busy, setBusy] = useState(false);
  const prevFocusRef = useRef(null);
  const panelRef = useRef(null);
  const onSkipRef = useRef(onSkip);
  const busyRef = useRef(busy);
  onSkipRef.current = onSkip;
  busyRef.current = busy;

  useEffect(() => {
    setSelectedIsp(initialIsp || "auto");
  }, [initialIsp]);

  useEffect(() => {
    if (!open) return;
    prevFocusRef.current = document.activeElement;
    panelRef.current?.focus();
    const selector =
      'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
    const onKeyDown = (e) => {
      if (e.key === "Escape") {
        if (!busyRef.current) {
          e.stopPropagation();
          onSkipRef.current();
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
  const picked = ISP_PROFILES.find((item) => item.id === selectedIsp) || ISP_PROFILES[0];

  const handleApply = async (connectNow) => {
    setBusy(true);
    try {
      await onApply(picked, connectNow);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-3"
      role="dialog"
      aria-modal="true"
      aria-label={tr ? "İlk Kurulum Sihirbazı" : "First-Run Setup"}
      onClick={() => {
        if (!busy) onSkip();
      }}
    >
      <div
        ref={panelRef}
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-[372px] max-h-[86vh] flex flex-col overflow-hidden rounded-2xl border border-cyan-400/30 bg-slate-900 shadow-2xl"
      >
        <div className="shrink-0 flex items-start justify-between gap-3 px-5 pt-5 pb-3 border-b border-slate-800/80">
          <div className="flex items-center gap-2.5">
            <img src="/logo.png" alt="LD FDPI" className="w-9 h-9 rounded-xl shadow-md" />
            <div>
              <h2 className="text-sm font-bold text-slate-100">
                {tr ? "LD FDPI Hızlı Kurulum" : "LD FDPI Quick Setup"}
              </h2>
              <p className="text-[11px] text-slate-400">
                {tr
                  ? "İnternet sağlayıcınızı seçin; en uygun bypass profili otomatik uygulansın."
                  : "Pick your ISP so the best bypass preset is applied automatically."}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onSkip}
            disabled={busy}
            aria-label={tr ? "Kapat" : "Close"}
            className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 hover:text-slate-100 disabled:opacity-50"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4">
          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-3 space-y-1.5 text-[11px] text-slate-300">
            <div className="flex items-center gap-2 text-cyan-300 font-semibold">
              <ShieldCheck className="w-4 h-4 shrink-0" />
              {tr ? "7/24 Güvenli & Telemetrisiz Mimari" : "24/7 Safe & Zero-Telemetry"}
            </div>
            <p className="text-slate-400 leading-relaxed">
              {tr
                ? "Trafik uzak sunucuya gitmez. Ani elektrik kesintisi veya kapanışta RunOnce + Windows kapatma kancaları sistem proxy ayarlarınızı otomatik geri yükler."
                : "Traffic never leaves to a remote server. Sudden power loss or shutdown restores your Windows proxy automatically via shutdown hooks + RunOnce."}
            </p>
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-200">
              <Wifi className="w-3.5 h-3.5 text-cyan-400" />
              {tr ? "İnternet Sağlayıcınız (İSS)" : "Your Internet Provider (ISP)"}
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
              {ISP_PROFILES.filter((p) => p.id !== "custom").map((item) => {
                const active = selectedIsp === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => setSelectedIsp(item.id)}
                    className={`text-left px-3 py-2 rounded-xl border transition-all flex items-start justify-between gap-2 ${
                      active
                        ? "border-cyan-400/60 bg-cyan-500/15 text-slate-100"
                        : "border-slate-800 bg-slate-950/50 text-slate-300 hover:border-slate-700"
                    }`}
                  >
                    <div className="min-w-0">
                      <div className="text-xs font-semibold truncate">
                        {tr ? item.name : item.nameEn}
                      </div>
                      <div className="text-[10px] text-slate-400 line-clamp-2 mt-0.5">
                        {tr ? item.descTr : item.descEn}
                      </div>
                    </div>
                    {active && <Check className="w-3.5 h-3.5 text-cyan-300 shrink-0 mt-0.5" />}
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="shrink-0 flex flex-col sm:flex-row gap-2 px-5 py-3.5 border-t border-slate-800/80 bg-slate-900/95">
          <button
            type="button"
            onClick={() => handleApply(true)}
            disabled={busy}
            className="flex-1 flex items-center justify-center gap-2 py-2.5 px-3 rounded-xl bg-cyan-500/20 hover:bg-cyan-500/30 border border-cyan-400/50 text-xs font-semibold text-cyan-100 disabled:opacity-60"
          >
            <Sparkles className="w-4 h-4" />
            {busy
              ? tr ? "Uygulanıyor..." : "Applying..."
              : tr ? "Uygula ve Bağlan" : "Apply & Connect"}
          </button>
          <button
            type="button"
            onClick={() => handleApply(false)}
            disabled={busy}
            className="py-2.5 px-3 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-xs font-semibold text-slate-200 disabled:opacity-60"
          >
            {tr ? "Yalnızca Kaydet" : "Save Only"}
          </button>
          <button
            type="button"
            onClick={onSkip}
            disabled={busy}
            className="py-2.5 px-3 rounded-xl border border-slate-800 text-xs text-slate-400 hover:text-slate-200 disabled:opacity-60"
          >
            {tr ? "Atla" : "Skip"}
          </button>
        </div>
      </div>
    </div>
  );
}
