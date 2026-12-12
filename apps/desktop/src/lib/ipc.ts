import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";
import type {
  AssertionRule,
  BenchConfig,
  BenchDiff,
  BenchReport,
  CapturedExchange,
  CaptureFilter,
  CodegenTarget,
  Collection,
  Environment,
  EnvironmentFile,
  ImportResult,
  MapLocalRule,
  ProxyStatus,
  RequestIR,
  ResponseSnapshot,
  RunConfig,
  RunSummary,
  TestItemResult,
  TimeBucket,
  WorkspaceSnapshot,
  SseStart,
  TcpPingResult,
  DnsLookupResult,
  TlsCertReport,
  HttpTimingWaterfall,
  CorsDiagnoseReport,
  QuickDiagnoseReport,
  IpInfoReport,
  SubnetInfo,
  LocalPort,
  UdpProbeResult,
  WebhookStatus,
  VirtualHostGroup,
} from "../types";

/** 是否运行在 Tauri 桌面端（浏览器预览时没有 IPC）。 */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const NOT_TAURI_MESSAGE =
  "当前是浏览器预览模式，Tauri IPC 不可用。请通过 npm run tauri dev 或安装包打开桌面端。";

async function safeInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    throw new Error(NOT_TAURI_MESSAGE);
  }
  return invoke<T>(cmd, args);
}

async function safeListen<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  if (!isTauri()) {
    return () => {};
  }
  return listen<T>(event, (e) => handler(e.payload));
}

export const api = {
  loadWorkspace: () => safeInvoke<WorkspaceSnapshot>("load_workspace"),
  sendRequest: (ir: RequestIR, envId: string | null) =>
    safeInvoke<ResponseSnapshot>("send_request", { ir, envId }),
  sendSse: (ir: RequestIR, envId: string | null) =>
    safeInvoke<SseStart>("send_sse_request", { ir, envId }),
  parseClipboard: (text: string) => safeInvoke<RequestIR>("parse_clipboard_text", { text }),
  generateCode: (ir: RequestIR, target: CodegenTarget) =>
    safeInvoke<string>("generate_code", { ir, target }),
  saveCollectionItem: (ir: RequestIR, folderId: string) =>
    safeInvoke<Collection>("save_collection_item", { ir, folderId }),
  deleteCollectionItem: (id: string) =>
    safeInvoke<Collection>("delete_collection_item", { id }),
  createFolder: (name: string, parentId: string) =>
    safeInvoke<Collection>("create_folder", { name, parentId }),
  saveEnvironment: (env: Environment) =>
    safeInvoke<EnvironmentFile>("save_environment", { env }),
  setActiveEnvironment: (id: string) =>
    safeInvoke<EnvironmentFile>("set_active_environment", { id }),
  listHistory: (limit: number) =>
    safeInvoke<ResponseSnapshot[]>("list_history", { limit }),
  importSpec: (text: string, name: string | null) =>
    safeInvoke<ImportResult>("import_external_spec", { text, name }),
  startTestRun: (reqIds: string[], config: RunConfig) =>
    safeInvoke<string>("start_test_run", { reqIds, config }),
  cancelTestRun: (runId: string) => safeInvoke<void>("cancel_test_run", { runId }),
  startBenchmark: (ir: RequestIR, config: BenchConfig) =>
    safeInvoke<string>("start_benchmark", { ir, config }),
  stopBenchmark: (benchId: string) => safeInvoke<void>("stop_benchmark", { benchId }),
  listBenchReports: () => safeInvoke<import("../types").ReportListItem[]>("list_bench_reports"),
  exportBenchReport: (benchId: string, format: "html" | "md" | "json", path: string) =>
    safeInvoke<void>("export_bench_report", { benchId, format, path }),
  compareBenchReports: (idA: string, idB: string) =>
    safeInvoke<BenchDiff>("compare_bench_reports", { idA, idB }),
  toggleProxy: (enable: boolean, port: number) =>
    safeInvoke<ProxyStatus>("toggle_proxy", { enable, port }),
  exportCaCert: (path: string) => safeInvoke<string>("export_ca_cert", { destPath: path }),
  listCaptured: (filter: CaptureFilter) =>
    safeInvoke<CapturedExchange[]>("list_captured", { filter }),
  clearCaptured: () => safeInvoke<void>("clear_captured"),
  addMapLocalRule: (rule: MapLocalRule) => safeInvoke<void>("add_map_local_rule", { rule }),
  listMapLocalRules: () => safeInvoke<MapLocalRule[]>("list_map_local_rules"),
  capturedToRequest: (exchange: CapturedExchange) =>
    safeInvoke<RequestIR>("captured_to_request", { exchange }),
  reorderRequests: (folderId: string, orderedIds: string[]) =>
    safeInvoke<Collection>("reorder_requests", { folderId, orderedIds }),
  readTextFile: (path: string) => safeInvoke<string>("read_text_file", { path }),
  writeTextFile: (path: string, content: string) =>
    safeInvoke<void>("write_text_file", { path, content }),

  // ---- 网络诊断 ----
  netdiagTcping: (host: string, port: number, count: number) =>
    safeInvoke<TcpPingResult[]>("netdiag_tcping", { host, port, count }),
  netdiagParseTargets: (input: string) =>
    safeInvoke<[string, number][]>("netdiag_parse_targets", { input }),
  netdiagBatchPortScan: (targets: [string, number][], concurrency: number) =>
    safeInvoke<TcpPingResult[]>("netdiag_batch_port_scan", { targets, concurrency }),
  netdiagCidrScan: (cidr: string, port: number, concurrency: number) =>
    safeInvoke<string>("netdiag_cidr_scan", { cidr, port, concurrency }),
  netdiagStartMonitor: (host: string, port: number, intervalMs: number) =>
    safeInvoke<string>("netdiag_start_monitor", { host, port, intervalMs }),
  netdiagStopTask: (id: string) => safeInvoke<boolean>("netdiag_stop_task", { id }),
  netdiagDnsLookup: (domain: string, recordType: string, server: string) =>
    safeInvoke<DnsLookupResult>("netdiag_dns_lookup", { domain, recordType, server }),
  netdiagTlsInspect: (target: string) =>
    safeInvoke<TlsCertReport>("netdiag_tls_inspect", { target }),
  netdiagHttpWaterfall: (url: string) =>
    safeInvoke<HttpTimingWaterfall>("netdiag_http_waterfall", { url }),
  netdiagCorsCheck: (url: string, origin: string, method: string, headers: string[]) =>
    safeInvoke<CorsDiagnoseReport>("netdiag_cors_check", { url, origin, method, headers }),
  netdiagIpInfo: () => safeInvoke<IpInfoReport>("netdiag_ip_info"),
  netdiagSubnetCalc: (cidr: string) =>
    safeInvoke<SubnetInfo>("netdiag_subnet_calc", { cidr }),
  netdiagLocalPorts: (filter: string) =>
    safeInvoke<LocalPort[]>("netdiag_local_ports", { filter }),
  netdiagUdpProbe: (target: string, payload: string, isHex: boolean, timeoutMs: number) =>
    safeInvoke<UdpProbeResult>("netdiag_udp_probe", { target, payload, isHex, timeoutMs }),
  netdiagTraceroute: (host: string) => safeInvoke<string>("netdiag_traceroute", { host }),
  netdiagQuickDiagnose: (url: string) =>
    safeInvoke<QuickDiagnoseReport>("netdiag_quick_diagnose", { url }),

  webhookStart: (port: number, status: number, body: string) =>
    safeInvoke<WebhookStatus>("webhook_start", { port, status, body }),
  webhookStop: () => safeInvoke<WebhookStatus>("webhook_stop"),
  webhookStatus: () => safeInvoke<WebhookStatus>("webhook_status"),
  webhookClear: () => safeInvoke<void>("webhook_clear"),
  tcpClientConnect: (host: string, port: number) =>
    safeInvoke<string>("tcp_client_connect", { host, port }),
  tcpClientSend: (id: string, payload: string, isHex: boolean) =>
    safeInvoke<number>("tcp_client_send", { id, payload, isHex }),
  tcpClientDisconnect: (id: string) =>
    safeInvoke<boolean>("tcp_client_disconnect", { id }),
  saveVirtualHosts: (groups: VirtualHostGroup[]) =>
    safeInvoke<VirtualHostGroup[]>("save_virtual_hosts", { groups }),
  loadVirtualHosts: () => safeInvoke<VirtualHostGroup[]>("load_virtual_hosts"),
};

export async function pickSavePath(defaultName: string, filters?: string[]): Promise<string | null> {
  try {
    const result = await save({ defaultPath: defaultName, filters: filters?.map((ext) => ({
      name: ext.toUpperCase(),
      extensions: [ext],
    })) });
    return result;
  } catch {
    return null;
  }
}

export function onRunnerItem(fn: (item: TestItemResult) => void): Promise<UnlistenFn> {
  return safeListen<TestItemResult>("runner:item_finished", fn);
}

export function onRunnerDone(fn: (summary: RunSummary) => void): Promise<UnlistenFn> {
  return safeListen<RunSummary>("runner:run_completed", fn);
}

export function onBenchTick(fn: (bucket: TimeBucket) => void): Promise<UnlistenFn> {
  return safeListen<TimeBucket>("bench:tick", fn);
}

export function onBenchDone(fn: (report: BenchReport) => void): Promise<UnlistenFn> {
  return safeListen<BenchReport>("bench:completed", fn);
}

export function onProxyCaptured(fn: (exchange: CapturedExchange) => void): Promise<UnlistenFn> {
  return safeListen<CapturedExchange>("proxy:captured", fn);
}

export interface SseEventPayload {
  stream_id: string;
  event: import("../types").SseEvent;
}

export function onSseEvent(fn: (payload: SseEventPayload) => void): Promise<UnlistenFn> {
  return safeListen<SseEventPayload>("sse:event", fn);
}

export function onMonitorTick(fn: (item: TcpPingResult) => void): Promise<UnlistenFn> {
  return safeListen<TcpPingResult>("netdiag:monitor_tick", fn);
}
export function onScanProgress(fn: (item: TcpPingResult) => void): Promise<UnlistenFn> {
  return safeListen<TcpPingResult>("netdiag:scan_progress", fn);
}
export function onTraceHop(fn: (item: import("../types").TraceHop) => void): Promise<UnlistenFn> {
  return safeListen<import("../types").TraceHop>("netdiag:trace_hop", fn);
}
export function onWebhookReceived(fn: (item: import("../types").WebhookRecord) => void): Promise<UnlistenFn> {
  return safeListen<import("../types").WebhookRecord>("webhook:received", fn);
}
export function onTcpMessage(
  fn: (item: [string, import("../types").TcpMessage]) => void,
): Promise<UnlistenFn> {
  return safeListen<[string, import("../types").TcpMessage]>("tcp_client:message", fn);
}

export const assertionTypes: { value: AssertionRule["type"]; label: string }[] = [
  { value: "StatusCode", label: "状态码 StatusCode" },
  { value: "JsonPath", label: "JSONPath" },
  { value: "DurationMs", label: "耗时 DurationMs" },
  { value: "BodyContains", label: "Body 包含" },
  { value: "Regex", label: "正则 Regex" },
  { value: "JsonSchema", label: "JSON Schema 契约" },
  { value: "Header", label: "响应头 Header" },
];
