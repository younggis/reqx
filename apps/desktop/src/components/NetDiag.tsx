import { useEffect, useRef, useState } from "react";
import { Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { Square, Trash2 } from "lucide-react";
import {
  onMonitorTick,
  onScanProgress,
  onTcpMessage,
  onTraceHop,
  onWebhookReceived,
  api,
  pickSavePath,
} from "../lib/ipc";
import { newRequestTab, useStore } from "../store";
import {
  normalizeRequest,
  type CorsDiagnoseReport,
  type DnsLookupResult,
  type HttpTimingWaterfall,
  type IpInfoReport,
  type LocalPort,
  type QuickDiagnoseReport,
  type SubnetInfo,
  type TcpMessage,
  type TcpPingResult,
  type TlsCertReport,
  type TraceHop,
  type UdpProbeResult,
  type WebhookRecord,
  type WebhookStatus,
} from "../types";

type Tab = "connect" | "waterfall" | "dns" | "ip" | "socket" | "webhook";
const tabs: { key: Tab; label: string }[] = [
  { key: "connect", label: "连通性与监测" },
  { key: "waterfall", label: "HTTP 链路耗时" },
  { key: "dns", label: "DNS / TLS / CORS" },
  { key: "ip", label: "IP / 子网 / 端口" },
  { key: "socket", label: "UDP / Trace / TCP" },
  { key: "webhook", label: "Webhook" },
];

const dnsServers = [
  { value: "system", label: "系统默认" },
  { value: "223.5.5.5", label: "阿里 DNS" },
  { value: "1.1.1.1", label: "Cloudflare" },
  { value: "8.8.8.8", label: "Google" },
];

export function NetDiag() {
  const toast = useStore((s) => s.toast);
  const openTab = useStore((s) => s.openTab);
  const [tab, setTab] = useState<Tab>("connect");
  const [busy, setBusy] = useState(false);

  // 连通性
  const [host, setHost] = useState("127.0.0.1");
  const [port, setPort] = useState(80);
  const [count, setCount] = useState(4);
  const [pings, setPings] = useState<TcpPingResult[]>([]);
  const [monitorId, setMonitorId] = useState<string | null>(null);
  const [monitorPoints, setMonitorPoints] = useState<{ t: number; ms: number }[]>([]);
  const [batchText, setBatchText] = useState("127.0.0.1:80\n127.0.0.1:443");
  const [batchResults, setBatchResults] = useState<TcpPingResult[]>([]);
  const [cidr, setCidr] = useState("127.0.0.0/30");
  const [scanResults, setScanResults] = useState<TcpPingResult[]>([]);
  const [quick, setQuick] = useState<QuickDiagnoseReport | null>(null);

  // 诊断
  const [waterfallUrl, setWaterfallUrl] = useState("http://127.0.0.1:8080/api/health");
  const [waterfall, setWaterfall] = useState<HttpTimingWaterfall | null>(null);
  const [dnsDomain, setDnsDomain] = useState("localhost");
  const [dnsType, setDnsType] = useState("A");
  const [dnsServer, setDnsServer] = useState("system");
  const [dnsResults, setDnsResults] = useState<DnsLookupResult[]>([]);
  const [tlsTarget, setTlsTarget] = useState("");
  const [tlsReport, setTlsReport] = useState<TlsCertReport | null>(null);
  const [corsUrl, setCorsUrl] = useState("");
  const [corsOrigin, setCorsOrigin] = useState("https://app.example.com");
  const [corsMethod, setCorsMethod] = useState("GET");
  const [corsHeaders, setCorsHeaders] = useState("");
  const [corsReport, setCorsReport] = useState<CorsDiagnoseReport | null>(null);

  // IP / 端口
  const [ipInfo, setIpInfo] = useState<IpInfoReport | null>(null);
  const [subnetInput, setSubnetInput] = useState("192.168.1.0/24");
  const [subnet, setSubnet] = useState<SubnetInfo | null>(null);
  const [portFilter, setPortFilter] = useState("");
  const [ports, setPorts] = useState<LocalPort[]>([]);

  // Socket
  const [udpTarget, setUdpTarget] = useState("127.0.0.1:9999");
  const [udpPayload, setUdpPayload] = useState("hello");
  const [udpHex, setUdpHex] = useState(false);
  const [udpResult, setUdpResult] = useState<UdpProbeResult | null>(null);
  const [traceHost, setTraceHost] = useState("127.0.0.1");
  const [traceId, setTraceId] = useState<string | null>(null);
  const [hops, setHops] = useState<TraceHop[]>([]);
  const [tcpHost, setTcpHost] = useState("127.0.0.1");
  const [tcpPort, setTcpPort] = useState(8080);
  const [tcpId, setTcpId] = useState<string | null>(null);
  const [tcpPayload, setTcpPayload] = useState("hello");
  const [tcpHex, setTcpHex] = useState(false);
  const [tcpMessages, setTcpMessages] = useState<TcpMessage[]>([]);

  // Webhook
  const [webhookPort, setWebhookPort] = useState(9000);
  const [webhookStatus, setWebhookStatus] = useState<number>(200);
  const [webhookBody, setWebhookBody] = useState('{"code":"SUCCESS"}');
  const [webhook, setWebhook] = useState<WebhookStatus | null>(null);
  const [selectedRecord, setSelectedRecord] = useState<WebhookRecord | null>(null);

  const unlisteners = useRef<Array<() => void>>([]);
  const tcpIdRef = useRef<string | null>(null);
  tcpIdRef.current = tcpId;

  useEffect(() => {
    let cancelled = false;
    const register = <T,>(promise: Promise<() => void>, handler: (value: T) => void) => {
      promise.then((fn) => {
        if (cancelled) fn();
        else unlisteners.current.push(fn);
      });
    };
    register<import("../types").TcpPingResult>(onMonitorTick((item) => {
      setMonitorPoints((prev) => [...prev.slice(-119), { t: Date.now(), ms: item.latency_ms ?? 0 }]);
      setPings((prev) => [...prev.slice(-99), item]);
    }), () => {});
    register<import("../types").TcpPingResult>(onScanProgress((item) => {
      setScanResults((prev) => [...prev, item]);
    }), () => {});
    register<TraceHop>(onTraceHop((hop) => setHops((prev) => [...prev, hop])), () => {});
    register<WebhookRecord>(onWebhookReceived((record) => {
      setWebhook((prev) => prev ? { ...prev, records: [record, ...prev.records].slice(0, 1000) } : prev);
    }), () => {});
    register<[string, TcpMessage]>(onTcpMessage(([id, message]) => {
      if (id === tcpIdRef.current) setTcpMessages((prev) => [...prev, message]);
    }), () => {});
    return () => {
      cancelled = true;
      unlisteners.current.forEach((fn) => fn());
      unlisteners.current = [];
    };
  }, []);

  const run = async <T,>(promise: Promise<T>, onSuccess: (value: T) => void) => {
    setBusy(true);
    try {
      onSuccess(await promise);
    } catch (err) {
      toast(String(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const stopTask = async (id: string | null) => {
    if (!id) return;
    await api.netdiagStopTask(id);
    setMonitorId(null);
    setTraceId(null);
    toast("任务已停止", "info");
  };

  return (
    <div className="h-full flex flex-col">
      <div className="row px-2 py-1.5 border-b border-edge gap-1 overflow-x-auto shrink-0">
        {tabs.map((item) => (
          <button key={item.key} className={tab === item.key ? "btn-primary" : ""} onClick={() => setTab(item.key)}>
            {item.label}
          </button>
        ))}
      </div>

      <div className="grow min-h-0 scroll p-3">
        {tab === "connect" && (
          <div className="flex flex-col gap-3">
            <section className="panel-card p-3">
              <div className="row flex-wrap gap-2">
                <strong>单点 TCPing</strong>
                <label>主机 <input className="w-48" value={host} onChange={(e) => setHost(e.target.value)} /></label>
                <label>端口 <input className="w-20" type="number" value={port} onChange={(e) => setPort(Number(e.target.value))} /></label>
                <label>次数 <input className="w-16" type="number" value={count} onChange={(e) => setCount(Number(e.target.value))} /></label>
                <button className="btn-primary" disabled={busy} onClick={() => run(
                  api.netdiagTcping(host, port, count), (results) => { setPings(results); toast(`可达 ${results.filter((r) => r.reachable).length}/${results.length}`, "ok"); },
                )}>测试</button>
                {monitorId ? (
                  <button className="btn-danger" onClick={() => void stopTask(monitorId)}><Square size={12} className="inline mr-1" />停止监测</button>
                ) : (
                  <button onClick={() => run(api.netdiagStartMonitor(host, port, 1000), (id) => {
                    setMonitorId(id);
                    setMonitorPoints([]);
                    toast("持续监测已启动", "ok");
                  })}>开始监测</button>
                )}
                <button onClick={() => run(api.netdiagQuickDiagnose(`http://${host}:${port}`), (report) => {
                  setQuick(report);
                  toast(report.summary, "ok");
                })}>一键诊断</button>
              </div>
              {monitorPoints.length > 0 && (
                <div className="mt-2 h-40 border border-edge rounded p-2">
                  <div className="muted mb-1">持续监测延迟（ms）</div>
                  <ResponsiveContainer width="100%" height="85%">
                    <LineChart data={monitorPoints.map((p, i) => ({ i, ms: p.ms }))}>
                      <XAxis dataKey="i" stroke="#97a3b2" tick={{ fontSize: 10 }} />
                      <YAxis stroke="#97a3b2" tick={{ fontSize: 10 }} />
                      <Tooltip />
                      <Line type="monotone" dataKey="ms" stroke="#3b9eff" dot={false} isAnimationActive={false} />
                    </LineChart>
                  </ResponsiveContainer>
                </div>
              )}
              <table className="table mt-2">
                <thead><tr><th>目标</th><th>结果</th><th>延迟</th><th>错误</th></tr></thead>
                <tbody>{pings.map((item, i) => (
                  <tr key={i}><td>{item.host}:{item.port}</td>
                    <td><span className={`badge ${item.reachable ? "badge-ok" : "badge-bad"}`}>{item.reachable ? "OPEN" : "CLOSED"}</span></td>
                    <td>{item.latency_ms?.toFixed(2) ?? "-"}</td><td className="text-bad">{item.error ?? ""}</td></tr>
                ))}</tbody>
              </table>
              {quick && <pre className="mono text-[11px] mt-2 p-2 border border-edge rounded whitespace-pre-wrap">{quick.summary}</pre>}
            </section>

            <section className="panel-card p-3">
              <div className="row gap-2 mb-2">
                <strong>批量端口巡检</strong>
                <textarea className="grow mono" style={{ height: 80 }} value={batchText} onChange={(e) => setBatchText(e.target.value)} />
                <button className="btn-primary" disabled={busy} onClick={() => run(
                  api.netdiagParseTargets(batchText).then((targets) => api.netdiagBatchPortScan(targets, 8)),
                  (results) => setBatchResults(results),
                )}>开始扫描</button>
              </div>
              <table className="table">
                <thead><tr><th>主机</th><th>端口</th><th>状态</th><th>延迟</th></tr></thead>
                <tbody>{batchResults.map((item, i) => (
                  <tr key={i}><td>{item.host}</td><td>{item.port}</td>
                    <td><span className={`badge ${item.reachable ? "badge-ok" : "badge-bad"}`}>{item.reachable ? "OPEN" : "CLOSED"}</span></td>
                    <td>{item.latency_ms?.toFixed(2) ?? "-"}</td></tr>
                ))}</tbody>
              </table>
            </section>

            <section className="panel-card p-3">
              <div className="row gap-2">
                <strong>CIDR 快扫</strong>
                <input className="w-48" value={cidr} onChange={(e) => setCidr(e.target.value)} />
                <label>端口 <input className="w-20" type="number" value={port} onChange={(e) => setPort(Number(e.target.value))} /></label>
                <button disabled={busy} onClick={() => run(api.netdiagCidrScan(cidr, port, 16), () => {
                  setScanResults([]);
                  toast("CIDR 扫描已启动", "ok");
                })}>开始</button>
              </div>
              <div className="mt-2">存活服务：{scanResults.length}</div>
              <div className="mono text-[11px]">{scanResults.map((item, i) => <div key={i} className="text-ok">{item.host}:{item.port} {item.latency_ms?.toFixed(1)}ms</div>)}</div>
            </section>
          </div>
        )}

        {tab === "waterfall" && (
          <section className="panel-card p-3">
            <div className="row gap-2 mb-3">
              <strong>HTTP 链路耗时</strong>
              <input className="grow mono" value={waterfallUrl} onChange={(e) => setWaterfallUrl(e.target.value)} />
              <button className="btn-primary" disabled={busy} onClick={() => run(api.netdiagHttpWaterfall(waterfallUrl), setWaterfall)}>追踪</button>
            </div>
            {waterfall && <WaterfallBars report={waterfall} />}
          </section>
        )}

        {tab === "dns" && (
          <div className="flex flex-col gap-3">
            <section className="panel-card p-3">
              <div className="row gap-2 mb-2">
                <strong>DNS 对比</strong>
                <input className="w-56" value={dnsDomain} onChange={(e) => setDnsDomain(e.target.value)} />
                <select value={dnsType} onChange={(e) => setDnsType(e.target.value)}>
                  {["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SOA"].map((t) => <option key={t}>{t}</option>)}
                </select>
                <select value={dnsServer} onChange={(e) => setDnsServer(e.target.value)}>
                  {dnsServers.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}
                </select>
                <button className="btn-primary" disabled={busy} onClick={() => run(
                  api.netdiagDnsLookup(dnsDomain, dnsType, dnsServer), (result) => setDnsResults([result]),
                )}>查询</button>
                <button disabled={busy} onClick={() => run(
                  Promise.all(dnsServers.map((s) => api.netdiagDnsLookup(dnsDomain, dnsType, s.value))), setDnsResults,
                )}>对比全部</button>
              </div>
              <table className="table">
                <thead><tr><th>服务器</th><th>耗时</th><th>结果</th><th>错误</th></tr></thead>
                <tbody>{dnsResults.map((item, i) => (
                  <tr key={i}><td>{item.server}</td><td>{item.latency_ms.toFixed(1)}ms</td>
                    <td className="mono">{item.values.join(", ")}</td><td className="text-bad">{item.error ?? ""}</td></tr>
                ))}</tbody>
              </table>
            </section>

            <section className="panel-card p-3">
              <div className="row gap-2">
                <strong>TLS 证书</strong>
                <input className="grow mono" placeholder="example.com:443" value={tlsTarget} onChange={(e) => setTlsTarget(e.target.value)} />
                <button className="btn-primary" disabled={busy} onClick={() => run(api.netdiagTlsInspect(tlsTarget), (report) => {
                  setTlsReport(report);
                  if (report.days_remaining < 30) toast(`证书剩余 ${report.days_remaining} 天`, "error");
                })}>检查</button>
              </div>
              {tlsReport && (
                <div className="mt-2 grid grid-cols-2 gap-2 text-[12px]">
                  <div>主题：<span className="mono">{tlsReport.subject}</span></div>
                  <div>颁发者：<span className="mono">{tlsReport.issuer}</span></div>
                  <div>有效期：{tlsReport.valid_from} → {tlsReport.valid_until}</div>
                  <div className={tlsReport.days_remaining < 0 ? "text-bad" : tlsReport.days_remaining < 30 ? "text-bad" : "text-ok"}>
                    剩余 {tlsReport.days_remaining} 天
                  </div>
                  <div>协议：{tlsReport.negotiated_protocol} · ALPN：{tlsReport.alpn ?? "无"}</div>
                  <div className="mono">SAN：{tlsReport.san_domains.join(", ")}</div>
                </div>
              )}
            </section>

            <section className="panel-card p-3">
              <div className="row gap-2 flex-wrap mb-2">
                <strong>CORS 预检</strong>
                <input className="grow mono" placeholder="https://api.example.com" value={corsUrl} onChange={(e) => setCorsUrl(e.target.value)} />
                <input className="w-48" value={corsOrigin} onChange={(e) => setCorsOrigin(e.target.value)} />
                <select value={corsMethod} onChange={(e) => setCorsMethod(e.target.value)}>
                  {["GET", "POST", "PUT", "DELETE", "PATCH"].map((m) => <option key={m}>{m}</option>)}
                </select>
                <input className="w-40" placeholder="headers,逗号分隔" value={corsHeaders} onChange={(e) => setCorsHeaders(e.target.value)} />
                <button className="btn-primary" disabled={busy} onClick={() => run(
                  api.netdiagCorsCheck(corsUrl, corsOrigin, corsMethod, corsHeaders.split(",").map((s) => s.trim()).filter(Boolean)),
                  setCorsReport,
                )}>预检</button>
              </div>
              {corsReport && (
                <div>
                  <div className={corsReport.allowed ? "text-ok" : "text-bad"}>
                    {corsReport.allowed ? "跨域允许" : "跨域被阻止"}
                  </div>
                  <div className="mono text-[11px] mt-1">
                    Allow-Origin: {corsReport.allow_origin ?? "-"} · Methods: {corsReport.allow_methods ?? "-"} · Headers: {corsReport.allow_headers ?? "-"}
                  </div>
                  {corsReport.issues.map((issue, i) => <div key={i} className="text-bad text-[12px]">- {issue}</div>)}
                </div>
              )}
            </section>
          </div>
        )}

        {tab === "ip" && (
          <div className="flex flex-col gap-3">
            <section className="panel-card p-3">
              <div className="row gap-2"><strong>IP 信息</strong>
                <button disabled={busy} onClick={() => run(api.netdiagIpInfo(), setIpInfo)}>刷新</button>
              </div>
              {ipInfo && <div className="mt-2">
                <div>公网出口：<span className="mono">{ipInfo.public_ip ?? ipInfo.public_ip_error}</span></div>
                <table className="table mt-2">
                  <thead><tr><th>网卡</th><th>地址</th></tr></thead>
                  <tbody>{ipInfo.local_interfaces.map((iface) => (
                    <tr key={iface.name}><td>{iface.name}</td><td className="mono">{iface.addresses.join(", ")}</td></tr>
                  ))}</tbody>
                </table>
              </div>}
            </section>
            <section className="panel-card p-3">
              <div className="row gap-2">
                <strong>CIDR 子网计算</strong>
                <input className="w-56 mono" value={subnetInput} onChange={(e) => setSubnetInput(e.target.value)} />
                <button disabled={busy} onClick={() => run(api.netdiagSubnetCalc(subnetInput), setSubnet)}>计算</button>
              </div>
              {subnet && <div className="grid grid-cols-3 gap-2 mt-2 text-[12px] mono">
                <div>网络：{subnet.network}</div><div>掩码：{subnet.netmask}</div><div>广播：{subnet.broadcast}</div>
                <div>首可用：{subnet.first_usable}</div><div>末可用：{subnet.last_usable}</div>
                <div>主机数：{subnet.usable_hosts} / {subnet.total_hosts}</div>
              </div>}
            </section>
            <section className="panel-card p-3">
              <div className="row gap-2">
                <strong>本机监听端口</strong>
                <input className="w-56" placeholder="进程 / 端口 / 地址过滤" value={portFilter} onChange={(e) => setPortFilter(e.target.value)} />
                <button disabled={busy} onClick={() => run(api.netdiagLocalPorts(portFilter), setPorts)}>刷新</button>
              </div>
              <table className="table mt-2">
                <thead><tr><th>协议</th><th>地址</th><th>端口</th><th>状态</th><th>PID</th><th>进程</th></tr></thead>
                <tbody>{ports.slice(0, 300).map((item, i) => (
                  <tr key={i}><td>{item.protocol}</td><td className="mono">{item.address}</td><td>{item.port}</td>
                    <td>{item.state}</td><td>{item.pid ?? "-"}</td><td>{item.process}</td></tr>
                ))}</tbody>
              </table>
            </section>
          </div>
        )}

        {tab === "socket" && (
          <div className="flex flex-col gap-3">
            <section className="panel-card p-3">
              <div className="row gap-2 flex-wrap">
                <strong>UDP 探测</strong>
                <input className="w-48 mono" value={udpTarget} onChange={(e) => setUdpTarget(e.target.value)} />
                <input className="grow mono" value={udpPayload} onChange={(e) => setUdpPayload(e.target.value)} />
                <label><input type="checkbox" checked={udpHex} onChange={(e) => setUdpHex(e.target.checked)} />Hex</label>
                <button className="btn-primary" disabled={busy} onClick={() => run(api.netdiagUdpProbe(udpTarget, udpPayload, udpHex, 2000), setUdpResult)}>发送</button>
              </div>
              {udpResult && <pre className="mono text-[11px] mt-2 whitespace-pre-wrap">{JSON.stringify(udpResult, null, 2)}</pre>}
            </section>
            <section className="panel-card p-3">
              <div className="row gap-2">
                <strong>路由追踪</strong>
                <input className="w-48 mono" value={traceHost} onChange={(e) => setTraceHost(e.target.value)} />
                {traceId ? <button className="btn-danger" onClick={() => void stopTask(traceId)}>停止</button> :
                  <button disabled={busy} onClick={() => run(api.netdiagTraceroute(traceHost), (id) => { setTraceId(id); setHops([]); })}>开始</button>}
              </div>
              <table className="table mt-2">
                <thead><tr><th>跳数</th><th>IP</th><th>延迟</th><th>原始输出</th></tr></thead>
                <tbody>{hops.map((hop, i) => <tr key={i}><td>{hop.hop}</td><td className="mono">{hop.ip}</td>
                  <td>{hop.latency_ms?.toFixed(2) ?? "-"}</td><td className="mono text-[11px]">{hop.raw}</td></tr>)}</tbody>
              </table>
            </section>
            <section className="panel-card p-3">
              <div className="row gap-2 flex-wrap">
                <strong>原始 TCP 客户端</strong>
                <input className="w-40 mono" value={tcpHost} onChange={(e) => setTcpHost(e.target.value)} />
                <input className="w-20" type="number" value={tcpPort} onChange={(e) => setTcpPort(Number(e.target.value))} />
                {tcpId ? <button className="btn-danger" onClick={() => { void api.tcpClientDisconnect(tcpId); setTcpId(null); }}>断开</button> :
                  <button className="btn-primary" disabled={busy} onClick={() => run(api.tcpClientConnect(tcpHost, tcpPort), (id) => {
                    setTcpId(id); setTcpMessages([]); toast(`TCP 已连接 ${id}`, "ok");
                  })}>连接</button>}
                <input className="grow mono" value={tcpPayload} onChange={(e) => setTcpPayload(e.target.value)} />
                <label><input type="checkbox" checked={tcpHex} onChange={(e) => setTcpHex(e.target.checked)} />Hex</label>
                <button disabled={!tcpId} onClick={() => void api.tcpClientSend(tcpId!, tcpPayload, tcpHex)}>发送</button>
              </div>
              <div className="mono text-[11px] mt-2 max-h-64 scroll">
                {tcpMessages.map((msg, i) => <div key={i} className={msg.direction === "received" ? "text-ok" : msg.direction === "error" ? "text-bad" : "muted"}>
                  [{msg.direction}] {msg.payload} <span className="muted">({msg.hex})</span>
                </div>)}
              </div>
            </section>
          </div>
        )}

        {tab === "webhook" && (
          <section className="panel-card p-3">
            <div className="row gap-2 flex-wrap mb-2">
              <strong>本地 Webhook Echo Server</strong>
              <label>端口 <input className="w-20" type="number" value={webhookPort} onChange={(e) => setWebhookPort(Number(e.target.value))} /></label>
              <label>状态 <input className="w-16" type="number" value={webhookStatus} onChange={(e) => setWebhookStatus(Number(e.target.value))} /></label>
              <input className="grow mono" value={webhookBody} onChange={(e) => setWebhookBody(e.target.value)} />
              {webhook?.running ? <button className="btn-danger" onClick={() => run(api.webhookStop(), setWebhook)}>停止</button> :
                <button className="btn-primary" disabled={busy} onClick={() => run(api.webhookStart(webhookPort, webhookStatus, webhookBody), (status) => {
                  setWebhook(status); toast(`Webhook 监听 :${webhookPort}`, "ok");
                })}>启动</button>}
              <button disabled={!webhook?.records.length} onClick={() => { void api.webhookClear(); setWebhook((prev) => prev ? { ...prev, records: [] } : prev); }}><Trash2 size={12} className="inline mr-1" />清空</button>
            </div>
            <div>监听地址：<span className="mono">http://127.0.0.1:{webhookPort}</span> · 收到 {webhook?.records.length ?? 0} 条</div>
            <div className="flex mt-2 gap-2">
              <div className="w-1/2 border-r border-edge scroll">
                {webhook?.records.map((record) => (
                  <div key={record.id} className="tree-item row" onClick={() => setSelectedRecord(record)}>
                    <span className={`badge ${record.method === "POST" ? "badge-ok" : "badge-warn"}`}>{record.method}</span>
                    <span className="grow truncate mono">{record.path}{record.query ? `?${record.query}` : ""}</span>
                  </div>
                ))}
              </div>
              <div className="w-1/2 scroll">
                {selectedRecord ? <div>
                  <pre className="mono text-[11px] whitespace-pre-wrap">{selectedRecord.method} {selectedRecord.path}{selectedRecord.query ? `?${selectedRecord.query}` : ""}
{selectedRecord.headers.map(([k, v]) => `${k}: ${v}`).join("\n")}

{selectedRecord.body}</pre>
                  <div className="row mt-2">
                    <button onClick={async () => {
                      const path = await pickSavePath("webhook-request.json", ["json"]);
                      if (!path) return;
                      await api.writeTextFile(path, JSON.stringify(selectedRecord, null, 2));
                      toast("已保存请求详情", "ok");
                    }}>保存</button>
                    <button className="btn-primary" onClick={() => {
                      const ir = normalizeRequest({
                        method: selectedRecord.method,
                        url: `http://127.0.0.1:${webhookPort}${selectedRecord.path}${selectedRecord.query ? `?${selectedRecord.query}` : ""}`,
                        headers: selectedRecord.headers.map(([key, value]) => ({ key, value, enabled: true })),
                      });
                      openTab(newRequestTab(ir));
                      toast("已发送到调试器", "ok");
                    }}>发送到调试器</button>
                  </div>
                </div> : <div className="muted">选择一条回调记录查看详情。</div>}
              </div>
            </div>
          </section>
        )}
      </div>
    </div>
  );
}

function WaterfallBars({ report }: { report: HttpTimingWaterfall }) {
  const phases = [
    { name: "DNS", ms: report.dns_ms, color: "#3b9eff" },
    { name: "TCP", ms: report.tcp_ms, color: "#4caf7d" },
    { name: "TLS", ms: report.tls_ms ?? 0, color: "#a56eff" },
    { name: "TTFB", ms: report.ttfb_ms, color: "#e5a93b" },
    { name: "Transfer", ms: report.transfer_ms, color: "#e5534b" },
  ];
  const total = Math.max(report.total_ms, 1);
  return (
    <div>
      <div className="muted mb-2">HTTP {report.status_code} · 总计 {report.total_ms.toFixed(1)}ms · 解析 IP {report.resolved_ip}</div>
      <div className="flex flex-col gap-1">
        {phases.map((phase) => (
          <div key={phase.name} className="row">
            <span className="w-20 text-[11px]">{phase.name}</span>
            <div className="grow h-5 bg-panel2 rounded overflow-hidden">
              <div style={{ width: `${(phase.ms / total) * 100}%`, background: phase.color, height: "100%" }} />
            </div>
            <span className="mono text-[11px] w-24 text-right">{phase.ms.toFixed(1)} ms</span>
          </div>
        ))}
      </div>
    </div>
  );
}
