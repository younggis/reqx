
# ApiForge / Reqx 扩展模块设计文档（网络诊断与高频测试工具箱）

本文档作为 `docs/ARCHITECTURE.md` 与 `docs/PRD.md` 的增量扩展规范，定义**网络诊断模块（`crates/netdiag`）**及**高频联调辅助工具**的架构设计、数据结构、IPC 协议、CLI 命令与界面交互。

---

## 一、 新增模块与技术选型

在原有 Cargo Workspace 中新增独立 Crate：`crates/netdiag`，并在 `crates/core` 与 `crates/runner` 中进行轻量能力增强。

### 1.1 `crates/netdiag` 子模块与依赖清单

| 子模块 | 核心功能 | 推荐 Rust 依赖与实现要点 |
| :--- | :--- | :--- |
| **`tcping`** | 单点/批量 TCP 端口探测、持续 TCPing 监测、CIDR 网段端口快扫 | `tokio::net::TcpStream` + `tokio::sync::Semaphore` + `ipnetwork` |
| **`ping`** | ICMP Ping、RTT（Min/Avg/Max/抖动）与丢包率统计 | 优先 `surge-ping`；无 Raw Socket 权限时自动降级调用系统 `ping` 命令并正则解析 |
| **`dns`** | 指定多组 DNS 服务器（系统 / `223.5.5.5` / `1.1.1.1` / `8.8.8.8`）对比查询 `A`/`AAAA`/`CNAME`/`MX`/`TXT`/`NS` | `hickory-resolver` |
| **`tls`** | 证书链、颁发者、有效期与过期预警、SAN 域名、TLS 版本与 ALPN（`h2`/`http/1.1`）探测 | `tokio-rustls` + `x509-parser` |
| **`http_trace`** | HTTP 5 阶段耗时拆解（DNS / TCP / TLS / TTFB / Transfer） | 分步计时：`hickory-resolver` → `TcpStream` → `tokio-rustls` → `hyper` |
| **`ip_info`** | 离线 IP 归属地、本机网卡 IP、按需公网出口 IP、CIDR 子网计算 | `ip2region` 或 `maxminddb`（无离线库文件时优雅降级提示）、`if-addrs`、`ipnetwork` |
| **`local_ports`** | 本机监听 TCP/UDP 端口与对应进程（PID / 进程名）查询 | `netstat2` + `sysinfo`（无管理员权限时未知进程显示 `Unknown`） |
| **`udp`** | UDP 自定义文本/Hex 载荷发包与超时回包监听 | `tokio::net::UdpSocket` |
| **`trace`** | 路由追踪（逐跳 IP、归属地与耗时） | 封装系统命令（Windows `tracert -d` / Linux & macOS `traceroute -n`），流式解析输出 |
| **`cors`** | CORS 跨域预检（`OPTIONS`）诊断与原因判定 | 复用 `reqwest` 发送预检请求，自动校验 `Access-Control-Allow-*` 响应头 |
| **`webhook`** | 本地临时 Webhook 回调接收器（Echo Server） | `axum` / `hyper` 监听本地端口，记录所有入站请求并支持自定义固定响应 |
| **`tcp_client`** | 原始 TCP Socket 调试客户端（ASCII / Hex 收发与心跳） | `tokio::net::TcpStream` + `tokio::sync::mpsc` |

### 1.2 现有模块轻量增强
* **虚拟 Hosts 映射（`crates/core`）**：在 `reqwest::ClientBuilder` 构建请求客户端时，通过 `resolve_to_addrs(domain, &[addr])` 注入当前激活分组的虚拟 Hosts 规则（仅对本工具生效，无需修改系统 `/etc/hosts` 与管理员权限）。
* **JSON Schema 契约断言（`crates/runner`）**：引入 `jsonschema` crate，在 `AssertionRule` 中新增 `JsonSchema(String)` 变体，支持批量测试时一键校验响应体结构与字段类型。
* **JWT 悬停解析与编解码工具条（`apps/desktop` 前端）**：纯前端实现（`base64` / URL / 时间戳互转 + JWT Header/Payload 解码与过期倒计时），零后端负担。

---

## 二、 核心数据结构（`crates/netdiag/src/models.rs`）

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TcpPingResult {
    pub host: String,
    pub port: u16,
    pub reachable: bool,
    pub latency_ms: Option<f64>,
    pub error: Option<String>,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpTimingWaterfall {
    pub dns_ms: f64,
    pub tcp_ms: f64,
    pub tls_ms: Option<f64>,
    pub ttfb_ms: f64,
    pub transfer_ms: f64,
    pub total_ms: f64,
    pub resolved_ip: String,
    pub status_code: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TlsCertReport {
    pub subject: String,
    pub issuer: String,
    pub valid_from: String,
    pub valid_until: String,
    pub days_remaining: i64,
    pub san_domains: Vec<String>,
    pub negotiated_protocol: String,
    pub alpn: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickDiagnoseReport {
    pub target_host: String,
    pub target_port: u16,
    pub dns_ips: Vec<String>,
    pub ip_location: Option<String>,
    pub tcp_check: TcpPingResult,
    pub tls_check: Option<TlsCertReport>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorsDiagnoseReport {
    pub allowed: bool,
    pub allow_origin: Option<String>,
    pub allow_methods: Option<String>,
    pub allow_headers: Option<String>,
    pub allow_credentials: Option<bool>,
    pub issues: Vec<String>, // 明确指出缺失的 Header 或配置冲突
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookRecord {
    pub id: String,
    pub timestamp: i64,
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub remote_addr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualHostGroup {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub rules: Vec<(String, String, bool)>, // (domain, ip, enabled)
}

```

---

## 三、 产品功能与交互规格（PRD 补充）

### 3.1 网络诊断工作台（左侧导航新增 `网络诊断 / NetDiag`）

内部按紧凑子标签页组织：

1. **连通性与监测（TCPing / Ping / 批量端口 / CIDR 扫描）**
* 单点测试与持续监测模式（按秒绘制延迟折线图、显示丢包率与断连时间点）。
* 批量端口巡检：支持粘贴多行 `IP:Port` 或单个 IP + 逗号端口列表，并发输出绿/红状态表。
* CIDR 网段快扫：输入网段（如 `192.168.1.0/24`）与目标端口，流式列出存活服务。


2. **HTTP 链路耗时（Timing Waterfall）**
* 输入 URL，以横向甘特图展示 `DNS`、`TCP`、`TLS`、`TTFB`、`Transfer` 耗时占比与毫秒数。


3. **DNS 对比 & TLS 证书 & CORS 预检**
* **DNS 对比**：一键并排对比系统默认、阿里、Cloudflare、Google DNS 的解析结果。
* **TLS 检查**：展示证书链与剩余天数（小于 30 天标黄、过期标红）、TLS 版本与 ALPN。
* **CORS 诊断**：输入目标 URL、Origin、Method、自定义 Headers，一键发送 `OPTIONS` 预检并输出人类可读的跨域失败原因。


4. **IP 信息 / 子网计算 / 本机端口**
* 顶部常驻本机网卡 IP 与按需刷新的公网 IP；支持查询任意 IP 归属地。
* CIDR 子网计算器：输入网段即时输出掩码、起止可用 IP、广播地址、主机数。
* 本机端口占用表：列出本机监听的 TCP/UDP 端口、PID、进程名，支持按关键词过滤。


5. **UDP 探测 / 路由追踪 / 原始 TCP 客户端**
* UDP 自定义文本/Hex 发包与回包查看；Traceroute 逐跳流式表格；原始 TCP Socket 长连接收发窗口（ASCII/Hex 切换）。



### 3.2 本地 Webhook 接收器（Echo Server）

* 在左侧导航或工具箱内提供 `Webhook` 面板。
* 支持配置监听端口（默认 `9000`）、自定义返回状态码（如 `200`）与返回体（如 `{"code":"SUCCESS"}`）。
* 启动后实时流式展示所有打到本机该端口的回调请求详情，支持一键复制为 `curl` 或发送到主调试器重放。

### 3.3 与主调试器的深度联动

1. **报错「一键诊断」**：主调试器遇到 DNS 失败、连接拒绝、超时、TLS 握手失败时，错误面板显示「一键诊断此地址」按钮；点击后侧滑抽屉串行执行 `DNS → IP 归属地 → TCP 连通性 → TLS 证书`，给出明确的一句话结论。
2. **虚拟 Hosts 快速切换**：底部状态栏新增 `Hosts` 指示器，点击可勾选切换 Dev/Staging/Prod 虚拟 Hosts 分组，无需管理员权限即刻对工具内所有请求生效。
3. **JWT 悬停预览与编解码抽屉**：在请求 Header / Auth / 响应体中，鼠标悬停在 `eyJ...` 格式的 JWT 字符串上时，浮窗直接展示解码后的 Header/Payload 及过期倒计时；状态栏提供快捷入口打开 Base64 / URL / 时间戳编解码小工具。
4. **JSON Schema 断言**：在接口的 `Assertions` 标签页中新增 `JSON Schema` 断言类型，支持粘贴 Schema 并在批量测试（Runner）中自动校验。

---

## 四、 Tauri IPC 与 CLI 扩展

### 4.1 新增 Tauri Commands & Events

* **Commands**：
* `netdiag_tcping` / `netdiag_batch_port_scan` / `netdiag_cidr_scan` / `netdiag_start_monitor` / `netdiag_stop_task`
* `netdiag_dns_lookup` / `netdiag_tls_inspect` / `netdiag_http_waterfall` / `netdiag_cors_check`
* `netdiag_ip_info` / `netdiag_subnet_calc` / `netdiag_local_ports` / `netdiag_udp_probe` / `netdiag_traceroute`
* `netdiag_quick_diagnose(url: String) -> QuickDiagnoseReport`
* `webhook_start(port: u16, status: u16, body: String)` / `webhook_stop()`
* `tcp_client_connect` / `tcp_client_send` / `tcp_client_disconnect`
* `save_virtual_hosts` / `load_virtual_hosts`


* **Events**：
* `netdiag:monitor_tick`、`netdiag:scan_progress`、`netdiag:trace_hop`
* `webhook:received`、`tcp_client:message`



### 4.2 新增 CLI 子命令（`apps/cli`）

* `tcping <host:port> [--count <n>]`
* `ping <host> [--count <n>]`
* `dns <domain> [--type A] [--server 8.8.8.8]`
* `tls <host:port>`
* `waterfall <url>`
* `cors <url> --origin <origin> [--method POST]`
* `ip [ip_addr]` / `subnet <cidr>` / `ports [--filter <keyword>]`
* `webhook --port 9000 [--status 200] [--body '{"ok":true}']`
