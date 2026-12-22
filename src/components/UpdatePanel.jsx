import { useEffect, useRef, useState } from "react";
import { AlertTriangle, CheckCircle2, Download, Loader2, RefreshCw } from "lucide-react";
import { check } from "@tauri-apps/plugin-updater";
import { invokeTauri } from "../utils/tauriBridge";
import { isNewerVersion } from "../utils/version";

const T = {
  tr: {
    title: "Uygulama Güncellemeleri",
    current: "Mevcut sürüm",
    check: "Güncellemeleri Kontrol Et",
    checking: "Kontrol ediliyor...",
    upToDate: "En son sürümdesiniz",
    available: "Yeni sürüm hazır",
    published: "Yayın tarihi",
    notes: "Yenilikler",
    install: "Şimdi Güncelle",
    downloading: "İndiriliyor ve kuruluyor...",
    retry: "Tekrar Dene",
    failed: "Güncelleme kontrolü yapılamadı.",
    installFailed: "Güncelleme doğrulanamadı veya kurulamadı.",
  },
  en: {
    title: "App Updates",
    current: "Current version",
    check: "Check for Updates",
    checking: "Checking...",
    upToDate: "You are on the latest version",
    available: "New version ready",
    published: "Published",
    notes: "What's new",
    install: "Update Now",
    downloading: "Downloading and installing...",
    retry: "Try Again",
    failed: "Could not check for updates.",
    installFailed: "Update could not be verified or installed.",
  },
};

function fmtDate(value, lang) {
  if (!value) return "";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return date.toLocaleDateString(lang === "tr" ? "tr-TR" : "en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

function messageOf(error) {
  if (error instanceof Error) return error.message;
  return String(error || "unknown error");
}

function Spinner() {
  return <Loader2 className="w-3.5 h-3.5 animate-spin" />;
}

export default function UpdatePanel({ appVersion = "1.8.26", lang = "tr", ...rest }) {
  const t = T[lang] || T.tr;
  const [state, setState] = useState("idle");
  const [update, setUpdate] = useState(null);
  const [percent, setPercent] = useState(null);
  const [error, setError] = useState(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const checkNow = async () => {
    setState("checking");
    setError(null);
    setPercent(null);
    try {
      const found = await check();
      if (!mounted.current) return;
      if (!found || !isNewerVersion(found.version, appVersion)) {
        setUpdate(null);
        setState("current");
        return;
      }
      setUpdate(found);
      setState("available");
    } catch (e) {
      if (!mounted.current) return;
      setError(messageOf(e));
      setState("error");
    }
  };

  const installNow = async () => {
    if (!update || state === "downloading") return;
    setState("downloading");
    setPercent(0);
    setError(null);
    try {
      await invokeTauri("prepare_for_update");

      let total = 0;
      let downloaded = 0;
      await update.downloadAndInstall((event) => {
        if (!mounted.current) return;
        if (event.event === "Started") {
          total = event.data.contentLength || 0;
          setPercent(total ? 0 : null);
        } else if (event.event === "Progress") {
          downloaded += event.data.chunkLength || 0;
          setPercent(total ? Math.min(100, Math.round((downloaded / total) * 100)) : null);
        } else if (event.event === "Finished") {
          setPercent(100);
        }
      });

      await invokeTauri("restart_app");
    } catch (e) {
      invokeTauri("rearm_after_update_abort").catch(() => {});
      if (!mounted.current) return;
      setError(messageOf(e));
      setState("error");
    }
  };

  const busy = state === "checking" || state === "downloading";

  return (
    <div {...rest} className="px-3.5 py-3 space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div className="min-w-[160px] flex-1">
          <div className="text-[13px] font-medium text-slate-100 leading-snug">{t.title}</div>
          <div className="text-[11px] text-slate-400 mt-0.5 leading-snug">
            {t.current}: <span className="font-mono text-slate-200">v{appVersion}</span>
          </div>
        </div>

        {state !== "available" && state !== "downloading" && (
          <button
            type="button"
            onClick={checkNow}
            disabled={busy}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-slate-700 bg-slate-800/80 hover:bg-slate-700 hover:border-cyan-400/40 text-[11px] font-medium text-slate-200 disabled:opacity-50"
          >
            {state === "checking" ? <Spinner /> : <RefreshCw className="w-3.5 h-3.5" />}
            {state === "checking" ? t.checking : state === "error" ? t.retry : t.check}
          </button>
        )}
      </div>

      {state === "current" && (
        <div className="rounded-lg border border-emerald-500/25 bg-emerald-500/10 px-3 py-2 flex items-center gap-2 text-[11px] text-emerald-200">
          <CheckCircle2 className="w-4 h-4 shrink-0" />
          {t.upToDate} (v{appVersion})
        </div>
      )}

      {state === "available" && update && (
        <div className="space-y-2">
          <div className="rounded-lg border border-cyan-400/30 bg-cyan-500/10 px-3 py-2.5 flex items-center justify-between gap-3">
            <div className="min-w-0">
              <div className="text-[11px] font-semibold text-cyan-100">
                {t.available}: v{update.version}
              </div>
              {update.date && (
                <div className="text-[10px] text-cyan-200/65 mt-0.5">
                  {t.published}: {fmtDate(update.date, lang)}
                </div>
              )}
            </div>
            <button
              type="button"
              onClick={installNow}
              className="shrink-0 flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-cyan-500/20 border border-cyan-400/40 text-[11px] font-semibold text-cyan-100 hover:bg-cyan-500/30"
            >
              <Download className="w-3.5 h-3.5" />
              {t.install}
            </button>
          </div>

          {update.body && (
            <div>
              <div className="text-[10px] text-slate-500 mb-1">{t.notes}</div>
              <pre className="max-h-24 overflow-auto whitespace-pre-wrap rounded-lg border border-slate-800 bg-slate-950/60 p-2 text-[10px] leading-relaxed text-slate-400 font-sans">
                {update.body}
              </pre>
            </div>
          )}
        </div>
      )}

      {state === "downloading" && (
        <div className="space-y-1.5">
          <div className="flex items-center justify-between text-[11px] text-cyan-200/80">
            <span className="flex items-center gap-2">
              <Spinner />
              {t.downloading}
            </span>
            {percent !== null && <span className="font-mono">{percent}%</span>}
          </div>
          <div className="h-1.5 rounded-full bg-slate-800 overflow-hidden">
            <div
              className={`h-full rounded-full bg-cyan-400 transition-all duration-300 ${
                percent === null ? "w-1/3 animate-pulse" : ""
              }`}
              style={percent === null ? undefined : { width: `${percent}%` }}
            />
          </div>
        </div>
      )}

      {state === "error" && (
        <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 space-y-1">
          <div className="flex items-center gap-2 text-[11px] font-semibold text-rose-200">
            <AlertTriangle className="w-4 h-4 shrink-0" />
            {error && error.toLowerCase().includes("verify") ? t.installFailed : t.failed}
          </div>
          {error && <div className="text-[10px] text-rose-200/70 break-words">{error}</div>}
        </div>
      )}
    </div>
  );
}
