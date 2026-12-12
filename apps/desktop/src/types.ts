// 与 Rust 后端 serde 结构一一对应。

export interface KeyValueItem {
  key: string;
  value: string;
  enabled: boolean;
  description?: string | null;
}

export interface MultipartItem {
  key: string;
  is_file: boolean;
  value: string;
  enabled: boolean;
  content_type?: string | null;
  filename?: string | null;
}

export type BodyIR =
  | { type: "None" }
  | { type: "Json"; data: string }
  | { type: "Raw"; data: { content: string; content_type: string } }
  | { type: "FormUrlEncoded"; data: KeyValueItem[] }
  | { type: "Multipart"; data: MultipartItem[] }
  | { type: "Binary"; data: string };

export type AuthIR =
  | { type: "None" }
  | { type: "Bearer"; token: string }
  | { type: "Basic"; username: string; password: string }
  | { type: "ApiKey"; key: string; value: string; add_to: string };

export interface VirtualHostRule {
  domain: string;
  ip: string;
  enabled: boolean;
}

export interface RequestOptions {
  timeout_ms: number;
  follow_redirects: boolean;
  verify_ssl: boolean;
  proxy_url?: string | null;
  virtual_hosts: VirtualHostRule[];
}

export type CompareOp = "eq" | "noteq" | "gt" | "lt" | "gte" | "lte" | "contains" | "exists";

export type AssertionRule =
  | { type: "StatusCode"; expected: number }
  | { type: "JsonPath"; path: string; op: CompareOp; expected?: string | null }
  | { type: "DurationMs"; op: CompareOp; expected: number }
  | { type: "BodyContains"; text: string }
  | { type: "Regex"; pattern: string }
  | { type: "JsonSchema"; schema: string }
  | { type: "Header"; name: string; op: CompareOp; expected?: string | null };

export type VariableExtractor =
  | { source: "JsonPath"; name: string; path: string; default?: string | null }
  | { source: "Header"; name: string; header: string; default?: string | null }
  | { source: "Body"; name: string };

export interface RequestIR {
  id: string;
  name: string;
  method: string;
  url: string;
  query: KeyValueItem[];
  headers: KeyValueItem[];
  body: BodyIR;
  auth: AuthIR;
  options: RequestOptions;
  assertions: AssertionRule[];
  extractors: VariableExtractor[];
}

export interface ResponseSnapshot {
  id: string;
  request_id: string;
  request_name: string;
  method: string;
  url: string;
  status: number;
  status_text: string;
  duration_ms: number;
  size_bytes: number;
  headers: KeyValueItem[];
  cookies: KeyValueItem[];
  body: string;
  content_type: string;
  created_at: string;
  error?: string | null;
}

export interface SseEvent {
  event?: string | null;
  data: string;
  id?: string | null;
}

export interface SseStart {
  stream_id: string;
  is_stream: boolean;
  response: ResponseSnapshot;
}

export interface Folder {
  id: string;
  name: string;
  parent_id: string;
}

export interface StoredRequest {
  id: string;
  folder_id: string;
  name: string;
  ir_json: string;
}

export interface Collection {
  version: number;
  name: string;
  folders: Folder[];
  requests: StoredRequest[];
}

export interface EnvVar {
  key: string;
  value: string;
  secret: boolean;
}

export interface Environment {
  id: string;
  name: string;
  variables: EnvVar[];
}

export interface EnvironmentFile {
  version: number;
  active_id: string;
  environments: Environment[];
}

export type RunMode =
  | { type: "parallel"; concurrency: number }
  | { type: "serial" };

export interface RunConfig {
  mode: RunMode;
  stop_on_failure: boolean;
  env: Record<string, string>;
}

export interface AssertionOutcome {
  index: number;
  passed: boolean;
  message: string;
}

export interface TestItemResult {
  id: string;
  run_id: string;
  request_id: string;
  name: string;
  status: number;
  duration_ms: number;
  passed: boolean;
  skipped: boolean;
  assertions: AssertionOutcome[];
  extracted: Record<string, string>;
  response: ResponseSnapshot;
  request: RequestIR;
  error?: string | null;
  finished_at: string;
}

export interface RunSummary {
  run_id: string;
  total: number;
  passed: number;
  failed: number;
  skipped: number;
  duration_ms: number;
  pass_rate: number;
  results: TestItemResult[];
}

export type BenchMode =
  | { type: "duration"; seconds: number }
  | { type: "total_requests"; count: number };

export interface BenchConfig {
  vus: number;
  mode: BenchMode;
  assertions_enabled: boolean;
}

export interface TimeBucket {
  second: number;
  requests: number;
  success: number;
  errors: number;
  avg_us: number;
  p95_us: number;
  p99_us: number;
  bytes: number;
}

export interface BenchReport {
  id: string;
  created_at: string;
  request_name: string;
  method: string;
  url: string;
  config: BenchConfig;
  total_requests: number;
  success: number;
  errors: number;
  duration_secs: number;
  qps: number;
  throughput_bytes_per_sec: number;
  min_us: number;
  avg_us: number;
  p50_us: number;
  p90_us: number;
  p95_us: number;
  p99_us: number;
  max_us: number;
  status_distribution: Record<string, number>;
  error_kinds: Record<string, number>;
  error_samples: string[];
  buckets: TimeBucket[];
  request: RequestIR;
}

export interface ReportListItem {
  id: string;
  created_at: string;
  name: string;
  url: string;
  qps: number;
  p99_us: number;
  success_rate: number;
}

export interface BenchDiff {
  id_a: string;
  id_b: string;
  qps_delta: number;
  qps_percent: number;
  p99_delta_us: number;
  p99_percent: number;
  avg_delta_us: number;
  avg_percent: number;
  success_rate_delta: number;
  improved: boolean;
}

export interface CapturedExchange {
  id: string;
  timestamp: string;
  method: string;
  url: string;
  host: string;
  status: number;
  request_headers: KeyValueItem[];
  response_headers: KeyValueItem[];
  request_body: string;
  response_body: string;
  request_size: number;
  response_size: number;
  content_type: string;
  duration_ms: number;
  body_truncated: boolean;
  mocked: boolean;
  is_api: boolean;
}

export interface CaptureFilter {
  only_api: boolean;
  domain?: string | null;
  method?: string | null;
  status?: number | null;
  keyword?: string | null;
}

export interface MapLocalRule {
  id: string;
  url_pattern: string;
  body_json: string;
  status: number;
  content_type: string;
  enabled: boolean;
}

export interface ProxyStatus {
  enabled: boolean;
  port: number;
  system_proxy_enabled: boolean;
  captured: number;
}

export interface WorkspaceSnapshot {
  workspace: string;
  collection: Collection;
  environments: EnvironmentFile;
  recent_history: ResponseSnapshot[];
  reports: ReportListItem[];
  proxy: ProxyStatus;
}

export type CodegenTarget =
  | "curl"
  | "python_requests"
  | "python_httpx"
  | "js_fetch"
  | "js_axios";

export interface ImportResult {
  name: string;
  format: string;
  roots: ImportedNode[];
}

export type ImportedNode =
  | { type: "folder"; name: string; children: ImportedNode[] }
  | { type: "request"; name: string; ir: RequestIR };

// ---- 网络诊断（netdiag）----

export interface TcpPingResult {
  host: string; port: number; reachable: boolean; latency_ms: number | null;
  error: string | null; timestamp: number;
}
export interface PingResult {
  host: string; sent: number; received: number; loss_percent: number;
  min_ms: number | null; avg_ms: number | null; max_ms: number | null;
  jitter_ms: number | null; samples_ms: number[]; method: string;
  error: string | null; timestamp: number;
}
export interface DnsLookupResult {
  domain: string; record_type: string; server: string; values: string[];
  latency_ms: number; error: string | null;
}
export interface HttpTimingWaterfall {
  dns_ms: number; tcp_ms: number; tls_ms: number | null; ttfb_ms: number;
  transfer_ms: number; total_ms: number; resolved_ip: string; status_code: number;
}
export interface TlsCertReport {
  subject: string; issuer: string; valid_from: string; valid_until: string;
  days_remaining: number; san_domains: string[]; negotiated_protocol: string;
  alpn: string | null;
}
export interface CorsDiagnoseReport {
  allowed: boolean; allow_origin: string | null; allow_methods: string | null;
  allow_headers: string | null; allow_credentials: boolean | null; issues: string[];
}
export interface QuickDiagnoseReport {
  target_host: string; target_port: number; dns_ips: string[];
  ip_location: string | null; tcp_check: TcpPingResult;
  tls_check: TlsCertReport | null; summary: string;
}
export interface SubnetInfo {
  cidr: string; network: string; netmask: string; broadcast: string;
  first_usable: string; last_usable: string; total_hosts: number; usable_hosts: number;
}
export interface LocalInterface { name: string; addresses: string[] }
export interface IpInfoReport {
  local_interfaces: LocalInterface[]; public_ip: string | null; public_ip_error: string | null;
}
export interface LocalPort {
  protocol: string; address: string; port: number; state: string;
  pid: number | null; process: string;
}
export interface UdpProbeResult {
  target: string; sent_bytes: number; reply: string | null; reply_hex: string | null;
  latency_ms: number | null; error: string | null;
}
export interface TraceHop { hop: number; ip: string; latency_ms: number | null; raw: string }
export interface TcpMessage { direction: string; payload: string; hex: string; timestamp: number }
export interface WebhookRecord {
  id: string; timestamp: number; method: string; path: string; query: string;
  headers: [string, string][]; body: string; remote_addr: string;
}
export interface WebhookStatus {
  running: boolean; port: number; status_code: number; body: string; records: WebhookRecord[];
}
export interface VirtualHostGroup {
  id: string; name: string; enabled: boolean; rules: [string, string, boolean][];
}

export function countImportedRequests(result: ImportResult): number {
  const count = (node: ImportedNode): number =>
    node.type === "request" ? 1 : node.children.reduce((sum, child) => sum + count(child), 0);
  return result.roots.reduce((sum, node) => sum + count(node), 0);
}

export function emptyRequest(): RequestIR {
  return {
    id: crypto.randomUUID(),
    name: "New Request",
    method: "GET",
    url: "https://",
    query: [],
    headers: [],
    body: { type: "None" },
    auth: { type: "None" },
    options: { timeout_ms: 30000, follow_redirects: true, verify_ssl: true, proxy_url: null, virtual_hosts: [] },
    assertions: [],
    extractors: [],
  };
}

/** 将可能不完整的请求对象补齐为完整的 RequestIR，避免界面读取缺失字段时崩溃。 */
export function normalizeRequest(input: Partial<RequestIR> | null | undefined): RequestIR {
  const base = emptyRequest();
  if (!input || typeof input !== "object") return base;
  return {
    ...base,
    ...input,
    id: input.id || base.id,
    name: input.name || base.name,
    method: input.method || base.method,
    url: input.url ?? base.url,
    query: input.query ?? [],
    headers: input.headers ?? [],
    body: input.body ?? { type: "None" },
    auth: input.auth ?? { type: "None" },
    options: { ...base.options, ...(input.options ?? {}) },
    assertions: input.assertions ?? [],
    extractors: input.extractors ?? [],
  };
}

export function fromStored(item: StoredRequest): RequestIR {
  try {
    return normalizeRequest({ ...JSON.parse(item.ir_json), id: item.id, name: item.name });
  } catch {
    return { ...emptyRequest(), id: item.id, name: item.name };
  }
}

export function kv(key: string, value: string, enabled = true): KeyValueItem {
  return { key, value, enabled, description: null };
}

const VAR_TOKEN = /(\{\{[^{}]+\}\})/;

/** 编码时保留 {{var}} 占位符原样，便于调试时阅读。 */
function encodePreservingVars(value: string): string {
  return value
    .split(VAR_TOKEN)
    .map((chunk) => (chunk.startsWith("{{") && chunk.endsWith("}}") ? chunk : encodeURIComponent(chunk)))
    .join("");
}

function decodeSafe(value: string): string {
  try {
    return decodeURIComponent(value.replace(/\+/g, " "));
  } catch {
    return value;
  }
}

/** 将含查询串的 URL 拆成基础 URL + Query 表格（用于 URL 与 Params 双向同步）。 */
export function splitUrlQuery(url: string): { base: string; items: KeyValueItem[] } {
  const index = url.indexOf("?");
  if (index < 0) return { base: url, items: [] };
  const base = url.slice(0, index);
  const items = url
    .slice(index + 1)
    .split("&")
    .filter((pair) => pair.length > 0)
    .map((pair) => {
      const eq = pair.indexOf("=");
      const key = eq < 0 ? pair : pair.slice(0, eq);
      const value = eq < 0 ? "" : pair.slice(eq + 1);
      return kv(decodeSafe(key), decodeSafe(value));
    });
  return { base, items };
}

/** 基础 URL + Query 表格 → 完整 URL。 */
export function joinUrlQuery(base: string, items: KeyValueItem[]): string {
  const active = items.filter((item) => item.enabled && item.key);
  if (active.length === 0) return base;
  const query = active
    .map((item) => `${encodePreservingVars(item.key)}=${encodePreservingVars(item.value)}`)
    .join("&");
  return `${base}${base.includes("?") ? "&" : "?"}${query}`;
}
