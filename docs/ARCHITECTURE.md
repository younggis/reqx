# 文档一：项目技术架构与开发路线图

## 1. 项目概述与技术选型

**项目名称**：`ApiForge`（轻量级本地优先接口调试、测试、压测与抓包工具）

**核心架构原则**：重内核（Rust Workspace）、轻壳子（Tauri 2.0）、全链路共用统一中间表示（`RequestIR`）、本地纯文本存储（Git 友好）+ SQLite 索引。

### 1.1 锁定技术栈

* **后端语言与运行时**：Rust (Edition 2021) + `tokio` (full features)
* **桌面端框架**：Tauri 2.0（Rust 后端 + Web 前端，兼顾轻量体积与高密度 IDE 交互）
* **前端技术栈**：React 18 + TypeScript + Vite + Tailwind CSS + Zustand（状态管理）
* **核心前端组件**：
* 代码编辑器：CodeMirror 6（支持 JSON/XML/HTML 高亮、折叠、搜索、Diff 视图）
* 图表渲染：ECharts 或 Recharts（用于压测实时曲线与趋势图）
* 图标库：`lucide-react`


* **核心 Rust Crates**：
* HTTP 客户端：`reqwest` (rustls-tls, json, multipart, cookies, stream)
* 解析与代码生成：`shlex`、`url`、`tree-sitter`（`tree-sitter-python`、`tree-sitter-javascript`）、`minijinja`
* 存储：`serde`、`serde_json`、`toml`、`rusqlite` (bundled)
* 批量测试与断言：`jsonpath-rust`、`tokio-util` (`CancellationToken`)、`regex`
* 性能压测：`hdrhistogram`、`chrono`
* 网络抓包：`hudsucker`、`rcgen`、`sysproxy`、`http`、`hyper`
* 导入解析：`openapiv3`、`serde_yaml`
* CLI：`clap` (derive)



---

## 2. Cargo Workspace 目录结构

```text
apiforge/
├── Cargo.toml                      # Workspace 根配置与统一依赖版本管理
├── docs/
│   ├── ARCHITECTURE.md
│   └── PRD.md
├── crates/
│   ├── core/                       # 核心模型 (RequestIR)、变量引擎、HTTP/SSE 发送器
│   ├── parser-codegen/             # Smart Paste 嗅探、cURL/AST 解析、多语言代码生成
│   ├── storage/                    # 本地集合文件读写 (TOML)、SQLite 历史与快照管理
│   ├── runner/                     # 批量测试引擎、断言判定、变量提取、并发/串行调度
│   ├── bench/                      # 性能压测引擎、HdrHistogram 采集、HTML/MD/JSON 报告
│   ├── proxy/                      # MITM 代理抓包、CA 证书签发、系统代理接管与兜底还原
│   └── importer/                   # OpenAPI 3.0 / Swagger / Postman Collection 导入器
└── apps/
    ├── cli/                        # 独立单文件 CLI（供 CI/CD 跑测试与压测）
    └── desktop/                    # Tauri 2.0 桌面应用
        ├── src/                    # React + TypeScript 前端源码
        └── src-tauri/              # Tauri 后端胶水层（IPC Commands & Events）

```

---

## 3. 核心数据模型（`crates/core`）

所有模块均围绕 `RequestIR` 流转，严禁模块间私自定义不兼容的请求结构。

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyValueItem {
    pub key: String,
    pub value: String,
    pub enabled: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum BodyIR {
    None,
    Json(String),
    Raw { content: String, content_type: String },
    FormUrlEncoded(Vec<KeyValueItem>),
    Multipart(Vec<MultipartItem>),
    Binary(String), // 本地文件路径
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum AuthIR {
    None,
    Bearer { token: String },
    Basic { username: String, password: String },
    ApiKey { key: String, value: String, add_to: String }, // "header" | "query"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestOptions {
    pub timeout_ms: u64,
    pub follow_redirects: bool,
    pub verify_ssl: bool,
    pub proxy_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestIR {
    pub id: String,
    pub name: String,
    pub method: String, // GET, POST, PUT, DELETE, PATCH, HEAD, OPTIONS
    pub url: String,    // 基础 URL（可含 {{var}}）
    pub query: Vec<KeyValueItem>,
    pub headers: Vec<KeyValueItem>,
    pub body: BodyIR,
    pub auth: AuthIR,
    pub options: RequestOptions,
    pub assertions: Vec<AssertionRule>,     // 供 Runner 使用
    pub extractors: Vec<VariableExtractor>, // 供 Runner 串行链路使用
}

```

---

## 4. 核心模块架构设计

### 4.1 统一中间表示与多语言互转（`crates/parser-codegen`）

采用 **`N → 1 → N`** 架构，避免两两转换爆炸：

* **输入嗅探器 (`Sniffer`)**：按优先级识别剪贴板文本：
1. 以 `curl ` 开头 → `CurlParser`（基于 `shlex` 拆词，解析 `-X`, `-H`, `-d/--data-raw`, `-F`, `-u`, `-b`, `-k`）。
2. 以 `fetch(` 开头 → `JsAstParser`（基于 `tree-sitter-javascript` 提取静态字面量，动态变量转为 `{{var}}`）。
3. 包含 `requests.` 或 `httpx.` → `PyAstParser`（基于 `tree-sitter-python` 提取静态字面量，不执行脚本）。
4. 首行匹配 `^(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS)\s+/\S*\s+HTTP/` → `RawHttpParser`。
5. 以 `http://` 或 `https://` 开头 → `UrlParser`（自动拆解 Query 到表格）。


* **浏览器噪声 Header 降噪**：解析完成后，自动将 `sec-ch-ua*`、`sec-fetch-*`、`accept-language`、`priority`、`upgrade-insecure-requests` 等非业务头标记为 `enabled: false` 并排在列表末尾。
* **代码生成器 (`Codegen`)**：基于 `minijinja` 或 Rust `fmt::Write`，将 `RequestIR` 精准渲染为：
* Linux `curl`（正确处理单引号转义与反斜杠换行）
* Python（`requests` / `httpx`）
* JavaScript（`fetch` / `axios`）



### 4.2 批量测试与任务调度（`crates/runner`）

* **断言引擎**：支持 `StatusCode`、`JsonPath`（`==`, `!=`, `>`, `<`, `contains`, `exists`）、`DurationMs`、`BodyContains`、`Regex`。
* **执行调度**：
* **并发模式**：使用 `tokio::sync::Semaphore` 控制最大并发数（默认 5）。
* **串行模式**：按列表顺序执行，每条请求结束后运行 `extractors`（基于 JSONPath / Header 提取值写入临时运行上下文 `HashMap<String, String>`，覆盖当前环境变量供后续接口使用）。


* **实时控制与流式推送**：通过 `CancellationToken` 支持随时中止；每完成一条请求通过 `tokio::sync::mpsc::Sender<TestItemResult>` 推送给 Tauri Event 或 CLI 终端。

### 4.3 性能压测与低内存报告（`crates/bench`）

* **压测引擎**：基于 `reqwest::Client` 连接池复用 + `tokio` 任务池，支持固定并发（VUs）+ 持续时间（秒）或总请求数模式。
* **低内存指标采集**：
* 全局维护一个 `hdrhistogram::Histogram<u64>`（记录微秒级耗时），固定几十 KB 内存即可精确计算 `Min / Avg / P50 / P90 / P95 / P99 / Max`。
* 按 1 秒分桶（`TimeBucket`）记录每秒 QPS、成功数、错误数、P95 延迟，用于实时折线图。
* 错误归因分类统计：HTTP 状态码分布 + 网络错误（Timeout/Connect/TLS）+ 业务断言失败（抽样保留前 5 条错误响应原文）。


* **报告导出**：
* **单文件离线 HTML**：用 `minijinja` 将指标、错误分布与内联 SVG/Canvas 图表渲染为独立 `.html` 文件，双击离线可看。
* **Markdown 摘要**：一键生成标准 Markdown 统计表格。
* **JSON 快照**：持久化保存，支持选取两份历史报告计算 QPS 与 P99 的增量 Diff。



### 4.4 MITM 网络抓包（`crates/proxy`）

* **代理核心**：基于 `hudsucker` 监听本地端口（默认 `127.0.0.1:8888`）。
* **HTTPS 解密**：首次启动时通过 `rcgen` 生成本地 Root CA 证书与私钥并持久化到应用配置目录；拦截 `CONNECT` 时动态签发目标域名证书。提供系统信任证书的安装指引命令。
* **系统代理接管与防断网兜底**：通过 `sysproxy` 一键开关系统代理；在应用退出回调、`ctrlc` 信号及 `std::panic::set_hook` 中强制执行还原逻辑，防止异常退出导致宿主机断网。
* **内存保护**：后端使用固定容量环形缓冲（`VecDeque`，默认上限 1000 条），超过 2MB 的二进制/媒体响应体仅保留元数据，不缓存 Body。

---

## 5. Tauri IPC 通信协议（`apps/desktop/src-tauri`）

### Commands（前端主动调用）

* `send_request(ir: RequestIR, env_id: Option<String>) -> ResponseSnapshot`
* `parse_clipboard_text(text: String) -> Result<RequestIR, String>`
* `generate_code(ir: RequestIR, target: CodegenTarget) -> String`
* `save_collection_item / load_workspace / list_history / import_external_spec`
* `start_test_run(req_ids: Vec<String>, config: RunConfig) -> String`（返回 `run_id`）
* `cancel_test_run(run_id: String)`
* `start_benchmark(ir: RequestIR, config: BenchConfig) -> String`（返回 `bench_id`）
* `stop_benchmark(bench_id: String)`
* `export_bench_report(bench_id: String, format: ReportFormat, path: String)`
* `compare_bench_reports(id_a: String, id_b: String) -> BenchDiff`
* `toggle_proxy(enable: bool, port: u16) -> ProxyStatus`
* `export_ca_cert(dest_path: String)`

### Events（Rust 后端实时推送）

* `runner:item_finished`：单条批量测试结果
* `runner:run_completed`：批量测试汇总
* `bench:tick`：压测每秒实时桶数据（QPS、P95、错误率）
* `bench:completed`：压测最终完整报告
* `proxy:captured`：抓包新捕获的 HTTP/HTTPS 请求摘要

---

## 6. 分阶段开发路线图（Milestones）

1. **Milestone 1（核心内核与互转）**：搭建 Cargo Workspace，完成 `core`、`parser-codegen`、`storage`，并用 `cargo test` 跑通 HTTP 发送、动态变量、Smart Paste（cURL/URL/fetch/Python/RawHTTP）与多语言代码生成。
2. **Milestone 2（测试、压测与导入引擎）**：完成 `runner`、`bench`、`importer` 与 `apps/cli`，跑通断言、变量提取链、高并发压测、单文件 HTML/MD 报告导出及 OpenAPI/Postman 导入。
3. **Milestone 3（MITM 抓包引擎）**：完成 `proxy`（`hudsucker` + `rcgen` + `sysproxy` + 环形缓冲 + 退出还原兜底 + Map Local 规则）。
4. **Milestone 4（桌面端 GUI 集成）**：搭建 Tauri 2.0 + React + Tailwind + CodeMirror 6 高密度 IDE 界面，完整对接所有 IPC Commands 与实时 Events，完成全链路联调与打包校验。

---
