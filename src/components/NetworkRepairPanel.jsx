import { useState } from "react";
import {
  Activity,
  CheckCircle2,
  ChevronDown,
  Copy,
  Loader2,
  RotateCcw,
  ShieldCheck,
  Wrench,
  XCircle,
} from "lucide-react";
import { invokeTauri } from "../utils/tauriBridge";

function StepRow({ item, ok }) {
  return (
    <div className="flex items-start gap-2 rounded-lg border border-slate-800 bg-slate-950/55 px-2.5 py-2">
      {ok ? (
        <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
      ) : (
        <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-400" />
      )}
      <div className="min-w-0 flex-1">
        <div className="text-[11px] font-medium text-slate-200">{item.name}</div>
        <div className="break-words font-mono text-[9.5px] leading-relaxed text-slate-400">
          {item.detail}
        </div>
      </div>
    </div>
  );
}

export default function NetworkRepairPanel({
  t,
  onRepaired = null,
  onEmergencyRestore = null,
  onVerifyConnectivity = null,
  diagnostics = null,
  diagRunning = false,
  onDiagnostics = null,
  onCopyDiagReport = null,
  reportBusy = false,
  reportStatus = null,
  busyExternal = null,
  id = "settings-repair",
  ...rest
}) {
  const tr = t.repair;
  const [repairReport, setRepairReport] = useState(null);
  const [busy, setBusy] = useState(null);
  const [message, setMessage] = useState(null);

  const run = async (name, fn) => {
    setBusy(name);
    setMessage(null);
    try {
      const result = await fn();
      setMessage({ ok: true, text: result || tr.done });
      return result;
    } catch (error) {
      setMessage({ ok: false, text: String(error) });
      return null;
    } finally {
      setBusy(null);
    }
  };

  const fullRepair = () =>
    run("repair", async () => {
      const report = await invokeTauri("full_network_repair");
      setRepairReport(report);
      if (typeof onRepaired === "function") {
        onRepaired(report);
      }
      return report?.summary || tr.done;
    });

  const resetProxyOnly = () =>
    run("restore", async () => {
      if (typeof onEmergencyRestore === "function") {
        const msg = await onEmergencyRestore();
        return msg || tr.done;
      }
      return invokeTauri("emergency_sentinel_restore");
    });

  const repairWfp = () =>
    run("wfp", async () => invokeTauri("cleanup_wfp_residue"));

  const disabled = Boolean(busy) || Boolean(busyExternal);

  return (
    <section
      id={id}
      {...rest}
      className="rounded-xl border border-cyan-400/25 bg-slate-900/55 p-4 space-y-3"
    >
      <div className="flex items-start gap-2.5">
        <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0 text-cyan-300" />
        <div className="min-w-0">
          <h3 className="text-[13px] font-semibold text-slate-100">{tr.title}</h3>
          <p className="mt-0.5 text-[11px] leading-relaxed text-slate-400">{tr.desc}</p>
        </div>
      </div>

      <button
        type="button"
        onClick={fullRepair}
        disabled={disabled}
        className="w-full flex items-center justify-center gap-2 rounded-xl border border-emerald-400/40 bg-emerald-500/15 hover:bg-emerald-500/25 px-3 py-2.5 text-xs font-semibold text-emerald-200 disabled:opacity-50 transition-colors"
      >
        {busy === "repair" ? (
          <Loader2 className="h-4 w-4 animate-spin" />
        ) : (
          <Wrench className="h-4 w-4" />
        )}
        {busy === "repair" ? tr.repairing : tr.primaryBtn}
      </button>

      {typeof onVerifyConnectivity === "function" && (
        <button
          type="button"
          onClick={onVerifyConnectivity}
          disabled={disabled}
          className="w-full flex items-center justify-center gap-2 rounded-xl border border-slate-700/80 bg-slate-900/70 hover:border-cyan-400/40 hover:bg-slate-800/80 px-3 py-2 text-xs font-semibold text-slate-200 disabled:opacity-50 transition-colors"
        >
          <Activity
            className={`h-3.5 w-3.5 text-cyan-300 ${busyExternal === "verify" ? "animate-spin" : ""}`}
          />
          {busyExternal === "verify" ? "..." : t.actions.test}
        </button>
      )}

      {message && (
        <div
          className={`rounded-lg border px-2.5 py-2 text-[11px] leading-relaxed ${
            message.ok
              ? "border-emerald-500/25 bg-emerald-500/10 text-emerald-200"
              : "border-rose-500/25 bg-rose-500/10 text-rose-200"
          }`}
        >
          {message.text}
        </div>
      )}

      {repairReport && (
        <div className="space-y-2">
          <div className="flex flex-wrap gap-1.5 text-[10px] font-mono">
            {[
              ["ICMP 1.1.1.1", repairReport.icmpOk],
              ["DNS 1.1.1.1:53", repairReport.dnsOk],
              ["HTTPS 1.1.1.1:443", repairReport.httpsOk],
            ].map(([label, ok]) => (
              <span
                key={label}
                className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 ${
                  ok
                    ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                    : "border-amber-500/35 bg-amber-500/10 text-amber-300"
                }`}
              >
                {ok ? <CheckCircle2 className="h-3 w-3" /> : <XCircle className="h-3 w-3" />}
                {label}
              </span>
            ))}
          </div>
          <div className="max-h-[260px] overflow-y-auto pr-1 space-y-1.5">
            {(repairReport.steps || []).map((step) => (
              <StepRow key={step.id} item={step} ok={step.ok} />
            ))}
          </div>
        </div>
      )}

      <details className="rounded-lg border border-slate-800/80 bg-slate-950/40 overflow-hidden group">
        <summary className="cursor-pointer list-none px-3 py-2 flex items-center justify-between text-[11px] font-medium text-slate-300 hover:text-slate-100">
          <span>{tr.moreOptions}</span>
          <ChevronDown className="w-3.5 h-3.5 text-slate-400 transition-transform group-open:rotate-180" />
        </summary>
        <div className="border-t border-slate-800/70 px-3 py-2.5 space-y-2.5">
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              onClick={resetProxyOnly}
              disabled={disabled}
              className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/35 bg-amber-500/10 hover:bg-amber-500/20 px-2.5 py-1.5 text-[11px] font-medium text-amber-200 disabled:opacity-50"
            >
              <RotateCcw className="h-3 w-3" />
              {tr.resetProxyOnly}
            </button>
            <button
              type="button"
              onClick={repairWfp}
              disabled={disabled}
              className="rounded-lg border border-slate-700 bg-slate-900/70 hover:bg-slate-800 px-2.5 py-1.5 text-[11px] text-slate-300 disabled:opacity-50"
            >
              {tr.cleanWfp}
            </button>
          </div>

          {(typeof onDiagnostics === "function" || typeof onCopyDiagReport === "function") && (
            <div className="border-t border-slate-800/70 pt-2.5 space-y-2">
              <div className="grid grid-cols-2 gap-1.5">
                {typeof onDiagnostics === "function" && (
                  <button
                    type="button"
                    onClick={onDiagnostics}
                    disabled={diagRunning || disabled}
                    className="inline-flex items-center justify-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800/80 hover:bg-slate-700 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 disabled:opacity-50"
                  >
                    <Activity className={`w-3.5 h-3.5 text-cyan-400 shrink-0 ${diagRunning ? "animate-spin" : ""}`} />
                    <span className="truncate">{diagRunning ? "..." : t.advanced.diagnostics}</span>
                  </button>
                )}
                {typeof onCopyDiagReport === "function" && (
                  <button
                    type="button"
                    onClick={onCopyDiagReport}
                    disabled={reportBusy}
                    className="inline-flex items-center justify-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800/80 hover:bg-slate-700 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 disabled:opacity-50"
                  >
                    {reportStatus?.ok ? (
                      <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                    ) : (
                      <Copy className="w-3.5 h-3.5 shrink-0" />
                    )}
                    <span className="truncate">{reportStatus?.ok ? t.advanced.reportCopied : t.advanced.copyReport}</span>
                  </button>
                )}
              </div>

              {reportStatus && !reportStatus.ok && (
                <div className="text-[11px] text-rose-300">{reportStatus.text}</div>
              )}

              {diagnostics && (
                <div className="max-h-[180px] overflow-y-auto pr-1 space-y-1">
                  {diagnostics.map((item) => (
                    <div
                      key={item.id}
                      className="flex items-start gap-1.5 text-[11px] text-slate-300"
                    >
                      {item.passed ? (
                        <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 mt-0.5 shrink-0" />
                      ) : (
                        <XCircle className="w-3.5 h-3.5 text-rose-400 mt-0.5 shrink-0" />
                      )}
                      <span className="min-w-0 break-words">
                        <b>{item.name}:</b>{" "}
                        <span className="text-slate-400 font-mono text-[10px]">{item.detail}</span>
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      </details>
    </section>
  );
}
