import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { api } from "../lib/ipc";
import type { QuickDiagnoseReport } from "../types";

/** 主调试器网络报错时的一键诊断侧滑抽屉：DNS → IP → TCP → TLS。 */
export function QuickDiagnoseDrawer({ url, onClose }: { url: string; onClose: () => void }) {
  const [report, setReport] = useState<QuickDiagnoseReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    setReport(null);
    api.netdiagQuickDiagnose(url)
      .then((value) => { if (!cancelled) setReport(value); })
      .catch((err) => { if (!cancelled) setError(String(err)); })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [url]);

  return (
    <div className="absolute inset-y-0 right-0 w-[480px] bg-panel border-l border-edge shadow-2xl z-30 flex flex-col">
      <div className="row px-3 py-2 border-b border-edge">
        <strong className="grow">一键诊断</strong>
        <button onClick={onClose} title="关闭"><X size={14} /></button>
      </div>
      <div className="p-3 scroll grow flex flex-col gap-2 text-[12px]">
        <div className="muted">目标</div>
        <div className="mono break-all">{url}</div>

        {loading && <div className="muted">正在执行 DNS → IP 归属地 → TCP → TLS 检查…</div>}
        {error && <div className="text-bad whitespace-pre-wrap">{error}</div>}

        {report && (
          <>
            <div className="panel-card p-2 text-ok">{report.summary}</div>

            <div className="muted mt-1">DNS 解析</div>
            <div className="mono">{report.dns_ips.length ? report.dns_ips.join(", ") : "无 A 记录"}</div>

            {report.ip_location && (
              <>
                <div className="muted mt-1">IP 归属地</div>
                <div>{report.ip_location}</div>
              </>
            )}

            <div className="muted mt-1">TCP 连通性</div>
            <div className="row">
              <span className={`badge ${report.tcp_check.reachable ? "badge-ok" : "badge-bad"}`}>
                {report.tcp_check.reachable ? "REACHABLE" : "UNREACHABLE"}
              </span>
              <span className="mono">{report.target_host}:{report.target_port}</span>
              <span>{report.tcp_check.latency_ms ? `${report.tcp_check.latency_ms.toFixed(1)} ms` : ""}</span>
            </div>
            {report.tcp_check.error && <div className="text-bad">{report.tcp_check.error}</div>}

            {report.tls_check && (
              <>
                <div className="muted mt-1">TLS 证书</div>
                <div>颁发者：<span className="mono">{report.tls_check.issuer}</span></div>
                <div>有效期至：{report.tls_check.valid_until}</div>
                <div className={report.tls_check.days_remaining < 30 ? "text-bad" : "text-ok"}>
                  剩余 {report.tls_check.days_remaining} 天 · {report.tls_check.negotiated_protocol}
                  {report.tls_check.alpn ? ` · ALPN ${report.tls_check.alpn}` : ""}
                </div>
              </>
            )}
          </>
        )}
      </div>
    </div>
  );
}
