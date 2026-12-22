import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  Check,
  CheckCircle2,
  Copy,
  FileWarning,
  FolderOpen,
  Wifi,
  Info,
  Languages,
  RotateCcw,
  Search,
  Settings,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Terminal,
  X,
  XCircle,
} from "lucide-react";
import UpdatePanel from "./UpdatePanel";
import NetworkRepairPanel from "./NetworkRepairPanel";
import { ISP_PROFILES } from "../utils/ispProfiles";
import { invokeTauri } from "../utils/tauriBridge";
import { copyToClipboard } from "../utils/clipboard";

function SwitchControl({ checked, onChange, label, disabled = false }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => !disabled && onChange(!checked)}
      className={`w-10 h-[22px] rounded-full p-0.5 shrink-0 transition-colors ${
        checked ? "bg-cyan-500" : "bg-slate-700"
      } ${disabled ? "opacity-50 cursor-not-allowed" : "cursor-pointer"}`}
    >
      <span
        className={`block w-[18px] h-[18px] rounded-full bg-white shadow transition-transform ${
          checked ? "translate-x-[18px]" : "translate-x-0"
        }`}
      />
    </button>
  );
}

function SettingGroup({ title, children }) {
  return (
    <div className="space-y-1.5">
      {title && (
        <h3 className="px-1 text-[10px] font-semibold uppercase tracking-wider text-slate-400">
          {title}
        </h3>
      )}
      <div className="rounded-xl border border-slate-800/80 bg-slate-900/45 divide-y divide-slate-800/70">
        {children}
      </div>
    </div>
  );
}

function SettingRow({ id, title, desc, control, stacked = false, children }) {
  return (
    <div id={id} className="px-3.5 py-3 space-y-2">
      <div className={stacked ? "space-y-2" : "flex items-center justify-between gap-x-3"}>
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-medium text-slate-100 leading-snug">{title}</div>
          {desc && (
            <div className="text-[11px] text-slate-400 mt-0.5 leading-snug">{desc}</div>
          )}
        </div>
        {control && (
          <div className={stacked ? "w-full" : "shrink-0 flex items-center gap-1.5"}>
            {control}
          </div>
        )}
      </div>
      {children}
    </div>
  );
}

export default function SettingsView({
  lang,
  setLang,
  t,
  appVersion,
  config,
  status,
  connected,
  busy,
  isAdmin,
  autostartEffective,
  autostartWarning,
  autostartNote,
  setAutostartNote,
  benchmarks,
  benchmarking,
  benchmarksManual,
  autoBypass,
  diagnostics,
  diagRunning,
  uwpMsg,
  verifyResult,
  copied,
  ports,
  setPorts,
  cliPreview,
  resetArmed,
  logsCount,
  category,
  onCategoryChange,
  focusSection,
  onClearFocus,
  onSaveConfig,
  onAutoBypass,
  onBenchmarkDoh,
  onFastestDoh,
  onSelectIsp,
  onSavePorts,
  onGameToggle,
  onToggleUwp,
  onCopyText,
  onResetSettings,
  onOpenDataFolder,
  onOpenFirstRun,
  onVerifyConnectivity,
  onDiagnostics,
  onEmergencyRestore,
  onOpenIssueModal,
  onOpenLogs,
  onRepaired,
  onPushLog,
}) {
  const [query, setQuery] = useState("");
  const [reportBusy, setReportBusy] = useState(false);
  const [reportStatus, setReportStatus] = useState(null);
  const contentRef = useRef(null);

  const categories = useMemo(
    () => [
      {
        id: "general",
        label: t.settings.tabs.general,
        shortLabel: lang === "tr" ? "Genel" : "General",
        subtitle: t.settings.tabSubs.general,
        icon: Settings,
      },
      {
        id: "connection",
        label: t.settings.tabs.connection,
        shortLabel: lang === "tr" ? "Bağlantı" : "Connect",
        subtitle: t.settings.tabSubs.connection,
        icon: Wifi,
      },
      {
        id: "repair",
        label: t.settings.tabs.repair,
        shortLabel: lang === "tr" ? "Onarım" : "Repair",
        subtitle: t.settings.tabSubs.repair,
        icon: ShieldCheck,
      },
      {
        id: "advanced",
        label: t.settings.tabs.advanced,
        shortLabel: lang === "tr" ? "Gelişmiş" : "Advanced",
        subtitle: t.settings.tabSubs.advanced,
        icon: SlidersHorizontal,
      },
    ],
    [t, lang]
  );

  useEffect(() => {
    if (!focusSection) return undefined;
    setQuery("");
    const timer = window.setTimeout(() => {
      const el = document.getElementById(focusSection);
      if (el) {
        if (el.tagName === "DETAILS") el.open = true;
        el.scrollIntoView({ behavior: "smooth", block: "start" });
      }
      onClearFocus?.();
    }, 40);
    return () => window.clearTimeout(timer);
  }, [focusSection, category, onClearFocus]);

  const handleCopyDiagReport = async () => {
    if (reportBusy) return;
    setReportBusy(true);
    setReportStatus(null);
    try {
      const report = await invokeTauri("diagnostics_report");
      const ok = await copyToClipboard(report);
      if (ok) {
        setReportStatus({ ok: true, text: t.advanced.reportCopied });
        window.setTimeout(() => setReportStatus(null), 2200);
      } else {
        setReportStatus({
          ok: false,
          text:
            lang === "tr"
              ? "Pano erişilemedi."
              : "Clipboard unavailable.",
        });
      }
    } catch (e) {
      setReportStatus({ ok: false, text: String(e) });
    } finally {
      setReportBusy(false);
    }
  };

  const q = query.trim().toLowerCase();
  const isSearching = q.length > 0;
  const match = (keywords) => !isSearching || keywords.toLowerCase().includes(q);

  const selectedIsp =
    ISP_PROFILES.find((item) => item.id === (config.ispProfile || "auto")) || ISP_PROFILES[0];

  const benchLatency = (id) => {
    const found = benchmarks?.find((b) => b.id === id);
    if (!found) return "";
    return found.reachable ? ` (${found.latencyMs} ms)` : " (—)";
  };

  // --- Tab 1: Genel ---
  const showAutoStart = match(
    `bilgisayar açılış windows otomatik başlat başlangıç ${t.settings.autoStart} ${t.settings.autoStartDesc}`
  );
  const showAutoConnect = match(
    `uygulama açılınca otomatik bağlan ${t.settings.autoConnect} ${t.settings.autoConnectDesc}`
  );
  const showMinimize = match(
    `pencere kapatınca arka plan tepsi sağ alt köşe ${t.settings.minimize} ${t.settings.minimizeDesc}`
  );
  const showLanguage = match(`dil language türkçe english ${t.settings.language}`);
  const showWizard = match(`hızlı kurulum sihirbaz iss profil ${t.settings.wizard}`);
  const showUpdatePanel = match(`güncelleme update sürüm kontrol version`);
  const anyGeneral =
    showAutoStart ||
    showAutoConnect ||
    showMinimize ||
    showLanguage ||
    showWizard ||
    showUpdatePanel;

  // --- Tab 2: Bağlantı ve Oyun ---
  const showIsp = match(
    `internet sağlayıcı iss isp turknet superonline turktelekom kablonet vodafone millenicom profil ${t.settings.isp}`
  );
  const showBypassPower = match(
    `erişim gücü bypass hızlı turbo dengeli güçlü ${t.power.title} ${t.power.desc}`
  );
  const showAutoOpt = match(
    `en hızlı ayarı otomatik bul test autoOptimize ${t.power.autoOptimize} ${t.power.testNow}`
  );
  const showDoh = match(
    `güvenli dns doh cloudflare google adguard ping en hızlı ${t.dns.title}`
  );
  const anyConnection =
    showIsp || showBypassPower || showAutoOpt || showDoh;

  // --- Tab 3: Onarım ve Destek ---
  const showRepairPanel = match(
    `internet kesildi site açılmıyor onar repair proxy sıfırla wfp quic bağlantıyı test et discord erişim verify detaylı sistem taraması tanılama raporu kopyala diagnostics ${t.repair.title} ${t.repair.primaryBtn} ${t.actions.test} ${t.advanced.diagnostics} ${t.advanced.copyReport}`
  );
  const anyRepair = showRepairPanel;

  // --- Tab 4: Gelişmiş ---
  const showChunk = match(`paket parçalama boyutu chunk 2b 4b 8b 16b ${t.advanced.chunk}`);
  const showPortsCli = match(
    `yerel portlar motor komutu proxy pac cli spoofdpi ${t.advanced.portsAndCli}`
  );
  const showConfigTools = match(
    `ayar yedeği sıfırlama json klasör varsayılanlara dön reset ${t.advanced.backupReset}`
  );
  const anyAdvanced = showChunk || showPortsCli || showConfigTools;

  const totalMatches = anyGeneral || anyConnection || anyRepair || anyAdvanced;
  const currentCat = categories.find((c) => c.id === category) || categories[0];

  const visibleGeneral = isSearching ? anyGeneral : currentCat.id === "general";
  const visibleConnection = isSearching ? anyConnection : currentCat.id === "connection";
  const visibleRepair = isSearching ? anyRepair : currentCat.id === "repair";
  const visibleAdvanced = isSearching ? anyAdvanced : currentCat.id === "advanced";

  const handleTabKeyDown = (e, idx) => {
    let nextIdx = null;
    if (e.key === "ArrowDown" || e.key === "ArrowRight") {
      nextIdx = (idx + 1) % categories.length;
    } else if (e.key === "ArrowUp" || e.key === "ArrowLeft") {
      nextIdx = (idx - 1 + categories.length) % categories.length;
    } else if (e.key === "Home") {
      nextIdx = 0;
    } else if (e.key === "End") {
      nextIdx = categories.length - 1;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      const targetCat = categories[nextIdx];
      setQuery("");
      onCategoryChange(targetCat.id);
      document.getElementById(`settings-tab-${targetCat.id}`)?.focus();
    }
  };

  return (
    <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
      {/* Sticky Portrait Search + 4-Column Tab Switcher */}
      <div className="shrink-0 px-3.5 pt-3 pb-2.5 border-b border-fluent-border bg-fluent-surface/35 space-y-2.5">
        <div className="relative">
          <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={lang === "tr" ? "Ayarlarda ara..." : "Find a setting..."}
            aria-label={lang === "tr" ? "Ayarlarda ara" : "Find a setting"}
            className="w-full pl-8 pr-7 py-1.5 rounded-lg border border-slate-800 bg-slate-900/70 text-xs text-slate-200 placeholder:text-slate-500 focus:outline-none focus:border-cyan-400/50"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              aria-label={lang === "tr" ? "Aramayı temizle" : "Clear search"}
              className="absolute right-2 top-1/2 -translate-y-1/2 text-slate-500 hover:text-slate-200"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}
        </div>

        <nav
          role="tablist"
          aria-label={t.settings.title}
          className="grid grid-cols-4 gap-1 rounded-xl border border-slate-800/80 bg-slate-950/60 p-1"
        >
          {categories.map((cat, idx) => {
            const Icon = cat.icon;
            const active = !isSearching && currentCat.id === cat.id;
            return (
              <button
                key={cat.id}
                id={`settings-tab-${cat.id}`}
                type="button"
                role="tab"
                aria-selected={active}
                aria-controls={`settings-panel-${cat.id}`}
                tabIndex={active || isSearching ? 0 : -1}
                onKeyDown={(e) => handleTabKeyDown(e, idx)}
                onClick={() => {
                  setQuery("");
                  onCategoryChange(cat.id);
                  contentRef.current?.scrollTo({ top: 0, behavior: "auto" });
                }}
                className={`flex flex-col items-center justify-center gap-0.5 px-1.5 py-1.5 rounded-lg text-[10px] font-medium transition-colors border ${
                  active
                    ? "bg-cyan-500/15 text-cyan-200 border-cyan-400/30 shadow-sm"
                    : "text-slate-400 hover:text-slate-100 hover:bg-slate-800/40 border-transparent"
                }`}
              >
                <Icon className={`w-3.5 h-3.5 shrink-0 ${active ? "text-cyan-300" : "text-slate-500"}`} />
                <span className="truncate max-w-full">{cat.shortLabel}</span>
              </button>
            );
          })}
        </nav>
      </div>

      {/* Single-Column Portrait Content Pane (400px) */}
      <div
        ref={contentRef}
        id={`settings-panel-${currentCat.id}`}
        role="tabpanel"
        aria-labelledby={`settings-tab-${currentCat.id}`}
        className="flex-1 min-w-0 overflow-y-auto px-3.5 py-3.5 pb-6 space-y-4"
      >
        {isSearching && (
          <div className="border-b border-slate-800/70 pb-2.5 flex items-center justify-between gap-2">
            <h2 className="text-xs font-semibold text-slate-200 truncate">
              {lang === "tr" ? `"${query}" sonuçları` : `Results for "${query}"`}
            </h2>
            <button
              type="button"
              onClick={() => setQuery("")}
              className="text-[11px] text-cyan-300 hover:underline shrink-0"
            >
              {t.actions.clear}
            </button>
          </div>
        )}

        {isSearching && !totalMatches && (
          <div className="rounded-xl border border-slate-800 bg-slate-900/40 p-6 text-center text-xs text-slate-400">
            {lang === "tr" ? "Eşleşen ayar bulunamadı." : "No matching setting found."}
          </div>
        )}

        {/* ==================== 1. GENEL ==================== */}
        {visibleGeneral && (
          <div className="space-y-4">
            {(showAutoStart || showAutoConnect || showMinimize) && (
              <SettingGroup title={t.settings.groups.startup}>
                {showAutoStart && (
                  <SettingRow
                    id="settings-general"
                    title={t.settings.autoStart}
                    desc={t.settings.autoStartDesc}
                    control={
                      <SwitchControl
                        checked={Boolean(config.autoStart)}
                        onChange={async (v) => {
                          await onSaveConfig({ autoStart: v });
                          setAutostartNote(true);
                          onPushLog("INFO", `${t.settings.autoStart}: ${v ? "ON" : "OFF"}`);
                        }}
                        label={t.settings.autoStart}
                      />
                    }
                  >
                    {(autostartWarning || (!isAdmin && config.autoStart) || (autostartNote && autostartEffective)) && (
                      <div className="text-[11px]">
                        {autostartWarning ? (
                          <span className="text-amber-300">
                            {t.errors.autostart} {autostartWarning}
                          </span>
                        ) : !isAdmin && config.autoStart ? (
                          <span className="text-amber-300/85">{t.settings.adminNote}</span>
                        ) : (
                          <span className="text-emerald-400">
                            {lang === "tr" ? "Başlangıç kaydı etkin." : "Startup entry is active."}
                          </span>
                        )}
                      </div>
                    )}
                  </SettingRow>
                )}

                {showAutoConnect && (
                  <SettingRow
                    title={t.settings.autoConnect}
                    desc={t.settings.autoConnectDesc}
                    control={
                      <SwitchControl
                        checked={Boolean(config.autoConnect)}
                        onChange={(v) => onSaveConfig({ autoConnect: v })}
                        label={t.settings.autoConnect}
                      />
                    }
                  />
                )}

                {showMinimize && (
                  <SettingRow
                    title={t.settings.minimize}
                    desc={t.settings.minimizeDesc}
                    control={
                      <SwitchControl
                        checked={Boolean(config.minimizeToTray)}
                        onChange={(v) => onSaveConfig({ minimizeToTray: v })}
                        label={t.settings.minimize}
                      />
                    }
                  />
                )}
              </SettingGroup>
            )}

            {(showLanguage || showWizard || showUpdatePanel) && (
              <SettingGroup title={t.settings.groups.appUpdate}>
                {showLanguage && (
                  <SettingRow
                    id="settings-language"
                    title={t.settings.language}
                    desc={t.settings.languageDesc}
                    control={
                      <div className="inline-flex items-center gap-1 rounded-lg border border-slate-700/80 bg-slate-950/60 p-0.5">
                        <Languages className="w-3.5 h-3.5 text-slate-400 ml-1.5 mr-0.5" />
                        {["tr", "en"].map((code) => (
                          <button
                            key={code}
                            type="button"
                            aria-pressed={lang === code}
                            onClick={() => setLang(code)}
                            className={`px-2.5 py-1 rounded-md text-[11px] font-semibold transition-colors ${
                              lang === code
                                ? "bg-cyan-500/20 text-cyan-200"
                                : "text-slate-400 hover:text-slate-200"
                            }`}
                          >
                            {code.toUpperCase()}
                          </button>
                        ))}
                      </div>
                    }
                  />
                )}

                {showWizard && (
                  <SettingRow
                    title={t.settings.wizard}
                    desc={t.settings.wizardDesc}
                    control={
                      <button
                        type="button"
                        onClick={onOpenFirstRun}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-slate-700 bg-slate-800/80 hover:bg-slate-700 text-[11px] font-medium text-slate-200"
                      >
                        <Sparkles className="w-3.5 h-3.5 text-cyan-300" />
                        {t.settings.wizardAction}
                      </button>
                    }
                  />
                )}

                {showUpdatePanel && (
                  <UpdatePanel
                    id="settings-update"
                    appVersion={appVersion}
                    lang={lang}
                  />
                )}
              </SettingGroup>
            )}
          </div>
        )}

        {/* ==================== 2. BAĞLANTI VE OYUN ==================== */}
        {visibleConnection && (
          <div className="space-y-4">
            {showIsp && (
              <SettingGroup title={t.settings.groups.isp}>
                <SettingRow
                  id="settings-isp"
                  stacked
                  title={t.settings.isp}
                  desc={`${t.settings.ispDesc} (${lang === "tr" ? selectedIsp.descTr : selectedIsp.descEn})`}
                  control={
                    <select
                      aria-label={t.settings.isp}
                      value={config.ispProfile || "auto"}
                      onChange={(e) => onSelectIsp(e.target.value)}
                      className="w-full rounded-lg bg-slate-950/80 border border-slate-700 px-2.5 py-2 text-xs text-slate-100 focus:outline-none focus:border-cyan-400/50"
                    >
                      {ISP_PROFILES.map((item) => (
                        <option key={item.id} value={item.id}>
                          {lang === "tr" ? item.name : item.nameEn}
                        </option>
                      ))}
                    </select>
                  }
                />
              </SettingGroup>
            )}

            {(showBypassPower || showAutoOpt || showDoh) && (
              <SettingGroup title={t.settings.groups.access}>
                {showBypassPower && (
                  <SettingRow
                    id="settings-bypass"
                    stacked
                    title={t.power.title}
                    desc={t.power.desc}
                    control={
                      <div className="grid grid-cols-3 w-full rounded-lg border border-slate-700/80 bg-slate-950/60 p-0.5 gap-0.5">
                        {[
                          { mode: 0, label: t.power.turbo },
                          { mode: 1, label: t.power.balanced },
                          { mode: 2, label: t.power.strong },
                        ].map(({ mode, label }) => {
                          const active = config.bypassMode === mode;
                          return (
                            <button
                              key={mode}
                              type="button"
                              aria-pressed={active}
                              onClick={() =>
                                onSaveConfig({ bypassMode: mode, ispProfile: "custom" }, true)
                              }
                              className={`px-2 py-1.5 rounded-md text-[11px] font-medium transition-colors truncate ${
                                active
                                  ? "bg-cyan-500/20 text-cyan-200"
                                  : "text-slate-400 hover:text-slate-200"
                              }`}
                            >
                              {label}
                            </button>
                          );
                        })}
                      </div>
                    }
                  />
                )}


                {showAutoOpt && (
                  <SettingRow
                    title={t.power.autoOptimize}
                    desc={t.power.autoOptimizeDesc}
                    control={
                      <SwitchControl
                        checked={config.autoOptimize !== false}
                        onChange={(v) => onSaveConfig({ autoOptimize: v })}
                        label={t.power.autoOptimize}
                      />
                    }
                  >
                    <button
                      type="button"
                      onClick={onAutoBypass}
                      disabled={busy === "autoBypass"}
                      className="w-full inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg border border-cyan-500/40 bg-cyan-500/10 hover:bg-cyan-500/20 text-[11px] font-semibold text-cyan-200 disabled:opacity-50"
                    >
                      <Sparkles
                        className={`w-3.5 h-3.5 ${busy === "autoBypass" ? "animate-spin" : ""}`}
                      />
                      {busy === "autoBypass" ? t.power.testing : t.power.testNow}
                    </button>
                    {(autoBypass || (connected && status.networkMs > 0)) && (
                      <div className="text-[11px] text-slate-400 flex flex-wrap items-center gap-x-3 gap-y-1 font-mono">
                        {autoBypass && (
                          <span className={autoBypass.success ? "text-emerald-300" : "text-amber-300"}>
                            {autoBypass.success
                              ? `${t.power.autoSelected}: ${autoBypass.name} · ${autoBypass.latencyMs} ms`
                              : t.power.autoFail}
                          </span>
                        )}
                        {connected && status.networkMs > 0 && (
                          <span>
                            {lang === "tr" ? "Gecikme" : "Latency"}: {status.networkMs} ms
                          </span>
                        )}
                      </div>
                    )}
                  </SettingRow>
                )}

                {showDoh && (
                  <SettingRow
                    id="settings-dns"
                    stacked
                    title={t.dns.title}
                    desc={t.dns.subtitle}
                    control={
                      <div className="flex items-center gap-1.5 w-full">
                        <select
                          aria-label={t.dns.title}
                          value={config.dohProvider}
                          onChange={(e) =>
                            onSaveConfig({ dohProvider: e.target.value, ispProfile: "custom" }, true)
                          }
                          className="flex-1 min-w-0 rounded-lg bg-slate-950/80 border border-slate-700 px-2.5 py-1.5 text-xs text-slate-100 focus:outline-none focus:border-cyan-400/50"
                        >
                          <option value="auto">{t.dns.auto}</option>
                          <option value="cloudflare">{t.dns.cloudflareName}{benchLatency("cloudflare")}</option>
                          <option value="google">{t.dns.googleName}{benchLatency("google")}</option>
                          <option value="adguard">{t.dns.adguardName}{benchLatency("adguard")}</option>
                        </select>
                        <button
                          type="button"
                          onClick={onBenchmarkDoh}
                          disabled={benchmarking}
                          title={lang === "tr" ? "Hız ölç" : "Ping test"}
                          className="shrink-0 px-2.5 py-1.5 rounded-lg border border-slate-700 bg-slate-800/80 hover:bg-slate-700 text-[11px] font-medium text-slate-200 disabled:opacity-50"
                        >
                          Ping
                        </button>
                        <button
                          type="button"
                          onClick={onFastestDoh}
                          disabled={benchmarking}
                          className="shrink-0 px-2.5 py-1.5 rounded-lg border border-cyan-500/35 bg-cyan-500/10 hover:bg-cyan-500/20 text-[11px] font-semibold text-cyan-200 disabled:opacity-50"
                        >
                          {benchmarking ? "..." : t.actions.fastest}
                        </button>
                      </div>
                    }
                  >
                    {benchmarks?.length > 0 && (
                      <div className="text-[11px] font-mono text-slate-400 flex flex-wrap items-center gap-x-3 gap-y-1">
                        <span className="text-cyan-300">
                          {benchmarksManual
                            ? `${t.dns.fastest}:`
                            : `${t.dns.autoPicked}:`}{" "}
                          {benchmarks[0].name}
                          {benchmarks[0].reachable ? ` (${benchmarks[0].latencyMs} ms)` : ""}
                        </span>
                        {benchmarks.slice(0, 3).map((b) => (
                          <span key={b.id}>
                            {b.name}: {b.reachable ? `${b.latencyMs}ms` : "—"}
                          </span>
                        ))}
                      </div>
                    )}
                  </SettingRow>
                )}
              </SettingGroup>
            )}
          </div>
        )}

        {/* ==================== 3. ONARIM VE DESTEK ==================== */}
        {visibleRepair && (
          <div className="space-y-4">
            {showRepairPanel && (
              <NetworkRepairPanel
                id="settings-repair"
                t={t}
                onRepaired={onRepaired}
                onEmergencyRestore={onEmergencyRestore}
                onVerifyConnectivity={onVerifyConnectivity}
                diagnostics={diagnostics}
                diagRunning={diagRunning}
                onDiagnostics={onDiagnostics}
                onCopyDiagReport={handleCopyDiagReport}
                reportBusy={reportBusy}
                reportStatus={reportStatus}
                busyExternal={busy}
              />
            )}
          </div>
        )}

        {/* ==================== 4. GELİŞMİŞ ==================== */}
        {visibleAdvanced && (
          <div className="space-y-4">
            <SettingGroup title={t.settings.groups.advanced}>
              {showChunk && (
                <SettingRow
                  stacked
                  title={t.advanced.chunk}
                  desc={t.advanced.chunkDesc}
                  control={
                    <div className="grid grid-cols-4 w-full rounded-lg border border-slate-800 bg-slate-950/60 p-0.5 gap-0.5">
                      {[2, 4, 8, 16].map((size) => (
                        <button
                          key={size}
                          type="button"
                          aria-pressed={config.chunkSize === size}
                          onClick={() =>
                            onSaveConfig({ bypassMode: 1, chunkSize: size, ispProfile: "custom" }, true)
                          }
                          className={`px-2 py-1.5 rounded-md text-[11px] font-mono transition-colors ${
                            config.chunkSize === size
                              ? "bg-blue-500/25 text-blue-200"
                              : "text-slate-400 hover:text-slate-200"
                          }`}
                        >
                          {size} B
                        </button>
                      ))}
                    </div>
                  }
                />
              )}

              {showPortsCli && (
                <SettingRow
                  id="settings-advanced"
                  title={t.advanced.portsAndCli}
                  desc={t.advanced.portsDesc}
                >
                  <div className="space-y-3 pt-1">
                    <div className="grid grid-cols-[1fr_1fr_auto] items-end gap-2">
                      <label className="text-[11px] text-slate-400 min-w-0">
                        {t.advanced.proxyPort}
                        <input
                          type="number"
                          value={ports.proxyPort}
                          onChange={(e) => setPorts((p) => ({ ...p, proxyPort: e.target.value }))}
                          className="mt-1 w-full rounded-lg bg-slate-950 border border-slate-700 px-2.5 py-1.5 text-xs font-mono text-slate-100"
                        />
                      </label>
                      <label className="text-[11px] text-slate-400 min-w-0">
                        {t.advanced.pacPort}
                        <input
                          type="number"
                          value={ports.pacPort}
                          onChange={(e) => setPorts((p) => ({ ...p, pacPort: e.target.value }))}
                          className="mt-1 w-full rounded-lg bg-slate-950 border border-slate-700 px-2.5 py-1.5 text-xs font-mono text-slate-100"
                        />
                      </label>
                      <button
                        type="button"
                        onClick={onSavePorts}
                        className="px-3 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 text-xs font-semibold text-white shrink-0"
                      >
                        {t.actions.save}
                      </button>
                    </div>
                    <div className="text-[10px] text-slate-500">{t.advanced.portsHint}</div>
                    <div>
                      <div className="text-[11px] font-medium text-slate-400 mb-1">{t.advanced.cli}</div>
                      <code className="block text-[10px] font-mono text-slate-400 bg-slate-950/70 border border-slate-800 rounded-lg p-2 break-all select-text">
                        {cliPreview}
                      </code>
                    </div>
                  </div>
                </SettingRow>
              )}

              {showConfigTools && (
                <SettingRow
                  id="settings-config-tools"
                  title={t.advanced.backupReset}
                  desc={t.advanced.backupResetDesc}
                >
                  <div className="space-y-2.5 pt-0.5">
                    <div className="flex flex-wrap gap-2">
                      <button
                        type="button"
                        onClick={() => onCopyText("settings", JSON.stringify(config, null, 2))}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-slate-700 bg-slate-900/70 text-[11px] text-slate-300 hover:border-cyan-400/40"
                      >
                        {copied === "settings" ? (
                          <Check className="w-3.5 h-3.5 text-emerald-400" />
                        ) : (
                          <Copy className="w-3.5 h-3.5" />
                        )}
                        {t.advanced.copyJson}
                      </button>
                      <button
                        type="button"
                        onClick={onOpenDataFolder}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-slate-700 bg-slate-900/70 text-[11px] text-slate-300 hover:border-cyan-400/40"
                      >
                        <FolderOpen className="w-3.5 h-3.5" />
                        {t.advanced.openFolder}
                      </button>
                      <button
                        type="button"
                        onClick={onResetSettings}
                        className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border text-[11px] ${
                          resetArmed
                            ? "border-amber-400/60 bg-amber-500/15 text-amber-100"
                            : "border-slate-700 bg-slate-900/70 text-slate-300 hover:border-amber-400/40"
                        }`}
                      >
                        <RotateCcw className="w-3.5 h-3.5" />
                        {resetArmed ? t.advanced.resetConfirm : t.advanced.reset}
                      </button>
                    </div>
                    {resetArmed && (
                      <p className="text-[11px] text-amber-200/90">{t.advanced.resetHint}</p>
                    )}
                  </div>
                </SettingRow>
              )}
            </SettingGroup>
          </div>
        )}
      </div>
    </div>
  );
}
