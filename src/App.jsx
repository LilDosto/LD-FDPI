import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ShieldCheck,
  Power,
  Zap,
  Activity,
  Terminal,
  Settings,
  Info,
  RefreshCw,
  Copy,
  Trash2,
  AlertTriangle,
  CheckCircle2,
  X,
  Sparkles,
  Search,
  Wrench,
  FileWarning,
  Gamepad2,
  Globe,
  Store,
} from "lucide-react";
import { TEXT } from "./i18n";
import {
  invokeTauri,
  sanitizeText,
  isTauriRuntime,
  buildSpoofDpiArgs,
  SPOOFDPI_VERSION,
} from "./utils/tauriBridge";
import { check as checkTauriUpdate } from "@tauri-apps/plugin-updater";
import SettingsView from "./components/SettingsView";
import FirstRunModal from "./components/FirstRunModal";
import ReportIssueModal from "./components/ReportIssueModal";
import { ISP_PROFILES } from "./utils/ispProfiles";
import { isNewerVersion } from "./utils/version";
import { copyToClipboard } from "./utils/clipboard";
import { explainError } from "./utils/errorHints";

const EMPTY_STATUS = {
  isConnected: false,
  desiredConnected: false,
  connecting: false,
  tunActive: false,
  engineAlive: false,
  proxyRouted: false,
  discordVerified: false,
  webVerified: false,
  latencyMs: 0,
  networkMs: 0,
  proxyConnectMs: 0,
  proxyTlsMs: 0,
  proxyTotalMs: 0,
  lastError: null,
};

const engineConfigFrom = (cfg) => ({
  connectionMode: cfg.connectionMode,
  bypassMode: cfg.bypassMode,
  chunkSize: cfg.chunkSize,
  dohProvider: cfg.dohProvider,
  quicBlock: Boolean(cfg.quicBlock),
  lanSharing: cfg.lanSharing,
  proxyPort: cfg.proxyPort,
  pacPort: cfg.pacPort,
});

function Toggle({ checked, onChange, label, desc, disabled = false }) {
  return (
    <div className="flex items-start justify-between gap-5 py-3.5">
      <div className="min-w-0">
        <div className="text-sm font-medium text-slate-100">{label}</div>
        <div className="text-xs text-slate-400 mt-0.5 leading-relaxed">{desc}</div>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        onClick={() => !disabled && onChange(!checked)}
        className={`w-12 h-6 rounded-full p-0.5 shrink-0 transition-colors ${
          checked ? "bg-blue-600" : "bg-slate-700"
        } ${disabled ? "opacity-50 cursor-not-allowed" : ""}`}
      >
        <span
          className={`block w-5 h-5 rounded-full bg-white shadow transition-transform ${
            checked ? "translate-x-6" : "translate-x-0"
          }`}
        />
      </button>
    </div>
  );
}

function Pill({ tone = "slate", children }) {
  const tones = {
    slate: "bg-slate-800 text-slate-300 border-slate-700",
    green: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
    amber: "bg-amber-500/15 text-amber-300 border-amber-500/30",
    red: "bg-rose-500/15 text-rose-300 border-rose-500/30",
    blue: "bg-blue-500/15 text-blue-300 border-blue-500/30",
  };
  return (
    <span
      className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full border text-[11px] font-semibold ${tones[tone]}`}
    >
      {children}
    </span>
  );
}

function useSteadyText(text, active, minMs = 1200) {
  const [shown, setShown] = useState(text || null);
  const shownAtRef = useRef(0);

  useEffect(() => {
    if (!active || !text) {
      setShown(null);
      return undefined;
    }
    const now = Date.now();
    const wait = Math.max(0, minMs - (now - shownAtRef.current));
    if (wait === 0 || !shown) {
      shownAtRef.current = now;
      setShown(text);
      return undefined;
    }
    const timer = setTimeout(() => {
      shownAtRef.current = Date.now();
      setShown(text);
    }, wait);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [text, active, minMs]);

  return shown;
}

export default function App() {
  const [lang, setLang] = useState(() => {
    try {
      const saved = window.localStorage?.getItem("ld_fdpi_lang");
      return saved === "en" || saved === "tr" ? saved : "tr";
    } catch {
      return "tr";
    }
  });
  const t = TEXT[lang];

  const [view, setView] = useState("home");
  const [runtimeReady] = useState(() => isTauriRuntime());
  const [config, setConfig] = useState(null);
  const [bootError, setBootError] = useState(null);
  const configRef = useRef(null);
  const saveQueue = useRef(Promise.resolve());
  const [status, setStatus] = useState(EMPTY_STATUS);
  const statusRef = useRef(EMPTY_STATUS);
  statusRef.current = status;
  const [busy, setBusy] = useState(null);
  const busyRef = useRef(null);
  busyRef.current = busy;
  const [restarting, setRestarting] = useState(false);
  const restartingRef = useRef(false);
  restartingRef.current = restarting;
  const lastSeenBackendErrorRef = useRef(null);
  const [connectPhase, setConnectPhase] = useState(null);
  const [lastError, setLastError] = useState(null);
  const [sentinelBanner, setSentinelBanner] = useState(null);
  const [connectWarning, setConnectWarning] = useState(null);
  const [verifyResult, setVerifyResult] = useState(null);
  const [toast, setToast] = useState(null);
  const toastTimerRef = useRef(null);
  const [isOnline, setIsOnline] = useState(
    () => typeof navigator === "undefined" || navigator.onLine !== false
  );
  const [engineFound, setEngineFound] = useState(true);
  const [engineVersion, setEngineVersion] = useState(`SpoofDPI ${SPOOFDPI_VERSION}`);
  const [localIp, setLocalIp] = useState("127.0.0.1");
  const [isAdmin, setIsAdmin] = useState(false);
  const [appVersion, setAppVersion] = useState("1.8.27");
  const [updateInfo, setUpdateInfo] = useState(null);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [updateError, setUpdateError] = useState(null);
  const [autostartEffective, setAutostartEffective] = useState(false);
  const [autostartWarning, setAutostartWarning] = useState(null);

  const [logs, setLogs] = useState([]);
  const [logsOpen, setLogsOpen] = useState(false);
  const [logFilter, setLogFilter] = useState("ALL");
  const [logQuery, setLogQuery] = useState("");
  const [logAutoScroll, setLogAutoScroll] = useState(true);
  const [benchmarks, setBenchmarks] = useState([]);
  const [benchmarksManual, setBenchmarksManual] = useState(false);
  const [benchmarking, setBenchmarking] = useState(false);
  const [diagnostics, setDiagnostics] = useState(null);
  const [diagRunning, setDiagRunning] = useState(false);
  const [copied, setCopied] = useState(null);
  const [ports, setPorts] = useState({ proxyPort: 18080, pacPort: 18081 });
  const [autostartNote, setAutostartNote] = useState(false);
  const [resetArmed, setResetArmed] = useState(false);
  const [settingsCategory, setSettingsCategory] = useState("general");
  const [settingsFocus, setSettingsFocus] = useState(null);
  const [autoBypass, setAutoBypass] = useState(null);
  const [firstRunOpen, setFirstRunOpen] = useState(false);
  const [issueModalOpen, setIssueModalOpen] = useState(false);
  const [uwpMsg, setUwpMsg] = useState(null);
  const dohAutoRan = useRef(false);
  const [uiActive, setUiActive] = useState(
    () => typeof document === "undefined" || document.visibilityState !== "hidden"
  );

  const [degradedHealth, setDegradedHealth] = useState(false);
  const degradedCountRef = useRef(0);
  const wasDegradedRef = useRef(false);
  const logEndRef = useRef(null);
  const logListRef = useRef(null);
  const prevConnected = useRef(false);

  const showToast = (message) => {
    if (toastTimerRef.current) clearTimeout(toastTimerRef.current);
    setVerifyResult(null);
    setToast(message);
    toastTimerRef.current = setTimeout(() => setToast(null), 2600);
  };

  useEffect(() => {
    try {
      window.localStorage?.setItem("ld_fdpi_lang", lang);
    } catch {
      /* ignore storage failure */
    }
    if (typeof document !== "undefined") {
      document.documentElement.lang = lang;
    }
    if (runtimeReady) {
      invokeTauri("set_ui_lang", { lang }).catch(() => {});
    }
  }, [lang, runtimeReady]);

  useEffect(() => {
    if (!resetArmed) return;
    if (view !== "settings") {
      setResetArmed(false);
      return;
    }
    const timer = setTimeout(() => setResetArmed(false), 6000);
    return () => clearTimeout(timer);
  }, [resetArmed, view]);

  useEffect(() => {
    if (!verifyResult) return;
    if (!(verifyResult.proxyOk && verifyResult.discordOk && verifyResult.webOk)) return;
    const timer = setTimeout(() => setVerifyResult(null), 6000);
    return () => clearTimeout(timer);
  }, [verifyResult]);

  useEffect(() => {
    const onKeyDown = (event) => {
      if (event.key === "Escape" && logsOpen && !issueModalOpen && !firstRunOpen) {
        setLogsOpen(false);
        return;
      }
      const key = event.key?.toLowerCase();
      if (
        event.key === "F5" ||
        ((event.ctrlKey || event.metaKey) && (key === "r" || key === "p"))
      ) {
        event.preventDefault();
      }
    };
    const onContextMenu = (event) => {
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        target.closest("input, textarea, .select-text")
      ) {
        return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("contextmenu", onContextMenu);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("contextmenu", onContextMenu);
    };
  }, [logsOpen, issueModalOpen, firstRunOpen]);

  const pushLog = (level, message) => {
    const now = new Date();
    const cleaned = String(message ?? "").replace(/\x1b\[[0-9;]*m/g, "");
    setLogs((prev) => [
      ...prev.slice(-149),
      {
        id: `${Date.now()}-${Math.random()}`,
        time: now.toTimeString().split(" ")[0],
        level,
        text: sanitizeText(cleaned),
      },
    ]);
  };

  // Load the initial snapshot once.
  useEffect(() => {
    if (!runtimeReady) {
      setLastError(t.errors.tauri);
      return;
    }
    let cancelled = false;
    (async () => {
      try {
        const s = await invokeTauri("get_initial_state");
        if (cancelled) return;
        let hasStoredLang = false;
        try {
          const saved = window.localStorage?.getItem("ld_fdpi_lang");
          hasStoredLang = saved === "en" || saved === "tr";
        } catch {
          /* ignore */
        }
        if (!hasStoredLang && (s.config?.language === "en" || s.config?.language === "tr")) {
          setLang(s.config.language);
        }
        setConfig(s.config);
        configRef.current = s.config;
        setBootError(null);
        setPorts({ proxyPort: s.config.proxyPort, pacPort: s.config.pacPort });
        setEngineFound(s.engineFound);
        setEngineVersion(s.engineVersion);
        setLocalIp(s.localIp);
        setIsAdmin(s.isAdmin);
        setAppVersion(s.appVersion);
        setAutostartEffective(s.autostartEffective);
        setAutostartWarning(s.autostartError);
        if (s.config && s.config.firstRunDone === false) {
          setFirstRunOpen(true);
        }
        setStatus({
          ...EMPTY_STATUS,
          isConnected: s.isConnected,
          desiredConnected: s.desiredConnected,
          connecting: s.connecting,
          tunActive: Boolean(s.tunActive),
          lastError: s.lastError,
        });
        prevConnected.current = s.isConnected;

        pushLog("INFO", `LD FDPI ${s.appVersion} — ${s.engineVersion}`);
        if (s.sentinelRecovered) {
          setSentinelBanner(t.log.sentinelRecovered);
          pushLog("WARN", t.log.sentinelRecovered);
        }
        if (!s.engineFound) pushLog("ERROR", t.errors.engine);
        if (s.autostartError) {
          pushLog(
            "WARN",
            `${lang === "tr" ? "Otomatik başlatma" : "Auto-start"}: ${s.autostartError}`
          );
        }
        if (s.isConnected) pushLog("SUCCESS", t.log.connected);
        else if (s.desiredConnected) pushLog("INFO", t.log.auto);
      } catch (error) {
        if (!cancelled) {
          setBootError(String(error));
          setLastError(String(error));
          pushLog("ERROR", String(error));
        }
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runtimeReady]);

  // Network online/offline watcher: refresh backend state and log transitions.
  useEffect(() => {
    const onOnline = () => {
      setIsOnline(true);
      pushLog("INFO", lang === "tr" ? "Ağ bağlantısı geri geldi." : "Network connectivity restored.");
      if (runtimeReady) {
        invokeTauri("get_initial_state")
          .then((s) => {
            setLocalIp(s.localIp);
            setStatus((prev) => ({
              ...prev,
              isConnected: s.isConnected,
              desiredConnected: s.desiredConnected,
              connecting: s.connecting,
              tunActive: Boolean(s.tunActive),
              lastError: s.lastError,
            }));
          })
          .catch(() => {});
      }
    };
    const onOffline = () => {
      setIsOnline(false);
      pushLog("WARN", lang === "tr" ? "İnternet bağlantısı kesildi (çevrimdışı)." : "Internet connection lost (offline).");
    };
    window.addEventListener("online", onOnline);
    window.addEventListener("offline", onOffline);
    return () => {
      window.removeEventListener("online", onOnline);
      window.removeEventListener("offline", onOffline);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runtimeReady, lang]);

  // Pause the status timer while the window is hidden in the tray or unfocused.
  // The Rust supervisor keeps the tunnel alive independently.
  useEffect(() => {
    const update = () =>
      setUiActive(
        document.visibilityState !== "hidden" &&
          (typeof document.hasFocus !== "function" || document.hasFocus())
      );
    update();
    document.addEventListener("visibilitychange", update);
    window.addEventListener("focus", update);
    window.addEventListener("blur", update);
    return () => {
      document.removeEventListener("visibilitychange", update);
      window.removeEventListener("focus", update);
      window.removeEventListener("blur", update);
    };
  }, []);

  // Cheap status polling; the Rust supervisor does the heavy health checks.
  useEffect(() => {
    if (!runtimeReady || !uiActive) return undefined;
    let cancelled = false;

    const tick = async () => {
      try {
        const s = await invokeTauri("get_status");
        if (cancelled) return;
        setStatus((prev) => ({ ...prev, ...s }));
        if (s.isConnected && !prevConnected.current) pushLog("SUCCESS", t.log.connected);
        if (!s.isConnected && prevConnected.current) {
          pushLog("INFO", t.log.disconnected);
          degradedCountRef.current = 0;
          wasDegradedRef.current = false;
          setDegradedHealth(false);
        }
        prevConnected.current = s.isConnected;
        if (s.isConnected) {
          const rawDegraded =
            !s.engineAlive || !s.proxyRouted || (!s.discordVerified && !s.webVerified);
          if (rawDegraded) {
            degradedCountRef.current += 1;
            if (degradedCountRef.current >= 2) {
              setDegradedHealth(true);
              if (!wasDegradedRef.current) {
                wasDegradedRef.current = true;
                pushLog(
                  "WARN",
                  lang === "tr"
                    ? "Bağlantı sağlığı kesintili (2 ardışık kontrol)."
                    : "Connection health degraded (2 consecutive checks)."
                );
              }
            }
          } else {
            degradedCountRef.current = 0;
            setDegradedHealth(false);
            if (wasDegradedRef.current) {
              wasDegradedRef.current = false;
              pushLog(
                "SUCCESS",
                lang === "tr" ? "Bağlantı sağlığı normale döndü." : "Connection health recovered."
              );
            }
          }
        }
        if (!busyRef.current && !restartingRef.current) {
          if (s.lastError) {
            if (s.lastError !== lastSeenBackendErrorRef.current) {
              lastSeenBackendErrorRef.current = s.lastError;
              setLastError(s.lastError);
            }
          } else {
            lastSeenBackendErrorRef.current = null;
          }
        }
      } catch {
        /* Rust is busy or reloading; next tick will retry */
      }
    };

    tick();
    const timer = setInterval(tick, 2500);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runtimeReady, lang, uiActive]);

  // First launch: if DNS is still on "auto", benchmark before the user connects
  // and persist the fastest resolver. Settings can override it afterwards.
  useEffect(() => {
    if (!runtimeReady || !config || config.dohProvider !== "auto" || dohAutoRan.current) {
      return undefined;
    }
    dohAutoRan.current = true;
    let cancelled = false;
    (async () => {
      try {
        const results = await invokeTauri("benchmark_doh_resolvers");
        if (cancelled || !Array.isArray(results)) return;
        setBenchmarks(results);
        setBenchmarksManual(false);
        const best = results.find((item) => item.reachable);
        if (best) {
          await saveConfig({ dohProvider: best.id });
          if (!cancelled) {
            pushLog("INFO", `${t.log.fastest}: ${best.name} (${best.latencyMs} ms).`);
          }
        }
      } catch {
        /* Network may be captive; leave "auto" and retry next launch. */
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runtimeReady, config?.dohProvider]);

  useEffect(() => {
    if (!runtimeReady) return undefined;
    let cancelled = false;
    checkTauriUpdate()
      .then((update) => {
        if (!cancelled && update && isNewerVersion(update.version, appVersion)) {
          setUpdateInfo({
            latest_version: update.version,
            notes: update.body || "",
            page_url: "https://ttmadethat.shop/ld-fdpi",
          });
        } else if (!cancelled) {
          setUpdateInfo(null);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [runtimeReady, appVersion]);

  const handleInstallUpdate = async () => {
    if (updateBusy) return;
    setUpdateBusy(true);
    setUpdateError(null);
    let prepared = false;
    try {
      const update = await checkTauriUpdate();
      if (!update) {
        setUpdateError(
          lang === "tr"
            ? "Güncelleme bulunamadı. Sayfayı yenileyip tekrar deneyin."
            : "No update found. Refresh and try again."
        );
        return;
      }
      await invokeTauri("prepare_for_update");
      prepared = true;
      await update.downloadAndInstall();
      await invokeTauri("restart_app");
    } catch (error) {
      if (prepared) {
        invokeTauri("rearm_after_update_abort").catch(() => {});
      }
      setUpdateError(
        lang === "tr"
          ? "Güncelleme indirilemedi/doğrulanamadı. Lütfen tekrar deneyin."
          : "Update could not be downloaded/verified. Please try again."
      );
      pushLog("ERROR", `${lang === "tr" ? "Güncelleme" : "Update"}: ${String(error)}`);
    } finally {
      setUpdateBusy(false);
    }
  };

  useEffect(() => {
    if (logsOpen && logAutoScroll && logEndRef.current) {
      logEndRef.current.scrollIntoView({ behavior: "smooth", block: "end" });
    }
  }, [logs, logsOpen, logAutoScroll]);

  const saveConfig = (patch, restartIfConnected = false) => {
    const run = async () => {
      const previous = configRef.current;
      if (!previous) {
        return {
          config: null,
          warning: lang === "tr" ? "Ayarlar henüz yüklenmedi." : "Settings have not loaded yet.",
        };
      }
      const next = { ...previous, ...patch };
      configRef.current = next;
      setConfig(next);
      if (patch.proxyPort || patch.pacPort) {
        setPorts({
          proxyPort: next.proxyPort,
          pacPort: next.pacPort,
        });
      }

      let res;
      try {
        res = await invokeTauri("save_config", { config: next });
        configRef.current = res.config;
        setConfig(res.config);
        setAutostartEffective(res.autostartEffective);
        setAutostartWarning(res.warning || null);
        if (res.warning) pushLog("WARN", res.warning);
      } catch (error) {
        configRef.current = previous;
        setConfig(previous);
        setLastError(String(error));
        pushLog("ERROR", String(error));
        return { config: previous, autostartEffective, warning: String(error) };
      }

      // Persist succeeded; a restart failure must not roll the saved config back.
      const liveStatus = statusRef.current;
      if (restartIfConnected && liveStatus.isConnected && !liveStatus.connecting) {
        setRestarting(true);
        try {
          const restarted = await invokeTauri("soft_restart_engine", {
            config: engineConfigFrom(res.config),
          });
          if (restarted.restarted) {
            setStatus((prev) => ({
              ...prev,
              tunActive: Boolean(restarted.tunActive),
            }));
            pushLog("SUCCESS", restarted.message || t.log.restart);
          } else if (restarted.message) {
            pushLog("INFO", restarted.message);
          }
        } catch (error) {
          setLastError(String(error));
          pushLog("ERROR", String(error));
        } finally {
          setRestarting(false);
        }
      }
      return res;
    };

    const queued = saveQueue.current.then(run, run);
    saveQueue.current = queued.catch(() => {});
    return queued;
  };

  const handleConnect = async (overrideConfig = null, options = {}) => {
    const base = overrideConfig || configRef.current || config;
    if (
      !base ||
      busyRef.current ||
      restartingRef.current ||
      statusRef.current.connecting ||
      statusRef.current.isConnected
    ) {
      return;
    }
    setBusy("connect");
    setLastError(null);
    setConnectWarning(null);
    setVerifyResult(null);
    pushLog("INFO", t.log.connecting);
    try {
      let active = base;
      if (base.autoOptimize !== false && !options.skipAutoOptimize) {
        setConnectPhase(t.log.autoTest);
        pushLog("INFO", t.log.autoTest);
        try {
          const [dohResults, bypassResult] = await Promise.all([
            invokeTauri("benchmark_doh_resolvers"),
            invokeTauri("auto_select_bypass"),
          ]);
          if (Array.isArray(dohResults)) {
            setBenchmarks(dohResults);
            setBenchmarksManual(false);
            const bestDoh = dohResults.find((item) => item.reachable);
            if (bestDoh) {
              active = { ...active, dohProvider: bestDoh.id };
              pushLog("INFO", `${t.log.fastest}: ${bestDoh.name} (${bestDoh.latencyMs} ms).`);
            }
          }
          if (bypassResult?.success) {
            setAutoBypass(bypassResult);
            active = { ...active, bypassMode: bypassResult.mode };
            pushLog("INFO", `${t.power.autoSelected}: ${bypassResult.name} (${bypassResult.latencyMs} ms).`);
          }
          if (active.dohProvider !== base.dohProvider || active.bypassMode !== base.bypassMode) {
            await saveConfig({
              dohProvider: active.dohProvider,
              bypassMode: active.bypassMode,
            });
          }
        } catch (error) {
          pushLog("WARN", `${t.log.autoSkipped}: ${String(error)}`);
        }
      }

      setConnectPhase(t.log.connecting);
      const res = await invokeTauri("start_connection", {
        config: engineConfigFrom(active),
      });
      setStatus((prev) => ({
        ...prev,
        isConnected: true,
        desiredConnected: true,
        connecting: false,
        tunActive: Boolean(res.tunActive),
        discordVerified: Boolean(res.discordVerified),
        webVerified: Boolean(res.webVerified),
        latencyMs: res.latencyMs || 0,
        networkMs: res.networkMs || 0,
        proxyConnectMs: res.proxyConnectMs || 0,
        proxyTlsMs: res.proxyTlsMs || 0,
        proxyTotalMs: res.proxyTotalMs || 0,
      }));
      pushLog("SUCCESS", res.message);
      if (res.dohProvider) {
        pushLog(
          "INFO",
          `DoH: ${res.dohProvider}${res.dohLatencyMs ? ` (${res.dohLatencyMs} ms)` : ""}`
        );
      }
      if (res.warning) {
        setConnectWarning(res.warning);
        pushLog("WARN", res.warning);
      }
      prevConnected.current = true;
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
      setStatus((prev) => ({
        ...prev,
        isConnected: false,
        desiredConnected: false,
        connecting: false,
        tunActive: false,
      }));
    } finally {
      setConnectPhase(null);
      setBusy(null);
    }
  };

  const handleDisconnect = async () => {
    if (busy) return;
    setBusy("disconnect");
    setConnectWarning(null);
    setVerifyResult(null);
    try {
      const res = await invokeTauri("stop_connection");
      setStatus((prev) => ({
        ...prev,
        isConnected: false,
        desiredConnected: false,
        connecting: false,
        tunActive: false,
        discordVerified: false,
        webVerified: false,
        latencyMs: 0,
        networkMs: 0,
        proxyConnectMs: 0,
        proxyTlsMs: 0,
        proxyTotalMs: 0,
      }));
      prevConnected.current = false;
      pushLog(res.externalProxyDetected ? "WARN" : "SUCCESS", res.message);
      setLastError(null);
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setBusy(null);
    }
  };

  const handleToggle = () => {
    if (status.isConnected) handleDisconnect();
    else handleConnect();
  };

  const handleVerifyConnectivity = async () => {
    if (!config || busy) return;
    setBusy("verify");
    setToast(null);
    setVerifyResult(null);
    try {
      const res = await invokeTauri("verify_connectivity", {
        dohProvider: config.dohProvider,
        proxyPort: config.proxyPort,
      });
      setVerifyResult(res);
      const summary = `${lang === "tr" ? "Bağlantı testi" : "Connectivity test"}: Proxy ${
        res.proxyOk ? "OK" : "ERR"
      } · Discord ${res.discordOk ? "OK" : "ERR"} · Web ${res.webOk ? "OK" : "ERR"}${
        res.latencyMs ? ` (${res.latencyMs} ms)` : ""
      }`;
      pushLog(res.proxyOk && (res.discordOk || res.webOk) ? "SUCCESS" : "WARN", summary);
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setBusy(null);
    }
  };

  const handleResetSettings = async () => {
    if (!resetArmed) {
      setResetArmed(true);
      return;
    }
    setResetArmed(false);
    const current = configRef.current || config;
    const defaults = {
      autoStart: true,
      autoConnect: true,
      minimizeToTray: true,
      lanSharing: false,
      captiveAssistant: true,
      autoOptimize: true,
      firstRunDone: true,
      ispProfile: "auto",
      uwpLoopback: false,
      connectionMode: "normal",
      bypassMode: 1,
      chunkSize: 4,
      dohProvider: "auto",
      quicBlock: false,
      language: lang,
      proxyPort: 18080,
      pacPort: 18081,
    };
    try {
      if (current?.uwpLoopback) {
        await invokeTauri("toggle_uwp_loopback", { enabled: false }).catch(() => {});
        setUwpMsg(null);
      }
      await saveConfig(defaults, Boolean(statusRef.current.isConnected));
      pushLog("INFO", lang === "tr" ? "Ayarlar varsayılana döndürüldü." : "Settings reset to defaults.");
    } catch (error) {
      setLastError(String(error));
    }
  };

  const handleBenchmarkDoh = async () => {
    setBenchmarking(true);
    try {
      const results = await invokeTauri("benchmark_doh_resolvers");
      if (Array.isArray(results)) {
        setBenchmarks(results);
        setBenchmarksManual(true);
      }
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setBenchmarking(false);
    }
  };

  const handleFastestDoh = async () => {
    setBenchmarking(true);
    try {
      const results = await invokeTauri("benchmark_doh_resolvers");
      if (Array.isArray(results)) {
        setBenchmarks(results);
        setBenchmarksManual(false);
      }
      const best = results?.find((r) => r.reachable);
      if (!best) {
        pushLog("WARN", t.log.noDoh);
        return;
      }
      await saveConfig({ dohProvider: best.id, ispProfile: "custom" }, true);
      pushLog("SUCCESS", `${t.log.fastest}: ${best.name} (${best.latencyMs} ms)`);
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setBenchmarking(false);
    }
  };

  const handleDiagnostics = async () => {
    setDiagRunning(true);
    try {
      const items = await invokeTauri("run_diagnostics");
      setDiagnostics(Array.isArray(items) ? items : []);
      const ok = (items || []).filter((i) => i.passed).length;
      pushLog("INFO", `${t.log.diagDone}: ${ok}/${(items || []).length}`);
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setDiagRunning(false);
    }
  };

  const handleGameToggle = async (enabled) => {
    if (busyRef.current || restartingRef.current || statusRef.current.connecting) return;
    setBusy("mode");
    try {
      await saveConfig({ connectionMode: enabled ? "game" : "normal" }, true);
    } finally {
      setBusy(null);
    }
  };

  const handleAutoBypass = async () => {
    setBusy("autoBypass");
    setAutoBypass(null);
    try {
      const result = await invokeTauri("auto_select_bypass");
      setAutoBypass(result);
      if (result?.success) {
        await saveConfig({ bypassMode: result.mode, ispProfile: "custom" }, true);
        pushLog("SUCCESS", `${t.power.autoSelected}: ${result.name} (${result.latencyMs} ms).`);
      } else {
        pushLog("WARN", t.power.autoFail);
      }
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setBusy(null);
    }
  };

  const handleEmergencyRestore = async () => {
    try {
      const res = await invokeTauri("emergency_sentinel_restore");
      setStatus((prev) => ({
        ...prev,
        isConnected: false,
        desiredConnected: false,
        tunActive: false,
      }));
      prevConnected.current = false;
      setSentinelBanner(null);
      setConnectWarning(null);
      setVerifyResult(null);
      pushLog(res.restored ? "SUCCESS" : "WARN", res.message);
      setLastError(null);
      return res.message;
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
      throw error;
    }
  };

  const closeIssueModal = useCallback(() => setIssueModalOpen(false), []);

  const handleFirstRunApply = async (profile, connectNow) => {
    const patch = {
      firstRunDone: true,
      ispProfile: profile.id,
      ...(profile.preset || {}),
    };
    const saved = await saveConfig(patch, false);
    setFirstRunOpen(false);
    pushLog("INFO", `${lang === "tr" ? "İSS profili seçildi" : "ISP preset selected"}: ${lang === "tr" ? profile.name : profile.nameEn}`);
    if (connectNow) {
      await handleConnect(saved?.config || configRef.current, {
        skipAutoOptimize: Boolean(profile.preset),
      });
    }
  };

  const handleFirstRunSkip = useCallback(async () => {
    await saveConfig({ firstRunDone: true }, false);
    setFirstRunOpen(false);
  }, []);

  const handleSelectIsp = async (ispId) => {
    const found = ISP_PROFILES.find((item) => item.id === ispId);
    if (!found) return;
    const patch = found.preset ? { ispProfile: found.id, ...found.preset } : { ispProfile: "custom" };
    await saveConfig(patch, Boolean(found.preset));
    pushLog("INFO", `${t.settings.isp}: ${lang === "tr" ? found.name : found.nameEn}`);
  };

  const handleToggleUwp = (enabled) => {
    if (busyRef.current || restartingRef.current || statusRef.current.connecting) {
      return Promise.resolve();
    }
    const run = async () => {
      setBusy("uwp");
      setUwpMsg(null);
      setLastError(null);
      try {
        const res = await invokeTauri("toggle_uwp_loopback", { enabled });
        const active = Boolean(res.enabled);
        setConfig((prev) => (prev ? { ...prev, uwpLoopback: active } : prev));
        configRef.current = configRef.current
          ? { ...configRef.current, uwpLoopback: active }
          : configRef.current;
        const friendly = active
          ? lang === "tr"
            ? "Mağaza ve Xbox izni açıldı"
            : "Store & Xbox access enabled"
          : lang === "tr"
          ? "Mağaza ve Xbox izni kapatıldı"
          : "Store & Xbox access disabled";
        setUwpMsg({ ok: true, text: friendly });
        showToast(friendly);
        pushLog("INFO", res.message || friendly);
      } catch (error) {
        const errText = String(error);
        setUwpMsg({ ok: false, text: errText });
        setLastError(errText);
        pushLog("ERROR", errText);
      } finally {
        setBusy(null);
      }
    };
    const queued = saveQueue.current.then(run, run);
    saveQueue.current = queued.catch(() => {});
    return queued;
  };

  const handleRepaired = (report) => {
    setStatus({ ...EMPTY_STATUS });
    prevConnected.current = false;
    setSentinelBanner(null);
    setConnectWarning(null);
    setVerifyResult(null);
    setUwpMsg(null);
    setConfig((prev) => (prev ? { ...prev, uwpLoopback: false, lanSharing: false } : prev));
    if (configRef.current) {
      configRef.current = { ...configRef.current, uwpLoopback: false, lanSharing: false };
    }
    if (report?.success) {
      setLastError(null);
      lastSeenBackendErrorRef.current = null;
    }
    if (report?.summary) {
      pushLog(report.success ? "SUCCESS" : "WARN", report.summary);
    }
  };

  const openRepairCenter = () => {
    setView("settings");
    setSettingsCategory("repair");
    setSettingsFocus("settings-repair");
    setLogsOpen(false);
  };

  const savePorts = async () => {
    const proxyPort = Math.max(1024, Math.min(65535, Number(ports.proxyPort) || 18080));
    const pacPort = Math.max(1024, Math.min(65535, Number(ports.pacPort) || 18081));
    if (proxyPort === pacPort) {
      setLastError(lang === "tr" ? "Proxy ve PAC portu aynı olamaz." : "Proxy and PAC ports must differ.");
      return;
    }
    await saveConfig({ proxyPort, pacPort }, false);
    setPorts({ proxyPort, pacPort });
    pushLog("INFO", t.log.configSaved);
  };

  const copyText = async (key, text) => {
    const ok = await copyToClipboard(text);
    if (!ok) {
      showToast(lang === "tr" ? "Panoya kopyalanamadı" : "Could not copy");
      return;
    }
    setCopied(key);
    showToast(t.actions.copied);
    setTimeout(() => setCopied((cur) => (cur === key ? null : cur)), 1600);
  };

  const handleCopyLogs = async () => {
    if (logs.length === 0) return;
    const dump = logs.map((l) => `[${l.time}] [${l.level}] ${l.text}`).join("\n");
    const ok = await copyToClipboard(dump);
    showToast(
      ok
        ? lang === "tr"
          ? "Loglar panoya kopyalandı"
          : "Logs copied to clipboard"
        : lang === "tr"
        ? "Loglar kopyalanamadı"
        : "Could not copy logs"
    );
  };

  const cliPreview = useMemo(
    () => (config ? `spoofdpi.exe ${buildSpoofDpiArgs(config).join(" ")}` : ""),
    [config]
  );

  const connected = status.isConnected;
  const connecting = status.connecting || busy === "connect";
  const autoWaiting = !connected && !connecting && status.desiredConnected;
  const steadyPhase = useSteadyText(connectPhase, connecting || restarting, 1200);
  const errorInfo = useMemo(() => explainError(lastError, lang), [lastError, lang]);
  const filteredLogs = useMemo(() => {
    const q = logQuery.trim().toLowerCase();
    return logs.filter((item) => {
      if (logFilter !== "ALL" && item.level !== logFilter) return false;
      if (q && !`${item.level} ${item.text}`.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [logs, logFilter, logQuery]);

  const statusTitle = restarting
    ? t.status.restarting
    : connected
    ? t.status.fdpiConnected
    : connecting
    ? t.status.connecting
    : autoWaiting
    ? t.status.autoConnecting
    : t.status.disconnected;

  const statusTone =
    restarting || connecting || autoWaiting
      ? "amber"
      : degradedHealth
      ? "amber"
      : connected
      ? "green"
      : "slate";

  if (!config) {
    return (
      <div className="h-screen w-screen bg-fluent-bg text-slate-200 flex flex-col items-center justify-center gap-4">
        <img
          src="/logo.png"
          alt="LD FDPI"
          className="w-16 h-16 rounded-2xl shadow-lg shadow-blue-500/20"
        />
        <div className="text-sm text-slate-400">
          {runtimeReady ? (lang === "tr" ? "LD FDPI başlatılıyor..." : "Starting LD FDPI...") : t.errors.tauri}
        </div>
        {bootError && (
          <div className="max-w-[320px] text-center text-[11px] text-rose-300 space-y-2">
            <p>{bootError}</p>
            <button
              onClick={() => window.location.reload()}
              className="px-3 py-1.5 rounded-lg bg-slate-800 border border-slate-700 text-slate-200"
            >
              {lang === "tr" ? "Yeniden Dene" : "Retry"}
            </button>
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="flex h-screen w-screen flex-col bg-fluent-bg text-slate-100 overflow-hidden select-none">
      {/* Portrait 52px Top Bar */}
      <header className="h-[52px] shrink-0 flex items-center justify-between gap-2 px-3.5 border-b border-fluent-border bg-fluent-surface/50 backdrop-blur-xl">
        <div className="flex items-center gap-2 min-w-0">
          <img
            src="/logo.png"
            alt="LD FDPI"
            className="w-7 h-7 rounded-lg shadow-md shadow-cyan-500/20 shrink-0"
          />
          <div className="min-w-0 flex items-center gap-1.5">
            <span className="text-sm font-bold tracking-tight text-slate-100 truncate">
              LD FDPI
            </span>
            <span className="px-1.5 py-0.5 rounded-md border border-slate-700/70 bg-slate-900/60 text-[10px] font-mono font-semibold text-slate-300 shrink-0">
              v{appVersion}
            </span>
            {!isAdmin && (
              <span
                title={
                  lang === "tr"
                    ? "Standart kullanıcı yetkisi — Game/TUN modu için yönetici gerekir"
                    : "Standard user privileges — admin required for Game/TUN mode"
                }
                className="px-1.5 py-0.5 rounded-md border border-amber-500/35 bg-amber-500/10 text-[10px] font-semibold text-amber-200 shrink-0"
              >
                {lang === "tr" ? "Sınırlı" : "Limited"}
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {updateInfo && (
            <button
              type="button"
              onClick={handleInstallUpdate}
              disabled={updateBusy}
              title={updateInfo.notes || `v${updateInfo.latest_version}`}
              className="px-2 py-0.5 rounded-lg border border-cyan-400/40 bg-cyan-500/15 text-[10px] font-semibold text-cyan-100 hover:bg-cyan-500/25 disabled:opacity-50"
            >
              {updateBusy ? "..." : `v${updateInfo.latest_version}`}
            </button>
          )}
          {connected && status.networkMs > 0 && (
            <Pill tone="blue">{status.networkMs} ms</Pill>
          )}
        </div>
      </header>

      {/* Connection test result: overlay at the top, never shifts the layout */}
      {verifyResult && (() => {
        const allOk = verifyResult.proxyOk && verifyResult.discordOk && verifyResult.webOk;
        const closed = !connected && !verifyResult.proxyOk;
        const tr = lang === "tr";
        const title = allOk
          ? tr ? "Bağlantınız sorunsuz çalışıyor" : "Your connection works fine"
          : closed
          ? tr ? "Bağlantı kapalı" : "Not connected"
          : tr ? "Bazı yerlere ulaşılamıyor" : "Some sites can't be reached";
        const sub = allOk
          ? tr ? "İnternet ve Discord erişimi normal." : "Internet and Discord access are normal."
          : closed
          ? tr ? "Önce Bağlan düğmesine basın." : "Press Connect first."
          : tr
          ? "Ayarlar → Onarım bölümünden interneti onarabilirsiniz."
          : "You can repair your connection from Settings → Repair.";
        return (
          <div
            role="status"
            aria-live="polite"
            className={`fixed top-[58px] left-3 right-3 z-50 rounded-xl border px-3 py-2.5 shadow-2xl backdrop-blur-xl flex items-start gap-2.5 ${
              allOk
                ? "border-emerald-400/40 bg-emerald-950/90 text-emerald-100"
                : "border-amber-400/40 bg-amber-950/90 text-amber-100"
            }`}
          >
            {allOk ? (
              <CheckCircle2 className="w-5 h-5 text-emerald-300 shrink-0 mt-0.5" />
            ) : (
              <AlertTriangle className="w-5 h-5 text-amber-300 shrink-0 mt-0.5" />
            )}
            <div className="min-w-0 flex-1">
              <div className="text-xs font-semibold">{title}</div>
              <div className="text-[11px] opacity-80 mt-0.5">{sub}</div>
            </div>
            {!allOk && !closed && (
              <button
                type="button"
                onClick={() => {
                  setVerifyResult(null);
                  openRepairCenter();
                }}
                className="shrink-0 px-2.5 py-1 rounded-lg bg-amber-400/20 hover:bg-amber-400/30 border border-amber-300/40 text-[11px] font-semibold text-amber-100"
              >
                {tr ? "Onar" : "Repair"}
              </button>
            )}
            <button
              type="button"
              onClick={() => setVerifyResult(null)}
              aria-label={tr ? "Kapat" : "Dismiss"}
              className="opacity-70 hover:opacity-100 shrink-0"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        );
      })()}

      {/* Floating Toast Overlay (no layout shift) */}
      {toast && (
        <div
          role="status"
          aria-live="polite"
          className="fixed top-[58px] left-3 right-3 z-50 rounded-xl border border-emerald-400/40 bg-emerald-950/90 text-emerald-100 px-3 py-2.5 shadow-2xl backdrop-blur-xl flex items-center justify-between gap-2.5"
        >
          <div className="flex items-center gap-2 min-w-0">
            <CheckCircle2 className="w-4 h-4 text-emerald-300 shrink-0" />
            <span className="text-xs font-medium truncate">{toast}</span>
          </div>
          <button
            type="button"
            onClick={() => setToast(null)}
            aria-label={lang === "tr" ? "Kapat" : "Dismiss"}
            className="opacity-70 hover:opacity-100 shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      )}

      {/* Main Content Canvas (400 x 632 portrait) */}
      <main className="flex-1 min-h-0 flex flex-col">
        {(!runtimeReady ||
          !isOnline ||
          (runtimeReady && !engineFound) ||
          sentinelBanner ||
          connectWarning ||
          degradedHealth ||
          lastError ||
          updateInfo) && (
          <div className="shrink-0 px-3.5 pt-2.5 space-y-2 max-h-[144px] overflow-y-auto">
          {!runtimeReady && (
            <div className="rounded-xl border border-rose-500/40 bg-rose-500/10 p-2.5 text-xs text-rose-200">
              {t.errors.tauri}
            </div>
          )}
          {!isOnline && (
            <div
              role="status"
              aria-live="polite"
              className="rounded-xl border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-200 flex items-center gap-2"
            >
              <AlertTriangle className="w-4 h-4 shrink-0 text-amber-300" />
              <span>
                {lang === "tr"
                  ? "İnternet bağlantısı algılanamıyor (çevrimdışı). Ağ geri geldiğinde durum yenilenecek."
                  : "No internet connection detected (offline). Status will refresh automatically once online."}
              </span>
            </div>
          )}
          {runtimeReady && !engineFound && (
            <div className="rounded-xl border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-200">
              {t.errors.engine}
            </div>
          )}
          {sentinelBanner && (
            <div
              role="status"
              className="rounded-xl border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-100 flex items-start justify-between gap-2"
            >
              <div className="flex items-start gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0 text-amber-300 mt-0.5" />
                <span>{sentinelBanner}</span>
              </div>
              <button
                onClick={() => setSentinelBanner(null)}
                aria-label={lang === "tr" ? "Kapat" : "Dismiss"}
                className="text-amber-300/80 hover:text-amber-100 shrink-0"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
          )}
          {connectWarning && (
            <div
              role="status"
              className="rounded-xl border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-100 flex items-start justify-between gap-2"
            >
              <div className="flex items-start gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0 text-amber-300 mt-0.5" />
                <span>{connectWarning}</span>
              </div>
              <button
                onClick={() => setConnectWarning(null)}
                aria-label={lang === "tr" ? "Kapat" : "Dismiss"}
                className="text-amber-300/80 hover:text-amber-100 shrink-0"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
          )}
          {degradedHealth && (
            <div
              role="status"
              className="rounded-xl border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-100 space-y-2"
            >
              <div className="flex items-start gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0 text-amber-300 mt-0.5" />
                <span>
                  {lang === "tr"
                    ? "Bağlantı aktif görünüyor ancak motor veya hedef doğrulama kesintili."
                    : "Connection appears active, but engine health or target verification is degraded."}
                </span>
              </div>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  onClick={handleVerifyConnectivity}
                  disabled={busy === "verify"}
                  className="px-2.5 py-1 rounded-lg bg-slate-900/70 border border-slate-700 text-[11px] font-semibold text-slate-200 hover:border-cyan-400/50 disabled:opacity-50"
                >
                  {lang === "tr" ? "Şimdi Test Et" : "Test Now"}
                </button>
                <button
                  type="button"
                  onClick={openRepairCenter}
                  className="px-2.5 py-1 rounded-lg bg-emerald-500/15 border border-emerald-400/40 text-[11px] font-semibold text-emerald-200 hover:bg-emerald-500/25"
                >
                  {t.actions.repair}
                </button>
              </div>
            </div>
          )}
          {lastError && (
            <div
              role="alert"
              className="rounded-xl border border-rose-500/40 bg-rose-500/10 p-2.5 text-xs text-rose-200 space-y-2"
            >
              <div className="flex items-start justify-between gap-3">
                <div className="space-y-1 min-w-0">
                  {errorInfo?.title && <div className="font-semibold text-rose-100">{errorInfo.title}</div>}
                  <div className="whitespace-pre-wrap break-words">{lastError}</div>
                  {errorInfo?.hint && <div className="text-[11px] text-rose-200/80">{errorInfo.hint}</div>}
                </div>
                <button
                  onClick={() => setLastError(null)}
                  aria-label={lang === "tr" ? "Hatayı kapat" : "Dismiss error"}
                  className="text-rose-300/80 hover:text-rose-200 shrink-0"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              {errorInfo?.actions?.length > 0 && (
                <div className="flex flex-wrap gap-1.5 pt-0.5">
                  {errorInfo.actions.includes("repair") && (
                    <button
                      type="button"
                      onClick={openRepairCenter}
                      className="px-2.5 py-1 rounded-lg bg-emerald-500/15 border border-emerald-400/40 text-[11px] font-semibold text-emerald-200 hover:bg-emerald-500/25"
                    >
                      {t.actions.repair}
                    </button>
                  )}
                  {errorInfo.actions.includes("autoBypass") && (
                    <button
                      type="button"
                      onClick={handleAutoBypass}
                      disabled={busy === "autoBypass"}
                      className="px-2.5 py-1 rounded-lg bg-cyan-500/15 border border-cyan-400/40 text-[11px] font-semibold text-cyan-200 hover:bg-cyan-500/25 disabled:opacity-50"
                    >
                      {t.power.testNow}
                    </button>
                  )}
                  {errorInfo.actions.includes("ports") && (
                    <button
                      type="button"
                      onClick={() => {
                        setView("settings");
                        setSettingsCategory("advanced");
                        setSettingsFocus("settings-advanced");
                        setLogsOpen(false);
                      }}
                      className="px-2.5 py-1 rounded-lg bg-slate-900/70 border border-slate-700 text-[11px] font-semibold text-slate-200 hover:border-cyan-400/50"
                    >
                      {t.advanced.portsAndCli}
                    </button>
                  )}
                </div>
              )}
            </div>
          )}
          {updateInfo && (
            <div className="rounded-xl border border-cyan-400/40 bg-cyan-500/10 p-2.5 text-xs text-cyan-100 flex items-center justify-between gap-2">
              <div className="min-w-0">
                <div className="font-semibold truncate">
                  {lang === "tr"
                    ? `Yeni sürüm (v${updateInfo.latest_version})`
                    : `Update available (v${updateInfo.latest_version})`}
                </div>
                <div className="text-[11px] text-cyan-200/75 truncate">
                  {updateInfo.notes || (lang === "tr" ? "İmzalı güncelleme hazır." : "Signed update ready.")}
                </div>
                {updateError && <div className="text-rose-200 mt-1 text-[11px]">{updateError}</div>}
              </div>
              <div className="flex shrink-0 gap-1.5">
                <button
                  onClick={() => invokeTauri("open_download_page").catch(() => {})}
                  className="px-2.5 py-1 rounded-lg bg-slate-900/60 border border-slate-600/60 text-slate-200 text-[11px] font-semibold hover:bg-slate-800"
                >
                  {lang === "tr" ? "Sayfa" : "Page"}
                </button>
                <button
                  onClick={handleInstallUpdate}
                  disabled={updateBusy}
                  className="px-2.5 py-1 rounded-lg bg-cyan-500/20 border border-cyan-400/40 text-cyan-100 text-[11px] font-semibold hover:bg-cyan-500/30 disabled:opacity-50"
                >
                  {updateBusy
                    ? lang === "tr" ? "..." : "..."
                    : lang === "tr" ? "Güncelle" : "Update"}
                </button>
              </div>
            </div>
          )}
          </div>
        )}

          {view === "settings" ? (
            <SettingsView
              lang={lang}
              setLang={setLang}
              t={t}
              appVersion={appVersion}
              config={config}
              status={status}
              connected={connected}
              busy={busy}
              isAdmin={isAdmin}
              autostartEffective={autostartEffective}
              autostartWarning={autostartWarning}
              autostartNote={autostartNote}
              setAutostartNote={setAutostartNote}
              benchmarks={benchmarks}
              benchmarking={benchmarking}
              benchmarksManual={benchmarksManual}
              autoBypass={autoBypass}
              diagnostics={diagnostics}
              diagRunning={diagRunning}
              uwpMsg={uwpMsg}
              verifyResult={verifyResult}
              copied={copied}
              ports={ports}
              setPorts={setPorts}
              cliPreview={cliPreview}
              resetArmed={resetArmed}
              logsCount={logs.length}
              category={settingsCategory}
              onCategoryChange={setSettingsCategory}
              focusSection={settingsFocus}
              onClearFocus={() => setSettingsFocus(null)}
              onSaveConfig={saveConfig}
              onAutoBypass={handleAutoBypass}
              onBenchmarkDoh={handleBenchmarkDoh}
              onFastestDoh={handleFastestDoh}
              onSelectIsp={handleSelectIsp}
              onSavePorts={savePorts}
              onGameToggle={handleGameToggle}
              onToggleUwp={handleToggleUwp}
              onCopyText={copyText}
              onResetSettings={handleResetSettings}
              onOpenDataFolder={() =>
                invokeTauri("open_data_folder").catch((e) => setLastError(String(e)))
              }
              onOpenFirstRun={() => setFirstRunOpen(true)}
              onVerifyConnectivity={handleVerifyConnectivity}
              onDiagnostics={handleDiagnostics}
              onEmergencyRestore={handleEmergencyRestore}
              onOpenIssueModal={() => setIssueModalOpen(true)}
              onOpenLogs={() => setLogsOpen(true)}
              onRepaired={handleRepaired}
              onPushLog={pushLog}
            />
          ) : (
            <div className="flex-1 min-h-0 flex flex-col overflow-y-auto px-4 py-3">
          {view === "home" && (
            <div className="max-w-[368px] mx-auto w-full flex-1 flex flex-col items-center justify-between gap-2.5">
              {/* Hero Connect Orb (210px) + Status Text */}
              <div className="flex-1 flex flex-col items-center justify-center gap-2.5 shrink-0">
                <div className="relative w-[210px] h-[210px] flex items-center justify-center">
                  <span
                    className={`absolute -inset-6 rounded-full pointer-events-none ${
                      connected
                        ? "orb-glow-connected"
                        : connecting || autoWaiting || restarting
                        ? "orb-glow-connecting"
                        : "orb-glow-idle"
                    }`}
                  />
                  {connected && (
                    <span className="absolute w-[184px] h-[184px] rounded-full bg-emerald-500/15 animate-pulse-ring" />
                  )}
                  <button
                    onClick={handleToggle}
                    disabled={connecting || busy === "disconnect" || restarting}
                    className={`relative w-[184px] h-[184px] rounded-full border-2 flex flex-col items-center justify-center transition-all shadow-2xl disabled:opacity-60 ${
                      connected
                        ? "border-emerald-400/75 bg-emerald-500/10 text-emerald-300 shadow-emerald-950/50"
                        : connecting || autoWaiting || restarting
                        ? "border-amber-400/65 bg-amber-500/10 text-amber-300 shadow-amber-950/30"
                        : "border-cyan-300/45 bg-cyan-500/5 text-cyan-200 shadow-cyan-950/40 hover:border-cyan-200/80 hover:bg-cyan-500/10"
                    }`}
                  >
                    <span className="absolute inset-3.5 rounded-full border border-current/20" />
                    {connected && !restarting ? (
                      <ShieldCheck className="w-11 h-11" />
                    ) : connecting || autoWaiting || restarting ? (
                      <RefreshCw className="w-10 h-10 animate-spin" />
                    ) : (
                      <Power className="w-11 h-11" />
                    )}
                    <span className={`relative mt-2.5 font-bold tracking-wide ${connected ? "text-[11px]" : "text-lg"}`}>
                      {connected
                        ? t.actions.disconnect
                        : connecting
                        ? t.status.connecting
                        : t.actions.connect}
                    </span>
                  </button>
                </div>

                <div className="text-center space-y-1 px-2">
                  <h2 className="text-xl font-bold tracking-tight text-slate-100">{statusTitle}</h2>
                  <p className="text-[11px] text-slate-400 leading-snug max-w-[290px] mx-auto">
                    {steadyPhase
                      ? steadyPhase
                      : connected
                      ? t.hero.connectedSub
                      : t.hero.disconnectedSub}
                  </p>
                </div>
              </div>

              {/* Bottom Portrait Stack: 3 Horizontal Toggle Rows + Quick Actions */}
              <div className="w-full space-y-2.5 shrink-0">
                <section className="mica-card rounded-2xl divide-y divide-slate-800/70 overflow-hidden">
                  {[
                    {
                      key: "game",
                      icon: Gamepad2,
                      label: t.homeToggles.game,
                      desc: t.homeToggles.gameDesc,
                      checked: config?.connectionMode === "game",
                      disabled: Boolean(busy) || restarting || connecting,
                      onChange: handleGameToggle,
                    },
                    {
                      key: "compat",
                      icon: Globe,
                      label: t.homeToggles.compat,
                      desc: t.homeToggles.compatDesc,
                      checked: Boolean(config?.quicBlock),
                      disabled: Boolean(busy) || restarting || connecting,
                      onChange: (v) => saveConfig({ quicBlock: v, ispProfile: "custom" }, true),
                    },
                    {
                      key: "store",
                      icon: Store,
                      label: t.homeToggles.store,
                      desc: t.homeToggles.storeDesc,
                      checked: Boolean(config?.uwpLoopback),
                      disabled: Boolean(busy) || restarting || connecting,
                      onChange: handleToggleUwp,
                    },
                  ].map((item) => {
                    const RowIcon = item.icon;
                    return (
                      <button
                        key={item.key}
                        type="button"
                        role="switch"
                        aria-checked={item.checked}
                        disabled={item.disabled}
                        onClick={() => !item.disabled && item.onChange(!item.checked)}
                        className="w-full flex items-center justify-between gap-2.5 px-3 py-2.5 text-left hover:bg-slate-800/30 transition-colors disabled:opacity-50"
                      >
                        <RowIcon
                          className={`w-4 h-4 shrink-0 ${
                            item.checked ? "text-cyan-300" : "text-slate-400"
                          }`}
                        />
                        <div className="min-w-0 flex-1">
                          <div className="text-xs font-semibold text-slate-100 leading-tight truncate">
                            {item.label}
                          </div>
                          <div className="text-[10px] text-slate-400 leading-tight truncate mt-0.5">
                            {item.desc}
                          </div>
                        </div>
                        <span
                          className={`w-10 h-[22px] rounded-full p-0.5 shrink-0 transition-colors ${
                            item.checked ? "bg-cyan-500" : "bg-slate-700"
                          }`}
                        >
                          <span
                            className={`block w-[18px] h-[18px] rounded-full bg-white shadow transition-transform ${
                              item.checked ? "translate-x-[18px]" : "translate-x-0"
                            }`}
                          />
                        </span>
                      </button>
                    );
                  })}
                </section>

                <div className="grid grid-cols-2 gap-2">
                  <button
                    type="button"
                    onClick={handleVerifyConnectivity}
                    disabled={busy === "verify"}
                    className="flex items-center justify-center gap-1.5 rounded-xl border border-slate-700/80 bg-slate-900/70 hover:border-cyan-400/40 hover:bg-slate-800/80 py-2.5 px-2.5 text-xs font-semibold text-slate-200 transition-colors disabled:opacity-50"
                  >
                    <Activity className={`w-3.5 h-3.5 text-cyan-300 shrink-0 ${busy === "verify" ? "animate-spin" : ""}`} />
                    <span className="truncate">{t.actions.test}</span>
                  </button>
                  <button
                    type="button"
                    onClick={openRepairCenter}
                    className="flex items-center justify-center gap-1.5 rounded-xl border border-emerald-400/35 bg-emerald-500/15 hover:bg-emerald-500/25 py-2.5 px-2.5 text-xs font-semibold text-emerald-200 transition-colors"
                  >
                    <Wrench className="w-3.5 h-3.5 shrink-0" />
                    <span className="truncate">{t.actions.repairShort}</span>
                  </button>
                </div>
              </div>
            </div>
          )}

          {view === "about" && (
            <div className="max-w-[368px] mx-auto w-full space-y-3 my-auto">
              <section className="mica-card rounded-2xl p-4 space-y-3.5">
                <div className="flex items-center gap-3 min-w-0">
                  <img
                    src="/logo.png"
                    alt="LD FDPI"
                    className="w-11 h-11 rounded-2xl shrink-0"
                  />
                  <div className="min-w-0">
                    <h2 className="text-base font-bold truncate">{t.about.title}</h2>
                    <p className="text-[11px] text-slate-400 leading-snug">{t.about.desc}</p>
                  </div>
                </div>

                <div className="grid grid-cols-2 gap-2.5 text-xs">
                  <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-2.5">
                    <div className="text-[10px] text-slate-400">{t.about.engine}</div>
                    <div className="font-mono text-slate-200 mt-0.5 truncate">{engineVersion}</div>
                  </div>
                  <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-2.5">
                    <div className="text-[10px] text-slate-400">{t.about.version}</div>
                    <div className="font-mono text-slate-200 mt-0.5">v{appVersion}</div>
                  </div>
                  <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-2.5">
                    <div className="text-[10px] text-slate-400">{t.about.admin}</div>
                    <div className="text-slate-200 mt-0.5 truncate">
                      {isAdmin ? t.about.adminYes : t.about.adminNo}
                    </div>
                  </div>
                  <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-2.5">
                    <div className="text-[10px] text-slate-400">{lang === "tr" ? "Otomatik Başlatma" : "Auto-start"}</div>
                    <div className="text-slate-200 mt-0.5 truncate">
                      {autostartEffective
                        ? lang === "tr"
                          ? "Görev Zamanlayıcı"
                          : "Task Scheduler"
                        : "—"}
                    </div>
                  </div>
                </div>

                <div className="rounded-xl bg-amber-500/10 border border-amber-400/25 p-3 text-[11px] text-amber-100/90 space-y-1">
                  <div className="font-semibold">
                    {lang === "tr"
                      ? "Antivirüs / HTTPS Tarama Notu"
                      : "Antivirus / HTTPS Scanning Note"}
                  </div>
                  <p className="text-amber-100/80 leading-relaxed">
                    {lang === "tr"
                      ? "Kaspersky, ESET, Bitdefender veya Avast gibi araçlarda 'HTTPS/SSL tarama' açıksa DPI paket parçalama engellenebilir. Sorun yaşarsanız spoofdpi.exe için istisna ekleyin veya HTTPS taramasını kapatın."
                      : "If HTTPS/SSL scanning is enabled in Kaspersky, ESET, Bitdefender, or Avast, DPI packet splitting may fail. Add an exclusion for spoofdpi.exe or disable HTTPS inspection if connections stall."}
                  </p>
                </div>

                <div className="space-y-1 text-[11px] text-slate-400">
                  <div>{t.about.privacy}</div>
                  <div className="text-[10px] text-slate-500 font-mono select-text truncate">
                    %LOCALAPPDATA%\LD-FDPI\config.json
                  </div>
                </div>

                <div className="pt-0.5">
                  <button
                    type="button"
                    onClick={() => setFirstRunOpen(true)}
                    className="w-full flex items-center justify-center gap-1.5 px-2.5 py-2 rounded-xl border border-cyan-400/30 bg-cyan-500/10 hover:bg-cyan-500/20 text-[11px] font-semibold text-cyan-200"
                  >
                    <Sparkles className="w-3.5 h-3.5 shrink-0" />
                    <span className="truncate">{lang === "tr" ? "Kurulum Sihirbazı" : "Setup Wizard"}</span>
                  </button>
                </div>
              </section>
            </div>
          )}
            </div>
          )}

        {/* Logs drawer */}
        {logsOpen && (
          <div
            role="dialog"
            aria-label={t.logs.title}
            className="fixed left-0 right-0 bottom-[56px] h-[52vh] bg-fluent-surface/95 backdrop-blur-xl border-t border-fluent-border shadow-2xl z-40 flex flex-col"
          >
            <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5 border-b border-slate-800">
              <div className="flex items-center gap-2 text-xs font-semibold text-slate-200">
                <Terminal className="w-4 h-4 text-blue-400" />
                {t.logs.title}
                <span className="text-[10px] text-slate-500">
                  {filteredLogs.length}/{logs.length} {t.logs.count}
                </span>
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={handleCopyLogs}
                  disabled={logs.length === 0}
                  className="flex items-center gap-1 px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-[11px] text-slate-300 disabled:opacity-40"
                >
                  <Copy className="w-3 h-3" /> {t.actions.copy}
                </button>
                <button
                  type="button"
                  onClick={() => setLogs([])}
                  disabled={logs.length === 0}
                  className="flex items-center gap-1 px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-[11px] text-slate-300 disabled:opacity-40"
                >
                  <Trash2 className="w-3 h-3" /> {t.actions.clear}
                </button>
                <button
                  type="button"
                  aria-label={lang === "tr" ? "Logları kapat" : "Close logs"}
                  onClick={() => setLogsOpen(false)}
                  className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-2 px-4 py-2 border-b border-slate-800/80 bg-slate-900/50">
              <div className="flex items-center gap-1">
                {["ALL", "INFO", "SUCCESS", "WARN", "ERROR"].map((lvl) => (
                  <button
                    key={lvl}
                    type="button"
                    aria-pressed={logFilter === lvl}
                    onClick={() => setLogFilter(lvl)}
                    className={`px-2 py-0.5 rounded-md text-[10px] font-mono border transition-colors ${
                      logFilter === lvl
                        ? "border-cyan-400/50 bg-cyan-500/15 text-cyan-200"
                        : "border-slate-800 bg-slate-900/60 text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {lvl === "ALL" ? (lang === "tr" ? "TÜMÜ" : "ALL") : lvl}
                  </button>
                ))}
              </div>
              <div className="relative flex-1 min-w-[140px]">
                <Search className="w-3 h-3 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
                <input
                  value={logQuery}
                  onChange={(e) => setLogQuery(e.target.value)}
                  placeholder={lang === "tr" ? "Loglarda ara..." : "Search logs..."}
                  aria-label={lang === "tr" ? "Loglarda ara" : "Search logs"}
                  className="w-full pl-7 pr-2.5 py-1 rounded-md border border-slate-800 bg-slate-950/70 text-[11px] text-slate-200 placeholder:text-slate-500 focus:outline-none focus:border-cyan-400/50"
                />
              </div>
              <button
                type="button"
                aria-pressed={logAutoScroll}
                onClick={() => setLogAutoScroll((v) => !v)}
                className={`px-2 py-1 rounded-md text-[10px] border ${
                  logAutoScroll
                    ? "border-emerald-500/40 bg-emerald-500/10 text-emerald-200"
                    : "border-slate-700 bg-slate-900/60 text-slate-400"
                }`}
              >
                {logAutoScroll
                  ? lang === "tr"
                    ? "Otomatik kaydır: Açık"
                    : "Auto-scroll: On"
                  : lang === "tr"
                  ? "Otomatik kaydır: Duraklatıldı"
                  : "Auto-scroll: Paused"}
              </button>
            </div>
            <div
              ref={logListRef}
              onScroll={(e) => {
                const el = e.currentTarget;
                const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
                if (!nearBottom && logAutoScroll) setLogAutoScroll(false);
              }}
              className="flex-1 overflow-y-auto px-4 py-2 font-mono text-[11px] space-y-1 select-text"
            >
              {filteredLogs.length === 0 && <div className="text-slate-500 py-4">{t.logs.empty}</div>}
              {filteredLogs.map((item, idx) => (
                <div key={item.id} className="leading-relaxed flex gap-2">
                  <span className="text-slate-600 shrink-0 w-7 text-right">
                    {String(idx + 1).padStart(3, "0")}
                  </span>
                  <div className="min-w-0 break-all">
                    <span className="text-slate-600">[{item.time}]</span>{" "}
                    <span
                      className={
                        item.level === "SUCCESS"
                          ? "text-emerald-400"
                          : item.level === "WARN"
                          ? "text-amber-400"
                          : item.level === "ERROR"
                          ? "text-rose-400"
                          : "text-blue-300"
                      }
                    >
                      [{item.level}]
                    </span>{" "}
                    <span className="text-slate-300">{item.text}</span>
                  </div>
                </div>
              ))}
              <div ref={logEndRef} />
            </div>
          </div>
        )}
        {/* Modals */}
        <FirstRunModal
          open={firstRunOpen}
          lang={lang}
          initialIsp={config.ispProfile || "auto"}
          onApply={handleFirstRunApply}
          onSkip={handleFirstRunSkip}
        />
        <ReportIssueModal
          open={issueModalOpen}
          lang={lang}
          defaultIsp={config.ispProfile || "auto"}
          onClose={closeIssueModal}
        />
      </main>

      {/* Portrait 56px Bottom Navigation */}
      <nav
        aria-label={lang === "tr" ? "Ana gezinme" : "Main navigation"}
        className="h-[56px] shrink-0 grid grid-cols-4 border-t border-fluent-border bg-fluent-surface/65 backdrop-blur-xl px-1.5"
      >
        {[
          { id: "home", label: t.nav.home, icon: Zap },
          { id: "settings", label: t.nav.settings, icon: Settings },
          { id: "about", label: t.nav.about, icon: Info },
        ].map(({ id, label, icon: Icon }) => {
          const active = view === id && !logsOpen;
          return (
            <button
              key={id}
              type="button"
              aria-current={active ? "page" : undefined}
              aria-label={label}
              title={label}
              onClick={() => {
                setView(id);
                setLogsOpen(false);
              }}
              className={`relative flex flex-col items-center justify-center gap-0.5 rounded-xl text-[10px] font-medium transition-colors my-1 ${
                active
                  ? "text-cyan-200 bg-cyan-500/12"
                  : "text-slate-400 hover:text-slate-200 hover:bg-slate-800/35"
              }`}
            >
              <Icon className="w-5 h-5 shrink-0" />
              {active && (
                <span className="absolute bottom-0.5 w-5 h-0.5 rounded-full bg-cyan-300" />
              )}
            </button>
          );
        })}

        <button
          type="button"
          aria-expanded={logsOpen}
          aria-label={t.actions.logs}
          title={t.actions.logs}
          onClick={() => setLogsOpen((value) => !value)}
          className={`relative flex flex-col items-center justify-center gap-0.5 rounded-xl text-[10px] font-medium transition-colors my-1 ${
            logsOpen
              ? "text-cyan-200 bg-cyan-500/12"
              : "text-slate-400 hover:text-slate-200 hover:bg-slate-800/35"
          }`}
        >
          <Terminal className="w-5 h-5 shrink-0" />
          {logs.length > 0 && (
            <span className="absolute top-1 right-2.5 min-w-[16px] h-4 px-1 rounded-full bg-slate-800 border border-slate-700 text-[9px] font-mono leading-4 text-slate-300 text-center">
              {logs.length > 99 ? "99+" : logs.length}
            </span>
          )}
          {logsOpen && (
            <span className="absolute bottom-0.5 w-5 h-0.5 rounded-full bg-cyan-300" />
          )}
        </button>
      </nav>
    </div>
  );
}
