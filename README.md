# ReqX · ApiForge

**本地优先的 API 调试、测试与压测工作台**。零登录、纯本地存储，集合以 TOML 纯文本保存，天然适合 Git 管理。

> 仓库名：`reqx` · 应用与 CLI 可执行文件名：`apiforge`

---

## 功能特性

### 桌面端（Tauri 2 + React 18）

- **接口调试器**
  - Method / URL / Params / Headers / Body（None、JSON、Raw、Form、Multipart、Binary）/ Auth / Assertions / Extract / Settings。
  - URL 与 Query 参数双向实时同步，`{{variable}}` 高亮并展示解析值。
  - 响应支持 Pretty（CodeMirror 语法高亮与折叠）、Raw、Headers、Cookies、SSE 流式事件、JSON Diff 基准对比。
  - SSE 流式响应逐条追加，支持合并文本复制。
- **智能粘贴与代码互转**
  - 自动识别 cURL、`fetch`、Python requests、原始 HTTP 报文与带参 URL。
  - 在 cURL / Python(requests, httpx) / JavaScript(fetch, axios) 之间双向转换。
  - 浏览器复制产生的 `sec-*` 等噪声 Header 自动降噪并默认取消勾选。
- **批量测试（Runner）**：并发 / 串行模式、变量提取链、失败即停、仅重跑失败项，结果实时推送。
- **性能压测（Bench）**：VUs 与时长 / 总请求数模式，实时 QPS、错误率、P95/P99 曲线，历史报告对比与 HTML / Markdown / JSON 导出。
- **网络抓包（MITM Proxy）**：一键接管系统代理、自动生成并信任本地 CA、API 流量过滤、抓包记录可转入调试器 / 集合 / 代码 / Map Local 规则。
- **网络诊断工具箱**：连通性监测、HTTP 瀑布图、DNS / TLS / CORS、IP 与子网、端口扫描、UDP / Traceroute / TCP、Webhook Echo Server。
- **虚拟 Hosts**：无需管理员权限，按分组将域名解析到指定 IP，仅对工具内请求生效。
- **AI 时代交互**：命令面板（`Ctrl+K`）、一体化 URL 指挥栏、可拖拽上下 / 左右分栏、深色优先主题与精致浅色主题、底部状态栏 Popover。

### 独立 CLI

同一套 Rust 内核，支持脚本化与 CI 集成：Smart Paste、代码生成、OpenAPI / Swagger / Postman 导入、批量测试、压测报告导出，以及完整的网络诊断子命令。

---

## 技术栈

| 层 | 技术 |
|---|---|
| 后端 / 内核 | Rust（workspace，edition 2021） |
| HTTP / TLS | reqwest + rustls |
| 桌面端 | Tauri 2、React 18、TypeScript、Vite 6 |
| 样式 / 状态 | Tailwind CSS 3、Zustand 5 |
| 编辑器 / 图表 | CodeMirror 6、Recharts |
| 存储 | SQLite（rusqlite，WAL）+ TOML 文本集合 |
| 解析 / 代码生成 | tree-sitter（Python / JavaScript）、minijinja |
| 压测 | tokio、hdrhistogram |

---

## 仓库结构

```
apps/
  desktop/          Tauri 2 桌面端（React 前端 + Rust 命令层）
  cli/              独立命令行工具 apiforge
crates/
  core/             请求模型、HTTP 客户端、变量渲染
  parser-codegen/   智能粘贴、代码生成、导入解析
  storage/          集合、环境、历史记录的本地存储
  runner/           批量测试与断言 / 提取器
  bench/            压测引擎与报告
  proxy/            MITM 抓包代理与本地 CA
  netdiag/          网络诊断工具箱
docs/               产品、构建、扩展文档
scripts/            图标生成、端到端冒烟测试
tests/mock_api/     仅依赖 Python 标准库的本地测试服务
```

---

## 快速开始

### 环境要求

- Rust 1.90+（stable），Windows 需 MSVC Build Tools
- Node.js 18+ 与 npm
- Tauri 2 桌面端依赖 WebView2 Runtime（Windows 10/11 通常内置）

> Windows 若 `cargo` 不在 PATH：
> `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`

### 构建与测试

```powershell
cargo test --workspace
cargo check --workspace
```

### 桌面端开发

```powershell
cd apps\desktop
npm install
npm run dev          # 仅前端热更新，http://localhost:1420
npm run build        # tsc --noEmit && vite build
npm run tauri dev    # 启动完整桌面应用
npm run tauri build  # 生成安装包
```

### 独立 CLI

```powershell
cargo build -p apiforge-cli
$cli = ".\target\debug\apiforge.exe"
```

---

## CLI 用法

| 子命令 | 说明 |
|---|---|
| `parse <text>` | Smart Paste：cURL / fetch / Python / 原始报文 → RequestIR JSON |
| `codegen <request.json> --target <target>` | 从 RequestIR 生成代码（curl、python_requests、python_httpx、js_fetch、js_axios） |
| `import <spec> --out <collection.toml>` | 导入 OpenAPI / Swagger / Postman 集合并生成 TOML |
| `run <collection.toml> [--env DEV] [--concurrency 5] [--serial] [--stop-on-failure]` | 批量测试，断言失败返回退出码 1 |
| `bench <request.json> --vus 20 --duration 30 [--html report.html] [--md report.md] [--json report.json]` | 压测并导出报告 |
| `tcping <host:port> [--count 3]` | TCP 端口探测 |
| `ping <host> [--count 4]` | ICMP Ping（自动降级系统 ping） |
| `dns <domain> [--type A] [--server system]` | DNS 查询 |
| `tls <host:port>` | TLS 证书与 ALPN 探测 |
| `waterfall <url>` | HTTP 五阶段耗时瀑布 |
| `cors <url> --origin <origin>` | CORS 预检诊断 |
| `ip [address]` | 本机网卡与公网 IP |
| `subnet <cidr>` | CIDR 子网计算 |
| `ports [--filter <text>]` | 本机监听端口 |
| `webhook [--port 9000] [--status 200] [--body ...]` | 本地 Webhook Echo Server |

示例：

```powershell
# Smart Paste
& $cli parse "curl -X POST 'https://example.com/api' -H 'Content-Type: application/json' -d '{\"a\":1}'"

# 代码生成
& $cli codegen .\request.json --target python_requests

# 导入 OpenAPI
& $cli import .\openapi.json --out .\collections\Default.toml

# 批量测试 / 压测
& $cli run .\collections\Default.toml --env Dev --concurrency 5
& $cli bench .\request.json --vus 20 --duration 30 --html .\report.html
```

---

## 桌面端快捷键

| 快捷键 | 功能 |
|---|---|
| `Ctrl/Cmd + Enter` | 发送当前请求 |
| `Ctrl/Cmd + K` | 打开全局命令面板 |
| `Ctrl/Cmd + T` | 新建请求 |
| `Ctrl/Cmd + F` | 聚焦侧栏搜索 |
| `Ctrl/Cmd + Shift + V` | 智能粘贴并打开代码互转抽屉 |

---

## 本地数据与隐私

所有数据均保存在本机，无需账号：

- Windows：`%APPDATA%\com.apiforge.desktop`
- `collections/Default.toml`：集合与请求（纯文本，Git 友好）
- `environments.toml`：环境变量（敏感字段可标记掩码）
- `history.sqlite3`：响应历史索引（WAL 模式）
- `reports/*.json`：压测报告快照
- `ca/ca-cert.pem`、`ca/ca-key.pem`：本地 Root CA（首次启动生成）

开启抓包后系统代理会被接管；关闭抓包、正常退出或进程异常时都会自动还原，避免断网。

---

## 文档

- [构建与运行说明](docs/BUILD.md)
- [产品需求文档](docs/PRD.md)
- [扩展需求](docs/EXTENSIONS.md)

## 许可证

[MIT](LICENSE) © 2026 younggis
