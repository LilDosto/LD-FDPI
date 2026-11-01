import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  ShieldCheck,
  ShieldAlert,
  Power,
  Zap,
  Globe,
  Gamepad2,
  Gauge,
  Activity,
  Terminal,
  Settings,
  Info,
  RefreshCw,
  Copy,
  Check,
  ChevronDown,
  RotateCcw,
  Wifi,
  Smartphone,
  Lock,
  Cpu,
  Trash2,
  AlertTriangle,
  CheckCircle2,
  XCircle,
  X,
  Languages,
  Sparkles,
  Server,
} from "lucide-react";
import { QRCodeSVG } from "qrcode.react";
import { TEXT } from "./i18n";
import {
  invokeTauri,
  sanitizeText,
  isTauriRuntime,
  buildSpoofDpiArgs,
  SPOOFDPI_VERSION,
} from "./utils/tauriBridge";

const EMPTY_STATUS = {
  isConnected: false,
  desiredConnected: false,
  connecting: false,
  engineAlive: false,
  proxyRouted: false,
  discordVerified: false,
  webVerified: false,
  latencyMs: 0,
  lastError: null,
};

const engineConfigFrom = (cfg) => ({
  connectionMode: cfg.connectionMode,
  bypassMode: cfg.bypassMode,
  chunkSize: cfg.chunkSize,
  dohProvider: cfg.dohProvider,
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

export default function App() {
  const [lang, setLang] = useState("tr");
  const t = TEXT[lang];

  const [view, setView] = useState("home");
  const [runtimeReady] = useState(() => isTauriRuntime());
  const [config, setConfig] = useState(null);
  const [status, setStatus] = useState(EMPTY_STATUS);
  const [busy, setBusy] = useState(null);
  const [lastError, setLastError] = useState(null);
  const [engineFound, setEngineFound] = useState(true);
  const [engineVersion, setEngineVersion] = useState(`SpoofDPI ${SPOOFDPI_VERSION}`);
  const [localIp, setLocalIp] = useState("127.0.0.1");
  const [isAdmin, setIsAdmin] = useState(false);
  const [appVersion, setAppVersion] = useState("1.0.0");
  const [autostartEffective, setAutostartEffective] = useState(false);
  const [autostartWarning, setAutostartWarning] = useState(null);

  const [logs, setLogs] = useState([]);
  const [logsOpen, setLogsOpen] = useState(false);
  const [benchmarks, setBenchmarks] = useState([]);
  const [benchmarking, setBenchmarking] = useState(false);
  const [diagnostics, setDiagnostics] = useState(null);
  const [diagRunning, setDiagRunning] = useState(false);
  const [copied, setCopied] = useState(null);
  const [ports, setPorts] = useState({ proxyPort: 8080, pacPort: 8081 });
  const [lanWarn, setLanWarn] = useState(false);
  const [autostartNote, setAutostartNote] = useState(false);

  const logEndRef = useRef(null);
  const prevConnected = useRef(false);

  const pushLog = (level, message) => {
    const now = new Date();
    setLogs((prev) => [
      ...prev.slice(-249),
      {
        id: `${Date.now()}-${Math.random()}`,
        time: now.toTimeString().split(" ")[0],
        level,
        text: sanitizeText(String(message ?? "")),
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
        setConfig(s.config);
        setPorts({ proxyPort: s.config.proxyPort, pacPort: s.config.pacPort });
        setEngineFound(s.engineFound);
        setEngineVersion(s.engineVersion);
        setLocalIp(s.localIp);
        setIsAdmin(s.isAdmin);
        setAppVersion(s.appVersion);
        setAutostartEffective(s.autostartEffective);
        setAutostartWarning(s.autostartError);
        setStatus({
          ...EMPTY_STATUS,
          isConnected: s.isConnected,
          desiredConnected: s.desiredConnected,
          connecting: s.connecting,
          lastError: s.lastError,
        });
        prevConnected.current = s.isConnected;

        pushLog("INFO", `LD FDPI ${s.appVersion} — ${s.engineVersion}`);
        if (s.sentinelRecovered) {
          pushLog("WARN", "Sentinel: önceki oturumdan kalan proxy ayarları geri yüklendi.");
        }
        if (!s.engineFound) pushLog("ERROR", t.errors.engine);
        if (s.autostartError) pushLog("WARN", `Otomatik başlatma: ${s.autostartError}`);
        if (s.isConnected) pushLog("SUCCESS", t.log.connected);
        else if (s.desiredConnected) pushLog("INFO", t.log.auto);
      } catch (error) {
        if (!cancelled) {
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

  // Cheap status polling; the Rust supervisor does the heavy health checks.
  useEffect(() => {
    if (!runtimeReady) return undefined;
    let cancelled = false;

    const tick = async () => {
      try {
        const s = await invokeTauri("get_status");
        if (cancelled) return;
        setStatus((prev) => ({ ...prev, ...s }));
        if (s.isConnected && !prevConnected.current) pushLog("SUCCESS", t.log.connected);
        if (!s.isConnected && prevConnected.current) pushLog("INFO", t.log.disconnected);
        prevConnected.current = s.isConnected;
        if (s.lastError) setLastError(s.lastError);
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
  }, [runtimeReady, lang]);

  useEffect(() => {
    if (logsOpen && logEndRef.current) {
      logEndRef.current.scrollIntoView({ behavior: "smooth", block: "end" });
    }
  }, [logs, logsOpen]);

  const saveConfig = async (patch, restartIfConnected = false) => {
    const previous = config;
    const next = { ...config, ...patch };
    setConfig(next);
    if (patch.proxyPort || patch.pacPort) {
      setPorts({
        proxyPort: next.proxyPort,
        pacPort: next.pacPort,
      });
    }
    try {
      const res = await invokeTauri("save_config", { config: next });
      setConfig(res.config);
      setAutostartEffective(res.autostartEffective);
      setAutostartWarning(res.warning || null);
      if (res.warning) {
        pushLog("WARN", res.warning);
      }
      if (restartIfConnected && status.isConnected) {
        const restarted = await invokeTauri("soft_restart_engine", {
          config: engineConfigFrom(res.config),
        });
        pushLog("SUCCESS", restarted.message || t.log.restart);
      }
      return res;
    } catch (error) {
      setConfig(previous);
      setLastError(String(error));
      pushLog("ERROR", String(error));
      return { config: previous, autostartEffective, warning: String(error) };
    }
  };

  const handleConnect = async () => {
    if (!config) return;
    setBusy("connect");
    setLastError(null);
    pushLog("INFO", t.log.connecting);
    try {
      const res = await invokeTauri("start_connection", {
        config: engineConfigFrom(config),
      });
      setStatus((prev) => ({
        ...prev,
        isConnected: true,
        desiredConnected: true,
        connecting: false,
        discordVerified: Boolean(res.discordVerified),
        webVerified: Boolean(res.webVerified),
        latencyMs: res.latencyMs || 0,
      }));
      pushLog("SUCCESS", res.message);
      if (res.warning) pushLog("WARN", res.warning);
      prevConnected.current = true;
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
      setStatus((prev) => ({ ...prev, isConnected: false, connecting: false }));
    } finally {
      setBusy(null);
    }
  };

  const handleDisconnect = async () => {
    setBusy("disconnect");
    try {
      const res = await invokeTauri("stop_connection");
      setStatus((prev) => ({
        ...prev,
        isConnected: false,
        desiredConnected: false,
        connecting: false,
        discordVerified: false,
        webVerified: false,
        latencyMs: 0,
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

  const handleLan = async (enabled) => {
    if (!config) return;
    setBusy("lan");
    try {
      const res = await invokeTauri("toggle_lan_sharing", {
        enabled,
        proxyPort: config.proxyPort,
        pacPort: config.pacPort,
      });
      setConfig((prev) => ({ ...prev, lanSharing: enabled }));
      setLanWarn(enabled && !res.firewallRuleUpdated);
      pushLog(enabled ? "SUCCESS" : "INFO", res.message);
      setLastError(null);
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setBusy(null);
    }
  };

  const handleFastestDoh = async () => {
    setBenchmarking(true);
    try {
      const results = await invokeTauri("benchmark_doh_resolvers");
      if (Array.isArray(results)) setBenchmarks(results);
      const best = results?.find((r) => r.reachable);
      if (!best) {
        pushLog("WARN", "Hiçbir DoH uç noktasına ulaşılamadı.");
        return;
      }
      await saveConfig({ dohProvider: best.id }, true);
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
      pushLog("INFO", `Tanılama: ${ok}/${(items || []).length} kontrol başarılı.`);
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    } finally {
      setDiagRunning(false);
    }
  };

  const handleEmergencyRestore = async () => {
    try {
      const res = await invokeTauri("emergency_sentinel_restore");
      setStatus((prev) => ({ ...prev, isConnected: false, desiredConnected: false }));
      prevConnected.current = false;
      pushLog(res.restored ? "SUCCESS" : "WARN", res.message);
      setLastError(null);
    } catch (error) {
      setLastError(String(error));
      pushLog("ERROR", String(error));
    }
  };

  const savePorts = async () => {
    const proxyPort = Math.max(1024, Math.min(65535, Number(ports.proxyPort) || 8080));
    const pacPort = Math.max(1024, Math.min(65535, Number(ports.pacPort) || 8081));
    if (proxyPort === pacPort) {
      setLastError(lang === "tr" ? "Proxy ve PAC portu aynı olamaz." : "Proxy and PAC ports must differ.");
      return;
    }
    await saveConfig({ proxyPort, pacPort }, false);
    setPorts({ proxyPort, pacPort });
    pushLog("INFO", t.log.configSaved);
  };

  const copyText = async (key, text) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const area = document.createElement("textarea");
      area.value = text;
      document.body.appendChild(area);
      area.select();
      try {
        document.execCommand("copy");
      } finally {
        document.body.removeChild(area);
      }
    }
    setCopied(key);
    setTimeout(() => setCopied(null), 1600);
  };

  const pacUrl = `http://${localIp}:${config?.pacPort ?? 8081}/proxy.pac`;
  const manualProxy = `${localIp}:${config?.proxyPort ?? 8080}`;

  const cliPreview = useMemo(
    () => (config ? `spoofdpi.exe ${buildSpoofDpiArgs(config).join(" ")}` : ""),
    [config]
  );

  const connected = status.isConnected;
  const connecting = status.connecting || busy === "connect";
  const autoWaiting = !connected && !connecting && status.desiredConnected;

  const statusTitle = connected
    ? t.status.connected
    : connecting
    ? t.status.connecting
    : autoWaiting
    ? t.status.autoConnecting
    : t.status.disconnected;

  const statusTone = connected ? "green" : connecting || autoWaiting ? "amber" : "slate";

  if (!config) {
    return (
      <div className="h-screen w-screen bg-fluent-bg text-slate-200 flex flex-col items-center justify-center gap-4">
        <img
          src="/logo.svg"
          alt="LD FDPI"
          className="w-16 h-16 rounded-2xl shadow-lg shadow-blue-500/20"
        />
        <div className="text-sm text-slate-400">
          {runtimeReady ? "LD FDPI başlatılıyor..." : t.errors.tauri}
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-screen w-screen bg-fluent-bg text-slate-100 overflow-hidden select-none">
      {/* Sidebar */}
      <aside className="w-[230px] shrink-0 bg-fluent-surface border-r border-fluent-border flex flex-col p-4">
        <div className="flex items-center gap-3 px-1.5 py-2 mb-6">
          <img
            src="/logo.svg"
            alt="LD FDPI"
            className="w-11 h-11 rounded-xl shadow-lg shadow-blue-500/20 ring-1 ring-white/10"
          />
          <div>
            <div className="font-bold text-base leading-none">LD FDPI</div>
            <div className="text-[10px] text-slate-400 mt-1">Local Proxy · DPI Bypass</div>
          </div>
        </div>

        <nav className="space-y-1">
          {[
            { id: "home", label: t.nav.home, icon: Zap },
            { id: "settings", label: t.nav.settings, icon: Settings },
            { id: "about", label: t.nav.about, icon: Info },
          ].map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              onClick={() => setView(id)}
              className={`w-full flex items-center gap-3 px-3.5 py-2.5 rounded-xl text-sm font-medium transition-all ${
                view === id
                  ? "bg-blue-600/20 text-blue-200 border border-blue-500/40"
                  : "text-slate-400 hover:text-slate-200 hover:bg-slate-800/50 border border-transparent"
              }`}
            >
              <Icon className="w-4 h-4" />
              {label}
            </button>
          ))}
        </nav>

        <div className="mt-auto space-y-3">
          <div className="rounded-xl border border-fluent-border bg-slate-900/60 p-3 space-y-2">
            <div className="flex items-center justify-between text-[11px] text-slate-400">
              <span className="flex items-center gap-1.5">
                <Cpu className="w-3.5 h-3.5 text-cyan-400" /> Motor
              </span>
              <span className="font-mono text-slate-300">{engineVersion.replace("spoofdpi ", "")}</span>
            </div>
            <div className="flex items-center justify-between text-[11px] text-slate-400">
              <span className="flex items-center gap-1.5">
                <Lock className="w-3.5 h-3.5 text-emerald-400" /> Yetki
              </span>
              <span className={isAdmin ? "text-emerald-400" : "text-amber-400"}>
                {isAdmin ? t.about.adminYes : t.about.adminNo}
              </span>
            </div>
            <div className="flex items-center justify-between text-[11px] text-slate-400">
              <span className="flex items-center gap-1.5">
                <Server className="w-3.5 h-3.5 text-blue-400" /> v{appVersion}
              </span>
              <span className={engineFound ? "text-emerald-400" : "text-rose-400"}>
                {engineFound ? "OK" : "EKSİK"}
              </span>
            </div>
          </div>

          <button
            onClick={() => setLang(lang === "tr" ? "en" : "tr")}
            className="w-full flex items-center justify-center gap-2 py-2 rounded-lg bg-slate-800/70 hover:bg-slate-800 border border-slate-700/60 text-xs text-slate-300"
          >
            <Languages className="w-3.5 h-3.5" />
            {lang === "tr" ? "Türkçe / English" : "English / Türkçe"}
          </button>
        </div>
      </aside>

      {/* Main */}
      <main className="flex-1 min-w-0 flex flex-col">
        <header className="flex items-center justify-between gap-4 px-6 py-4 border-b border-fluent-border bg-fluent-surface/40">
          <div>
            <h1 className="text-lg font-bold">{t.nav[view]}</h1>
            <p className="text-xs text-slate-400 mt-0.5">
              {connected
                ? `${localIp}:${config.proxyPort} · ${config.dohProvider.toUpperCase()}`
                : t.settings.subtitle}
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              onClick={() => setLogsOpen((v) => !v)}
              className="flex items-center gap-2 px-3 py-2 rounded-xl bg-slate-800/70 hover:bg-slate-800 border border-slate-700 text-xs text-slate-300"
            >
              <Terminal className="w-4 h-4 text-blue-400" />
              {t.actions.logs}
              {logs.length > 0 && (
                <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-slate-700 text-slate-300">
                  {logs.length}
                </span>
              )}
            </button>
            <Pill tone={statusTone}>
              <span className="w-1.5 h-1.5 rounded-full bg-current" />
              {statusTitle}
            </Pill>
          </div>
        </header>

        <div className="flex-1 overflow-y-auto p-6 space-y-5">
          {!runtimeReady && (
            <div className="rounded-xl border border-rose-500/40 bg-rose-500/10 p-3 text-xs text-rose-200">
              {t.errors.tauri}
            </div>
          )}
          {runtimeReady && !engineFound && (
            <div className="rounded-xl border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-200">
              {t.errors.engine}
            </div>
          )}
          {lastError && (
            <div className="rounded-xl border border-rose-500/40 bg-rose-500/10 p-3 text-xs text-rose-200 flex items-start justify-between gap-3">
              <div className="whitespace-pre-wrap">{lastError}</div>
              <button onClick={() => setLastError(null)} className="text-rose-300/80 hover:text-rose-200 shrink-0">
                <X className="w-4 h-4" />
              </button>
            </div>
          )}

          {view === "home" && (
            <>
              {/* Hero */}
              <section className="mica-card rounded-3xl px-6 py-8 flex flex-col items-center text-center relative overflow-hidden">
                <div
                  className={`absolute -top-24 w-72 h-72 rounded-full blur-3xl ${
                    connected ? "bg-emerald-500/10" : "bg-blue-500/10"
                  }`}
                />
                <div className="relative flex items-center justify-center">
                  {connected && (
                    <span className="absolute inline-flex h-28 w-28 rounded-full bg-emerald-500/25 animate-pulse-ring" />
                  )}
                  <div
                    className={`relative w-28 h-28 rounded-full flex items-center justify-center border-2 transition-colors ${
                      connected
                        ? "bg-emerald-500/15 border-emerald-500/50 text-emerald-300"
                        : connecting || autoWaiting
                        ? "bg-amber-500/10 border-amber-500/40 text-amber-300"
                        : "bg-slate-800/70 border-slate-700 text-slate-500"
                    }`}
                  >
                    {connected ? (
                      <ShieldCheck className="w-12 h-12" />
                    ) : connecting || autoWaiting ? (
                      <RefreshCw className="w-11 h-11 animate-spin" />
                    ) : (
                      <ShieldAlert className="w-12 h-12" />
                    )}
                  </div>
                </div>

                <h2 className="text-2xl font-bold mt-5">{statusTitle}</h2>
                <p className="text-xs text-slate-400 mt-1 max-w-md">
                  {connected ? t.hero.connectedSub : t.hero.disconnectedSub}
                </p>

                <div className="flex flex-wrap items-center justify-center gap-2 mt-3 min-h-[26px]">
                  {connected && status.latencyMs > 0 && (
                    <Pill tone="blue">
                      <Activity className="w-3 h-3" /> {status.latencyMs} ms
                    </Pill>
                  )}
                  {connected && status.discordVerified && (
                    <Pill tone="green">discord.com TLS</Pill>
                  )}
                  {connected && status.webVerified && <Pill tone="green">web TLS</Pill>}
                  {connected && <Pill tone="slate">{config.dohProvider.toUpperCase()} DoH</Pill>}
                </div>

                <button
                  onClick={handleToggle}
                  disabled={connecting || busy === "disconnect" || busy === "lan"}
                  className={`mt-6 min-w-[240px] px-8 py-4 rounded-2xl text-sm font-bold flex items-center justify-center gap-2.5 transition-all shadow-lg disabled:opacity-60 ${
                    connected
                      ? "bg-rose-600 hover:bg-rose-500 text-white shadow-rose-600/20"
                      : "bg-gradient-to-r from-blue-600 to-cyan-500 hover:from-blue-500 hover:to-cyan-400 text-white shadow-blue-600/20"
                  }`}
                >
                  {connecting ? (
                    <RefreshCw className="w-5 h-5 animate-spin" />
                  ) : (
                    <Power className="w-5 h-5" />
                  )}
                  {connecting
                    ? t.status.connecting
                    : connected
                    ? t.actions.disconnect
                    : t.actions.connect}
                </button>

                <div className="text-[11px] text-slate-500 mt-3">
                  {config.autoConnect ? t.hero.autoOn : t.hero.autoOff}
                </div>
              </section>

              {/* Three essential choices */}
              <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
                {/* Mode */}
                <section className="mica-card rounded-2xl p-5 space-y-3">
                  <div className="flex items-center gap-2 text-sm font-semibold text-slate-200">
                    <Globe className="w-4 h-4 text-blue-400" />
                    {t.mode.title}
                  </div>
                  {[
                    {
                      id: "normal",
                      label: t.mode.normal,
                      desc: t.mode.normalDesc,
                      icon: Globe,
                    },
                    {
                      id: "game",
                      label: t.mode.game,
                      desc: t.mode.gameDesc,
                      icon: Gamepad2,
                    },
                  ].map(({ id, label, desc, icon: Icon }) => {
                    const active = config.connectionMode === id;
                    return (
                      <button
                        key={id}
                        onClick={() => saveConfig({ connectionMode: id }, true)}
                        className={`w-full text-left p-3 rounded-xl border transition-all ${
                          active
                            ? "bg-blue-600/15 border-blue-500/60"
                            : "bg-slate-900/50 border-slate-800 hover:border-slate-700"
                        }`}
                      >
                        <div className="flex items-center gap-2">
                          <Icon className={`w-4 h-4 ${active ? "text-blue-300" : "text-slate-400"}`} />
                          <span className="text-sm font-semibold text-slate-100">{label}</span>
                          {active && <Check className="w-3.5 h-3.5 text-blue-300 ml-auto" />}
                        </div>
                        <p className="text-[11px] text-slate-400 mt-1 leading-relaxed">{desc}</p>
                      </button>
                    );
                  })}
                  <p className="text-[10px] text-slate-500 leading-relaxed">{t.mode.gameNote}</p>
                </section>

                {/* Bypass strength */}
                <section className="mica-card rounded-2xl p-5 space-y-3">
                  <div className="flex items-center gap-2 text-sm font-semibold text-slate-200">
                    <Gauge className="w-4 h-4 text-cyan-400" />
                    {t.power.title}
                  </div>
                  <div className="space-y-2">
                    {[
                      { mode: 0, label: t.power.turbo, desc: t.power.turboDesc },
                      { mode: 1, label: t.power.balanced, desc: t.power.balancedDesc },
                      { mode: 2, label: t.power.strong, desc: t.power.strongDesc },
                    ].map(({ mode, label, desc }) => {
                      const active = config.bypassMode === mode;
                      return (
                        <button
                          key={mode}
                          onClick={() => saveConfig({ bypassMode: mode }, true)}
                          className={`w-full text-left px-3 py-2.5 rounded-xl border transition-all flex items-center justify-between gap-2 ${
                            active
                              ? "bg-cyan-500/10 border-cyan-500/50"
                              : "bg-slate-900/50 border-slate-800 hover:border-slate-700"
                          }`}
                        >
                          <div>
                            <div className="text-sm font-semibold text-slate-100">{label}</div>
                            <div className="text-[10px] text-slate-400 mt-0.5">{desc}</div>
                          </div>
                          <span
                            className={`w-2 h-2 rounded-full shrink-0 ${
                              active ? "bg-cyan-400" : "bg-slate-600"
                            }`}
                          />
                        </button>
                      );
                    })}
                  </div>
                  {config.bypassMode === 1 && (
                    <div className="flex items-center gap-2 pt-1">
                      {[4, 8, 16].map((size) => (
                        <button
                          key={size}
                          onClick={() => saveConfig({ chunkSize: size }, true)}
                          className={`flex-1 py-1.5 rounded-lg text-[11px] font-mono border transition ${
                            config.chunkSize === size
                              ? "bg-blue-600/20 border-blue-500/60 text-blue-200"
                              : "bg-slate-900/60 border-slate-800 text-slate-400 hover:text-slate-200"
                          }`}
                        >
                          {size} B
                        </button>
                      ))}
                    </div>
                  )}
                </section>

                {/* DNS */}
                <section className="mica-card rounded-2xl p-5 space-y-3">
                  <div className="flex items-center gap-2 text-sm font-semibold text-slate-200">
                    <Wifi className="w-4 h-4 text-emerald-400" />
                    {t.dns.title}
                  </div>
                  <p className="text-[11px] text-slate-400">{t.dns.subtitle}</p>
                  <select
                    value={config.dohProvider}
                    onChange={(e) => saveConfig({ dohProvider: e.target.value }, true)}
                    className="w-full rounded-xl bg-slate-900 border border-slate-700 px-3 py-2.5 text-sm text-slate-100 focus:outline-none focus:border-blue-500"
                  >
                    <option value="cloudflare">Cloudflare · 1.1.1.1</option>
                    <option value="google">Google · 8.8.8.8</option>
                    <option value="adguard">AdGuard · 94.140.14.14</option>
                  </select>
                  <button
                    onClick={handleFastestDoh}
                    disabled={benchmarking}
                    className="w-full flex items-center justify-center gap-2 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-xs font-semibold text-cyan-300 disabled:opacity-60"
                  >
                    <Sparkles className={`w-3.5 h-3.5 ${benchmarking ? "animate-spin" : ""}`} />
                    {benchmarking ? "..." : t.actions.fastest}
                  </button>
                  <div className="text-[10px] text-slate-500 font-mono truncate">
                    {config.dohProvider === "cloudflare"
                      ? "https://1.1.1.1/dns-query"
                      : config.dohProvider === "google"
                      ? "https://8.8.8.8/dns-query"
                      : "https://94.140.14.14/dns-query"}
                  </div>
                </section>
              </div>

              {/* Advanced (collapsed) */}
              <details className="mica-card rounded-2xl overflow-hidden group">
                <summary className="cursor-pointer list-none px-5 py-3.5 flex items-center justify-between text-sm font-semibold text-slate-300">
                  <span className="flex items-center gap-2">
                    <Settings className="w-4 h-4 text-slate-400" />
                    {t.advanced.title}
                  </span>
                  <ChevronDown className="w-4 h-4 text-slate-400 transition-transform group-open:rotate-180" />
                </summary>
                <div className="border-t border-fluent-border px-5 py-4 space-y-5">
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                    <div>
                      <div className="text-xs font-semibold text-slate-300 mb-2">{t.advanced.ports}</div>
                      <div className="flex items-end gap-2">
                        <label className="flex-1 text-[11px] text-slate-400">
                          {t.advanced.proxyPort}
                          <input
                            type="number"
                            value={ports.proxyPort}
                            onChange={(e) => setPorts((p) => ({ ...p, proxyPort: e.target.value }))}
                            className="mt-1 w-full rounded-lg bg-slate-900 border border-slate-700 px-2.5 py-1.5 text-xs font-mono text-slate-100"
                          />
                        </label>
                        <label className="flex-1 text-[11px] text-slate-400">
                          {t.advanced.pacPort}
                          <input
                            type="number"
                            value={ports.pacPort}
                            onChange={(e) => setPorts((p) => ({ ...p, pacPort: e.target.value }))}
                            className="mt-1 w-full rounded-lg bg-slate-900 border border-slate-700 px-2.5 py-1.5 text-xs font-mono text-slate-100"
                          />
                        </label>
                        <button
                          onClick={savePorts}
                          className="px-3 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 text-xs font-semibold"
                        >
                          {t.actions.save}
                        </button>
                      </div>
                      <div className="text-[10px] text-slate-500 mt-1.5">{t.advanced.portsHint}</div>
                    </div>

                    <div>
                      <div className="text-xs font-semibold text-slate-300 mb-2">{t.advanced.cli}</div>
                      <code className="block text-[10px] font-mono text-slate-400 bg-slate-950/70 border border-slate-800 rounded-lg p-2 break-all leading-relaxed">
                        {cliPreview}
                      </code>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      onClick={handleDiagnostics}
                      disabled={diagRunning}
                      className="flex items-center gap-2 px-3 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-xs font-semibold text-slate-200 disabled:opacity-60"
                    >
                      <Activity className={`w-3.5 h-3.5 text-cyan-400 ${diagRunning ? "animate-spin" : ""}`} />
                      {t.advanced.diagnostics}
                    </button>
                    <button
                      onClick={handleEmergencyRestore}
                      className="flex items-center gap-2 px-3 py-2 rounded-xl bg-amber-500/10 hover:bg-amber-500/20 border border-amber-500/30 text-xs font-semibold text-amber-300"
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                      {t.actions.restore}
                    </button>
                    <button
                      onClick={handleConnect}
                      className="flex items-center gap-2 px-3 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-xs font-semibold text-slate-200"
                    >
                      <Activity className="w-3.5 h-3.5 text-emerald-400" />
                      {t.actions.test}
                    </button>
                  </div>

                  <div className="text-[10px] text-slate-500 leading-relaxed">
                    {t.advanced.diagnosticsDesc} {t.advanced.emergencyDesc}
                  </div>

                  {diagnostics && (
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-1.5">
                      {diagnostics.map((item) => (
                        <div
                          key={item.id}
                          className="flex items-start gap-2 px-2.5 py-2 rounded-lg bg-slate-900/60 border border-slate-800"
                        >
                          {item.passed ? (
                            <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 mt-0.5 shrink-0" />
                          ) : (
                            <XCircle className="w-3.5 h-3.5 text-rose-400 mt-0.5 shrink-0" />
                          )}
                          <div className="min-w-0">
                            <div className="text-[11px] font-medium text-slate-200">{item.name}</div>
                            <div className="text-[10px] text-slate-500 font-mono break-all">{item.detail}</div>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </details>
            </>
          )}

          {view === "settings" && (
            <>
              <section className="mica-card rounded-2xl p-5">
                <div className="flex items-center gap-2 text-sm font-semibold text-slate-200 mb-1">
                  <Power className="w-4 h-4 text-blue-400" />
                  {t.settings.startup}
                </div>
                <div className="divide-y divide-slate-800/70">
                  <Toggle
                    checked={Boolean(config.autoStart)}
                    onChange={async (value) => {
                      await saveConfig({ autoStart: value });
                      setAutostartNote(true);
                      pushLog(value ? "INFO" : "INFO", `${t.settings.autoStart}: ${value ? "ON" : "OFF"}`);
                    }}
                    label={t.settings.autoStart}
                    desc={t.settings.autoStartDesc}
                  />
                  <Toggle
                    checked={Boolean(config.autoConnect)}
                    onChange={(value) => saveConfig({ autoConnect: value })}
                    label={t.settings.autoConnect}
                    desc={t.settings.autoConnectDesc}
                  />
                  <Toggle
                    checked={Boolean(config.minimizeToTray)}
                    onChange={(value) => saveConfig({ minimizeToTray: value })}
                    label={t.settings.minimize}
                    desc={t.settings.minimizeDesc}
                  />
                </div>
                {autostartWarning && (
                  <div className="mt-2 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-200">
                    {t.errors.autostart} {autostartWarning}
                  </div>
                )}
                {!isAdmin && (
                  <div className="mt-2 rounded-lg border border-slate-700 bg-slate-900/60 px-3 py-2 text-[11px] text-slate-400">
                    {t.settings.adminNote}
                  </div>
                )}
                {autostartNote && autostartEffective && (
                  <div className="mt-2 text-[11px] text-emerald-400">
                    {lang === "tr" ? "Görev Zamanlayıcı görevi aktif." : "Task Scheduler entry is active."}
                  </div>
                )}
              </section>

              <section className="mica-card rounded-2xl p-5">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2 text-sm font-semibold text-slate-200">
                    <Smartphone className="w-4 h-4 text-emerald-400" />
                    {t.settings.lan}
                  </div>
                  <Pill tone={config.lanSharing ? "green" : "slate"}>
                    {config.lanSharing ? t.settings.lanEnabled : t.settings.lanDisabled}
                  </Pill>
                </div>
                <div className="mt-1">
                  <Toggle
                    checked={Boolean(config.lanSharing)}
                    onChange={handleLan}
                    disabled={busy === "lan"}
                    label={t.settings.lan}
                    desc={t.settings.lanDesc}
                  />
                </div>

                {config.lanSharing && (
                  <div className="grid grid-cols-1 lg:grid-cols-3 gap-3 mt-3">
                    <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-3">
                      <div className="text-[11px] text-slate-400">{t.settings.manual}</div>
                      <div className="flex items-center justify-between gap-2 mt-1">
                        <code className="text-xs font-mono text-blue-300 truncate">{manualProxy}</code>
                        <button
                          onClick={() => copyText("manual", manualProxy)}
                          className="text-slate-400 hover:text-white"
                        >
                          {copied === "manual" ? (
                            <Check className="w-3.5 h-3.5 text-emerald-400" />
                          ) : (
                            <Copy className="w-3.5 h-3.5" />
                          )}
                        </button>
                      </div>
                    </div>
                    <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-3">
                      <div className="text-[11px] text-slate-400">{t.settings.pacUrl}</div>
                      <div className="flex items-center justify-between gap-2 mt-1">
                        <code className="text-xs font-mono text-cyan-300 truncate">{pacUrl}</code>
                        <button
                          onClick={() => copyText("pac", pacUrl)}
                          className="text-slate-400 hover:text-white"
                        >
                          {copied === "pac" ? (
                            <Check className="w-3.5 h-3.5 text-emerald-400" />
                          ) : (
                            <Copy className="w-3.5 h-3.5" />
                          )}
                        </button>
                      </div>
                    </div>
                    <div className="rounded-xl bg-white p-2 flex items-center justify-center">
                      <QRCodeSVG value={pacUrl} size={86} level="M" />
                    </div>
                  </div>
                )}
                {lanWarn && (
                  <div className="mt-2 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-200">
                    {t.settings.firewallWarn}
                  </div>
                )}
              </section>

              <section className="mica-card rounded-2xl p-5 flex items-center justify-between">
                <div className="flex items-center gap-2 text-sm font-semibold text-slate-200">
                  <Languages className="w-4 h-4 text-cyan-400" />
                  {t.settings.language}
                </div>
                <div className="flex gap-2">
                  {["tr", "en"].map((code) => (
                    <button
                      key={code}
                      onClick={() => setLang(code)}
                      className={`px-4 py-1.5 rounded-lg text-xs font-semibold border ${
                        lang === code
                          ? "bg-blue-600/20 border-blue-500/60 text-blue-200"
                          : "bg-slate-900/60 border-slate-800 text-slate-400"
                      }`}
                    >
                      {code.toUpperCase()}
                    </button>
                  ))}
                </div>
              </section>
            </>
          )}

          {view === "about" && (
            <section className="mica-card rounded-2xl p-6 space-y-4 max-w-2xl">
              <div className="flex items-center gap-3">
                <img
                  src="/logo.svg"
                  alt="LD FDPI"
                  className="w-12 h-12 rounded-2xl"
                />
                <div>
                  <h2 className="text-lg font-bold">{t.about.title}</h2>
                  <p className="text-[11px] text-slate-400">{t.about.desc}</p>
                </div>
              </div>
              <div className="grid grid-cols-2 gap-3 text-xs">
                <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-3">
                  <div className="text-slate-400">{t.about.engine}</div>
                  <div className="font-mono text-slate-200 mt-0.5">{engineVersion}</div>
                </div>
                <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-3">
                  <div className="text-slate-400">{t.about.version}</div>
                  <div className="font-mono text-slate-200 mt-0.5">v{appVersion}</div>
                </div>
                <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-3">
                  <div className="text-slate-400">{t.about.admin}</div>
                  <div className="text-slate-200 mt-0.5">
                    {isAdmin ? t.about.adminYes : t.about.adminNo}
                  </div>
                </div>
                <div className="rounded-xl bg-slate-900/60 border border-slate-800 p-3">
                  <div className="text-slate-400">Auto-start</div>
                  <div className="text-slate-200 mt-0.5">
                    {autostartEffective ? "Task Scheduler · Highest" : "—"}
                  </div>
                </div>
              </div>
              <p className="text-[11px] text-slate-400 leading-relaxed">{t.about.privacy}</p>
              <p className="text-[10px] text-slate-500 font-mono break-all">
                %LOCALAPPDATA%\LD-FDPI\config.json
              </p>
            </section>
          )}
        </div>

        {/* Logs drawer */}
        {logsOpen && (
          <div className="fixed left-[230px] right-0 bottom-0 h-[46vh] bg-[#0c121d] border-t border-fluent-border shadow-2xl z-40 flex flex-col">
            <div className="flex items-center justify-between px-4 py-2.5 border-b border-slate-800">
              <div className="flex items-center gap-2 text-xs font-semibold text-slate-200">
                <Terminal className="w-4 h-4 text-blue-400" />
                {t.logs.title}
                <span className="text-[10px] text-slate-500">
                  {logs.length} {t.logs.count}
                </span>
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  onClick={() => setLogs([])}
                  className="flex items-center gap-1 px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-[11px] text-slate-300"
                >
                  <Trash2 className="w-3 h-3" /> {t.actions.clear}
                </button>
                <button
                  onClick={() => setLogsOpen(false)}
                  className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
            <div className="flex-1 overflow-y-auto px-4 py-2 font-mono text-[11px] space-y-1">
              {logs.length === 0 && <div className="text-slate-500 py-4">{t.logs.empty}</div>}
              {logs.map((item) => (
                <div key={item.id} className="leading-relaxed">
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
              ))}
              <div ref={logEndRef} />
            </div>
          </div>
        )}
      </main>
    </div>
  );
}
