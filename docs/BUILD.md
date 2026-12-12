# ApiForge 构建与运行说明

## 环境要求

- Rust 1.90+（本仓库在 1.100 / stable 上验证），Windows 需 MSVC Build Tools
- Node.js 18+ 与 npm
- Tauri 2.0 桌面端依赖 WebView2 Runtime（Windows 10/11 通常已内置）
- 仓库根目录的 `Cargo.toml` 对 build script 启用了 `opt-level = 1`，用于规避部分宿主杀软对默认产物的误报删除

## 后端测试与检查

在仓库根目录执行：

> Windows 若 `cargo` 不在 PATH，先执行：
> `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`
> （Tauri CLI 启动开发/构建时同样需要能找到 `cargo`）。

## 端到端冒烟测试

`tests/mock_api/server.py` 提供一个仅依赖 Python 标准库的本地测试服务
（健康检查、用户列表、Header 回显、500、延迟、XML、SSE 等接口），
`scripts/smoke-test.ps1` 会自动启动它并覆盖 CLI 全链路：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\smoke-test.ps1
```

覆盖内容：Smart Paste（cURL）、代码生成（Python / JS）、OpenAPI 导入、
批量 Runner（并发、失败断言退出码）、压测与 HTML/MD/JSON 报告导出、
断言失败归因与状态码分布。全部断言输出 `PASS`，最终打印
`ALL SMOKE TESTS PASSED`。

```powershell
cargo test --workspace
cargo check --workspace
```

## 独立 CLI

```powershell
cargo build -p apiforge-cli
$cli = ".\target\debug\apiforge.exe"

# Smart Paste：cURL / fetch / axios / requests / 原始 HTTP / URL → RequestIR JSON
& $cli parse "curl -X POST 'https://example.com/api' -H 'Content-Type: application/json' -d '{\"a\":1}'"

# 从 RequestIR JSON 生成代码
& $cli codegen .\request.json --target python_requests

# 导入 OpenAPI / Swagger / Postman，生成 TOML 集合
& $cli import .\openapi.json --out .\collections\Default.toml

# 批量测试（失败断言返回退出码 1）
& $cli run .\collections\Default.toml --env Dev --concurrency 5
& $cli run .\collections\Default.toml --serial --stop-on-failure

# 压测并导出单文件 HTML / Markdown / JSON 报告
& $cli bench .\request.json --vus 20 --duration 30 --html .\report.html --md .\report.md --json .\report.json
& $cli bench .\request.json --vus 50 --total 10000
```

## 桌面端（Tauri 2.0 + React 18）

```powershell
cd apps\desktop
npm install
npm run dev              # 仅前端热更新（http://localhost:1420）
npm run build            # tsc --noEmit && vite build，输出到 dist/
npm run tauri dev        # 启动桌面应用（Rust 后端 + 前端）
npm run tauri build      # 生成安装包
```

注意：`npm run tauri dev/build` 需要 `@tauri-apps/cli`；若未全局安装，可执行
`npm install -D @tauri-apps/cli` 后使用 `npx tauri dev`。

桌面端功能入口：

- 左侧活动栏切换「调试 / 批量测试 / 性能压测 / 网络抓包 / 环境与设置」
- 调试页：`Ctrl+Enter` 发送请求，`Ctrl+Shift+V` 智能粘贴并打开代码互转抽屉
- 调试页「代码片段」：cURL / Python(requests, httpx) / JS(fetch, axios) 双向转换
- 调试页「发送到压测」：将当前接口一键送入压测面板
- 压测页：实时 QPS/错误率/平均/P95/P99 曲线、历史报告对比与 HTML/MD/JSON 导出
- 抓包页：一键开关 MITM 代理、API 过滤、右键流转（调试器/集合/复制代码/Map Local）

## HTTPS 抓包与信任 CA 证书

1. 在「网络抓包」页点击「开启抓包」，代理默认监听 `127.0.0.1:8888` 并接管系统代理。
2. 点击「导出 CA 证书」保存到本地（如 `apiforge-ca.pem`）。
3. 将导出的根证书加入系统信任：
   - **Windows**：双击 `.pem` →「安装证书」→「本地计算机」→「受信任的根证书颁发机构」。
   - **macOS**：
     ```bash
     sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain apiforge-ca.pem
     ```
   - **Linux**：
     ```bash
     sudo cp apiforge-ca.pem /usr/local/share/ca-certificates/apiforge.crt
     sudo update-ca-certificates
     ```
4. 浏览器/客户端信任该 CA 后即可解密 HTTPS。关闭抓包、正常退出、`Ctrl+C` 或进程 panic 时，系统代理配置会自动还原，避免断网。

## 本地数据目录

桌面端数据位于 Tauri `app_data_dir`（Windows 通常为
`%APPDATA%\com.apiforge.desktop`），包含：

- `collections/Default.toml`：集合与 RequestIR（纯文本，Git 友好）
- `environments.toml`：环境变量（敏感字段可标记掩码）
- `history.sqlite3`：响应历史索引（WAL 模式）
- `reports/*.json`：压测报告快照
- `ca/ca-cert.pem` 与 `ca/ca-key.pem`：本地 Root CA，首次启动生成并持久化
