import { useEffect, useRef, useState } from "react";
import { Check, ClipboardCopy, ExternalLink, FileWarning, ShieldAlert, Trash2, X } from "lucide-react";
import { invokeTauri } from "../utils/tauriBridge";
import { ISP_PROFILES } from "../utils/ispProfiles";
import { copyToClipboard } from "../utils/clipboard";

const DRAFT_KEY = "ld_fdpi_issue_draft_v1";

function loadDraft(defaultIsp) {
  try {
    const raw = localStorage.getItem(DRAFT_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    return {
      category: parsed.category || "connect",
      isp: parsed.isp || defaultIsp || "auto",
      site: parsed.site || "",
      description: parsed.description || "",
    };
  } catch {
    return null;
  }
}

export default function ReportIssueModal({
  open,
  lang = "tr",
  defaultIsp = "auto",
  onClose,
}) {
  const [category, setCategory] = useState(() => loadDraft(defaultIsp)?.category || "connect");
  const [isp, setIsp] = useState(() => loadDraft(defaultIsp)?.isp || defaultIsp || "auto");
  const [site, setSite] = useState(() => loadDraft(defaultIsp)?.site || "");
  const [description, setDescription] = useState(() => loadDraft(defaultIsp)?.description || "");
  const [preview, setPreview] = useState("");
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState(null);
  const prevFocusRef = useRef(null);
  const panelRef = useRef(null);
  const onCloseRef = useRef(onClose);
  const busyRef = useRef(busy);
  onCloseRef.current = onClose;
  busyRef.current = busy;

  useEffect(() => {
    if (!description && defaultIsp) {
      setIsp(defaultIsp);
    }
  }, [defaultIsp, description]);

  useEffect(() => {
    try {
      localStorage.setItem(DRAFT_KEY, JSON.stringify({ category, isp, site, description }));
    } catch {
      /* ignore */
    }
  }, [category, isp, site, description]);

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
  const valid = description.trim().length >= 10;

  const clearDraft = () => {
    setCategory("connect");
    setIsp(defaultIsp || "auto");
    setSite("");
    setDescription("");
    setPreview("");
    setError(null);
    try {
      localStorage.removeItem(DRAFT_KEY);
    } catch {
      /* ignore */
    }
  };

  const generateReport = async () => {
    setBusy(true);
    setError(null);
    setCopied(false);
    try {
      const text = await invokeTauri("build_privacy_issue_report", {
        category,
        description: description.trim().slice(0, 1200),
        site: site.trim().slice(0, 120),
        isp,
      });
      setPreview(text);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const copyPreview = async () => {
    if (!preview) return;
    const ok = await copyToClipboard(preview);
    if (ok) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    }
  };

  const openPrefilledIssue = async () => {
    setBusy(true);
    setError(null);
    try {
      let report = preview;
      if (!report) {
        report = await invokeTauri("build_privacy_issue_report", {
          category,
          description: description.trim().slice(0, 1200),
          site: site.trim().slice(0, 120),
          isp,
        });
        setPreview(report);
      }
      await copyToClipboard(report);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
      const titlePrefix =
        category === "bug"
          ? tr ? "[Hata]" : "[Bug]"
          : category === "idea"
          ? tr ? "[Öneri]" : "[Idea]"
          : tr ? "[Bağlantı]" : "[Connection]";
      const titleSuffix = site.trim() ? site.trim() : ispName;
      const issueTitle = `${titlePrefix} ${titleSuffix}`.slice(0, 90);
      const base = "https://github.com/LilDosto/LD-FDPI/issues/new";
      const prefixUrl = `${base}?title=${encodeURIComponent(issueTitle)}&body=`;
      const truncNote = tr
        ? "\n\n...(tam rapor panoya kopyalandı, buraya yapıştırabilirsiniz)"
        : "\n\n...(full report copied to clipboard, you can paste it here)";
      let issueUrl = prefixUrl + encodeURIComponent(report);
      if (issueUrl.length > 2350) {
        let lo = 0;
        let hi = report.length;
        while (lo < hi) {
          const mid = Math.ceil((lo + hi) / 2);
          const candidate = report.slice(0, mid) + truncNote;
          if ((prefixUrl + encodeURIComponent(candidate)).length <= 2350) {
            lo = mid;
          } else {
            hi = mid - 1;
          }
        }
        issueUrl = prefixUrl + encodeURIComponent(report.slice(0, lo) + truncNote);
      }
      await invokeTauri("open_issue_url", { url: issueUrl });
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const selectedIspObj = ISP_PROFILES.find((item) => item.id === isp);
  const ispName = selectedIspObj ? (tr ? selectedIspObj.name : selectedIspObj.nameEn) : isp;
  const categoryName =
    category === "bug"
      ? tr ? "Hata" : "Bug"
      : category === "idea"
      ? tr ? "Öneri" : "Idea"
      : tr ? "Bağlantı" : "Connection";

  return (
    <div
      className="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-3"
      role="dialog"
      aria-modal="true"
      aria-label={tr ? "Gizlilik Korumalı Sorun Bildirimi" : "Privacy-Safe Issue Report"}
      onClick={() => {
        if (!busy) onClose();
      }}
    >
      <div
        ref={panelRef}
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-[372px] max-h-[86vh] flex flex-col overflow-hidden rounded-2xl border border-slate-700 bg-slate-900 shadow-2xl"
      >
        <div className="shrink-0 flex items-start justify-between gap-3 px-5 pt-5 pb-3 border-b border-slate-800/80">
          <div className="flex items-center gap-2">
            <FileWarning className="w-4 h-4 text-amber-300 shrink-0" />
            <div>
              <h2 className="text-sm font-bold text-slate-100">
                {tr ? "Gizlilik Korumalı Sorun Bildir" : "Privacy-First Issue Report"}
              </h2>
              <p className="text-[10px] text-slate-400">
                {tr
                  ? "Ham günlük, kullanıcı adı ve yerel IP eklenmez; tüm hassas alanlar otomatik maskelenir."
                  : "No raw logs, usernames, or private IPs included; sensitive tokens are masked."}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            aria-label={tr ? "Kapat" : "Close"}
            className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 hover:text-slate-100 disabled:opacity-50"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-3.5">
          <div className="grid grid-cols-3 gap-1.5">
            {[
              ["connect", tr ? "Bağlantı" : "Connection"],
              ["bug", tr ? "Hata" : "Bug"],
              ["idea", tr ? "Öneri" : "Idea"],
            ].map(([id, label]) => (
              <button
                key={id}
                type="button"
                aria-pressed={category === id}
                onClick={() => {
                  setCategory(id);
                  setPreview("");
                }}
                className={`py-1.5 rounded-lg border text-xs font-semibold ${
                  category === id
                    ? "border-cyan-400/50 bg-cyan-500/15 text-cyan-200"
                    : "border-slate-800 bg-slate-950/50 text-slate-400"
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <label className="text-[11px] text-slate-400 space-y-1">
              <span>{tr ? "İSS" : "ISP"}</span>
              <select
                value={isp}
                onChange={(e) => {
                  setIsp(e.target.value);
                  setPreview("");
                }}
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-2.5 py-2 text-xs text-slate-100"
              >
                {ISP_PROFILES.map((item) => (
                  <option key={item.id} value={item.id}>
                    {tr ? item.name : item.nameEn}
                  </option>
                ))}
              </select>
            </label>
            <label className="text-[11px] text-slate-400 space-y-1">
              <span>{tr ? "Etkilenen site (isteğe bağlı)" : "Affected site (optional)"}</span>
              <input
                type="text"
                value={site}
                onChange={(e) => {
                  setSite(e.target.value);
                  setPreview("");
                }}
                placeholder="discord.com"
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-2.5 py-2 text-xs text-slate-100"
              />
            </label>
          </div>

          <label className="block text-[11px] text-slate-400 space-y-1">
            <span>
              {tr ? "Ne yaşandı? (en az 10 karakter)" : "What happened? (min 10 chars)"}
            </span>
            <textarea
              rows={4}
              maxLength={1200}
              value={description}
              onChange={(e) => {
                setDescription(e.target.value);
                setPreview("");
              }}
              placeholder={
                tr
                  ? "Örn: PC uykudan uyandıktan sonra Discord açılmadı, Tam Onarım sonrasında düzeldi..."
                  : "Describe the issue concisely..."
              }
              className="w-full rounded-xl bg-slate-950 border border-slate-700 p-2.5 text-xs text-slate-100 placeholder:text-slate-600 focus:border-cyan-500"
            />
          </label>

          {error && (
            <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-2 text-[11px] text-rose-200 flex items-center gap-2">
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <div className="rounded-xl border border-slate-800 bg-slate-950/60 px-3 py-2.5 text-[10.5px] space-y-1">
            <div className="font-semibold text-slate-300">
              {tr ? "Rapora Neler Dahil Edilir?" : "What Is Included"}
            </div>
            <div className="grid grid-cols-2 gap-x-3 gap-y-0.5 text-slate-400">
              <span>{tr ? "Kategori" : "Category"}: <b className="text-slate-200">{categoryName}</b></span>
              <span>{tr ? "İSS" : "ISP"}: <b className="text-slate-200">{ispName}</b></span>
              <span>{tr ? "Hedef site" : "Target site"}: <b className="text-slate-200">{site.trim() || "—"}</b></span>
              <span>{tr ? "Gizlilik" : "Privacy"}: <b className="text-emerald-300">{tr ? "IP / kullanıcı adı maskeli" : "Masked"}</b></span>
            </div>
          </div>

          {preview && (
            <div className="space-y-2">
              <pre className="rounded-xl border border-slate-800 bg-slate-950 p-3 text-[10px] font-mono text-slate-300 whitespace-pre-wrap break-words max-h-44 overflow-y-auto">
                {preview}
              </pre>
            </div>
          )}
        </div>

        <div className="shrink-0 flex flex-wrap items-center gap-2 px-5 py-3.5 border-t border-slate-800/80 bg-slate-900/95">
          <button
            type="button"
            onClick={clearDraft}
            disabled={busy || (!description && !site && !preview)}
            aria-label={tr ? "Formu temizle" : "Clear form"}
            className="p-2 rounded-xl border border-slate-700 bg-slate-800 hover:bg-slate-700 text-slate-300 disabled:opacity-40"
          >
            <Trash2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={generateReport}
            disabled={!valid || busy}
            className="py-2 px-3 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-xs font-semibold text-slate-200 disabled:opacity-50"
          >
            {busy
              ? tr ? "Oluşturuluyor..." : "Generating..."
              : tr ? "Önizleme" : "Preview"}
          </button>
          {preview && (
            <button
              type="button"
              onClick={copyPreview}
              className="flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/40 text-xs font-semibold text-emerald-100"
            >
              {copied ? <Check className="w-3.5 h-3.5" /> : <ClipboardCopy className="w-3.5 h-3.5" />}
              {copied ? (tr ? "Kopyalandı" : "Copied") : tr ? "Kopyala" : "Copy"}
            </button>
          )}
          <button
            type="button"
            onClick={openPrefilledIssue}
            disabled={!valid || busy}
            className="flex-1 flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl bg-cyan-500/20 hover:bg-cyan-500/30 border border-cyan-400/40 text-xs font-semibold text-cyan-100 disabled:opacity-50"
          >
            <ExternalLink className="w-3.5 h-3.5" />
            {tr ? "Sorun Sayfasını Aç" : "Open Issue Page"}
          </button>
        </div>
      </div>
    </div>
  );
}
