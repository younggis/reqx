import { useMemo, useState } from "react";
import {
  CartesianGrid,
  Legend,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { Download, Play, Square } from "lucide-react";
import { api, pickSavePath } from "../lib/ipc";
import { useStore } from "../store";
import type { BenchMode } from "../types";

export function Bench() {
  const toast = useStore((s) => s.toast);
  const config = useStore((s) => s.benchConfig);
  const setConfig = useStore((s) => s.setBenchConfig);
  const target = useStore((s) => s.benchTarget);
  const ticks = useStore((s) => s.benchTicks);
  const report = useStore((s) => s.benchReport);
  const benchId = useStore((s) => s.benchId);
  const setBenchId = useStore((s) => s.setBenchId);
  const reports = useStore((s) => s.reports);
  const selected = useStore((s) => s.selectedReportIds);
  const toggleReport = useStore((s) => s.toggleReportSelection);
  const diff = useStore((s) => s.benchCompare);
  const [busy, setBusy] = useState(false);
  const theme = useStore((s) => s.theme);
  const chart = theme === "light"
    ? { grid: "#d5dbe3", axis: "#5b6675", tooltip: "#ffffff", qps: "#1f7ae0", error: "#c93c34", avg: "#1e8e5a", p95: "#a86f0f", p99: "#b2539a" }
    : { grid: "#3a424d", axis: "#97a3b2", tooltip: "#232830", qps: "#3b9eff", error: "#e5534b", avg: "#4caf7d", p95: "#e5a93b", p99: "#d16bba" };

  const chartData = useMemo(
    () => ticks.map((tick) => ({
      second: tick.second,
      QPS: tick.requests,
      错误率: tick.requests ? Number(((tick.errors / tick.requests) * 100).toFixed(2)) : 0,
      平均延迟: Number((tick.avg_us / 1000).toFixed(2)),
      P95: Number((tick.p95_us / 1000).toFixed(2)),
      P99: Number((tick.p99_us / 1000).toFixed(2)),
    })),
    [ticks],
  );

  const start = async () => {
    if (!target) {
      toast("请先从调试器点击“发送到压测”", "error");
      return;
    }
    setBusy(true);
    try {
      const id = await api.startBenchmark(target, config);
      setBenchId(id);
      useStore.setState({ benchTicks: [], benchReport: null });
      toast(`压测 ${id} 已启动`, "ok");
    } catch (err) {
      toast(String(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const exportReport = async (format: "html" | "md" | "json") => {
    if (!report) return;
    const path = await pickSavePath(
      `apiforge-${report.id}.${format}`,
      format === "html" ? ["html"] : format === "md" ? ["md"] : ["json"],
    );
    if (!path) return;
    try {
      await api.exportBenchReport(report.id, format, path);
      toast(`已导出 ${format.toUpperCase()} 报告`, "ok");
    } catch (err) {
      toast(String(err), "error");
    }
  };

  const kpis = report
    ? [
        ["总请求", report.total_requests.toLocaleString()],
        ["QPS", report.qps.toFixed(2)],
        ["成功率", report.total_requests ? `${((report.success / report.total_requests) * 100).toFixed(2)}%` : "0%"],
        ["P95", `${report.p95_us} μs`],
        ["P99", `${report.p99_us} μs`],
        ["错误数", String(report.errors)],
      ]
    : [
        ["实时请求", String(ticks.reduce((sum, t) => sum + t.requests, 0))],
        ["当前 QPS", String(ticks.at(-1)?.requests ?? 0)],
        ["错误数", String(ticks.reduce((sum, t) => sum + t.errors, 0))],
        ["P95", `${ticks.at(-1)?.p95_us ?? 0} μs`],
        ["P99", `${ticks.at(-1)?.p99_us ?? 0} μs`],
        ["运行时长", `${ticks.at(-1)?.second ?? 0} s`],
      ];

  return (
    <div className="h-full flex flex-col">
      <div className="row p-2 border-b border-edge gap-2 flex-wrap">
        <strong>性能压测 Benchmark</strong>
        <span className="muted truncate max-w-[320px]">
          {target ? `${target.method} ${target.url}` : "尚未选择压测目标"}
        </span>
        <div className="grow" />
        <label>并发 VUs <input className="w-20" type="number" min={1} value={config.vus} onChange={(e) => setConfig({ ...config, vus: Number(e.target.value) })} /></label>
        <select
          value={config.mode.type}
          onChange={(e) => {
            const mode: BenchMode = e.target.value === "total_requests"
              ? { type: "total_requests", count: 1000 }
              : { type: "duration", seconds: 30 };
            setConfig({ ...config, mode });
          }}
        >
          <option value="duration">按持续时间</option>
          <option value="total_requests">按总请求数</option>
        </select>
        {config.mode.type === "duration" ? (
          <label>秒 <input className="w-16" type="number" min={1} value={config.mode.seconds} onChange={(e) => setConfig({ ...config, mode: { type: "duration", seconds: Number(e.target.value) } })} /></label>
        ) : (
          <label>总数 <input className="w-24" type="number" min={1} value={config.mode.count} onChange={(e) => setConfig({ ...config, mode: { type: "total_requests", count: Number(e.target.value) } })} /></label>
        )}
        <label className="row">
          <input type="checkbox" checked={config.assertions_enabled} onChange={(e) => setConfig({ ...config, assertions_enabled: e.target.checked })} />
          启用业务断言
        </label>
        <button className="btn-primary" onClick={() => void start()} disabled={busy || !!benchId}>
          <Play size={14} className="inline mr-1" />开始压测
        </button>
        <button className="btn-danger" disabled={!benchId} onClick={async () => {
          if (!benchId) return;
          try { await api.stopBenchmark(benchId); toast("已停止压测", "info"); }
          catch (err) { toast(String(err), "error"); }
        }}><Square size={13} className="inline mr-1" />停止</button>
      </div>

      <div className="grid grid-cols-6 gap-2 p-2">
        {kpis.map(([label, value]) => (
          <div className="kpi" key={label}>
            <div className="kpi-label">{label}</div>
            <div className="kpi-value">{value}</div>
          </div>
        ))}
      </div>

      <div className="grow min-h-0 flex">
        <div className="grow flex flex-col min-w-0 p-2 gap-2">
          <div className="border border-edge rounded p-2" style={{ height: 230 }}>
            <div className="muted mb-1">QPS & 错误率趋势</div>
            <ResponsiveContainer width="100%" height="88%">
              <LineChart data={chartData}>
                <CartesianGrid stroke={chart.grid} strokeDasharray="2 3" />
                <XAxis dataKey="second" stroke={chart.axis} tick={{ fontSize: 11 }} />
                <YAxis yAxisId="left" stroke={chart.axis} tick={{ fontSize: 11 }} />
                <YAxis yAxisId="right" orientation="right" stroke={chart.axis} tick={{ fontSize: 11 }} />
                <Tooltip contentStyle={{ background: chart.tooltip, border: `1px solid ${chart.grid}` }} />
                <Legend wrapperStyle={{ fontSize: 11 }} />
                <Line yAxisId="left" type="monotone" dataKey="QPS" stroke={chart.qps} dot={false} isAnimationActive={false} />
                <Line yAxisId="right" type="monotone" dataKey="错误率" stroke={chart.error} dot={false} isAnimationActive={false} />
              </LineChart>
            </ResponsiveContainer>
          </div>
          <div className="border border-edge rounded p-2 grow min-h-[220px]">
            <div className="muted mb-1">平均 / P95 / P99 延迟趋势（ms）</div>
            <ResponsiveContainer width="100%" height="90%">
              <LineChart data={chartData}>
                <CartesianGrid stroke={chart.grid} strokeDasharray="2 3" />
                <XAxis dataKey="second" stroke={chart.axis} tick={{ fontSize: 11 }} />
                <YAxis stroke={chart.axis} tick={{ fontSize: 11 }} />
                <Tooltip contentStyle={{ background: chart.tooltip, border: `1px solid ${chart.grid}` }} />
                <Legend wrapperStyle={{ fontSize: 11 }} />
                <Line type="monotone" dataKey="平均延迟" stroke={chart.avg} dot={false} isAnimationActive={false} />
                <Line type="monotone" dataKey="P95" stroke={chart.p95} dot={false} isAnimationActive={false} />
                <Line type="monotone" dataKey="P99" stroke={chart.p99} dot={false} isAnimationActive={false} />
              </LineChart>
            </ResponsiveContainer>
          </div>
        </div>

        <div className="w-[330px] border-l border-edge scroll p-2">
          <div className="row mb-2">
            <strong>历史报告</strong>
            <div className="grow" />
            <button
              disabled={selected.length !== 2}
              onClick={async () => {
                try {
                  const result = await api.compareBenchReports(selected[0], selected[1]);
                  useStore.setState({ benchCompare: result });
                } catch (err) { toast(String(err), "error"); }
              }}
            >对比</button>
          </div>
          {reports.map((item) => (
            <label key={item.id} className="tree-item row border-b border-edge">
              <input type="checkbox" checked={selected.includes(item.id)} onChange={() => toggleReport(item.id)} />
              <div className="grow min-w-0">
                <div className="truncate">{item.name}</div>
                <div className="muted text-[11px]">{item.created_at.slice(0, 19)} · QPS {item.qps.toFixed(1)} · P99 {item.p99_us}μs</div>
              </div>
            </label>
          ))}
          {reports.length === 0 && <div className="muted">暂无历史报告。</div>}

          {diff && (
            <div className="mt-3 border border-edge rounded p-2">
              <strong className="muted">对比结果</strong>
              <div className={diff.improved ? "text-ok" : "text-bad"}>
                {diff.improved ? "整体优化" : "整体劣化"}
              </div>
              <div>QPS Δ {diff.qps_delta.toFixed(2)} ({diff.qps_percent.toFixed(1)}%)</div>
              <div>P99 Δ {diff.p99_delta_us}μs ({diff.p99_percent.toFixed(1)}%)</div>
              <div>Avg Δ {diff.avg_delta_us}μs ({diff.avg_percent.toFixed(1)}%)</div>
            </div>
          )}
        </div>
      </div>

      {report && (
        <div className="border-t border-edge p-2 max-h-[200px] scroll">
          <div className="row mb-2">
            <strong>报告详情 · {report.id}</strong>
            <div className="grow" />
            <button onClick={() => void exportReport("html")}><Download size={13} className="inline mr-1" />离线 HTML</button>
            <button onClick={() => void exportReport("md")}><Download size={13} className="inline mr-1" />Markdown</button>
            <button onClick={() => void exportReport("json")}><Download size={13} className="inline mr-1" />JSON</button>
          </div>
          <div className="row gap-6 flex-wrap muted">
            <span>Min {report.min_us}μs</span><span>Avg {report.avg_us}μs</span>
            <span>P50 {report.p50_us}μs</span><span>P90 {report.p90_us}μs</span>
            <span>P95 {report.p95_us}μs</span><span>P99 {report.p99_us}μs</span>
            <span>Max {report.max_us}μs</span>
            <span>吞吐 {report.throughput_bytes_per_sec.toFixed(0)} B/s</span>
          </div>
          <div className="mt-2">
            <table className="table w-1/2">
              <thead><tr><th>状态码</th><th>次数</th></tr></thead>
              <tbody>{Object.entries(report.status_distribution).map(([code, count]) => (
                <tr key={code}><td>{code}</td><td>{count}</td></tr>
              ))}</tbody>
            </table>
          </div>
          {report.error_samples.length > 0 && (
            <div className="mt-2 text-bad">
              <strong>错误归因抽样</strong>
              {report.error_samples.map((sample, i) => <pre key={i} className="mono whitespace-pre-wrap">{sample}</pre>)}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
