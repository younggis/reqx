//! ApiForge 独立 CLI：CI/CD 中跑批量测试与压测。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use apiforge_bench::{
    render_html, render_markdown, run_benchmark, save_report_json, BenchConfig, BenchMode, TimeBucket,
};
use apiforge_core::RequestIR;
use apiforge_importer::{import_spec, ImportedNode, ImportResult};
use apiforge_parser_codegen::{generate_code, parse_clipboard_text, CodegenTarget};
use apiforge_runner::{RunConfig, RunMode, RunSummary, Runner};
use apiforge_storage::{
    environment_path, load_collection, load_environments, save_collection, Collection,
};
use clap::{Parser, Subcommand};

const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const CYAN: &str = "\x1b[36m";
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

#[derive(Debug, Parser)]
#[command(name = "apiforge", version, about = "Local-first API debug / test / benchmark tool")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// 执行批量测试
    Run {
        collection: PathBuf,
        #[arg(long)]
        env: Option<String>,
        #[arg(long, default_value_t = 5)]
        concurrency: usize,
        #[arg(long)]
        serial: bool,
        #[arg(long)]
        stop_on_failure: bool,
    },
    /// 执行压测
    Bench {
        request: PathBuf,
        #[arg(long, default_value_t = 10)]
        vus: usize,
        #[arg(long)]
        duration: Option<u64>,
        #[arg(long)]
        total: Option<u64>,
        #[arg(long)]
        env: Option<PathBuf>,
        #[arg(long)]
        html: Option<PathBuf>,
        #[arg(long)]
        md: Option<PathBuf>,
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Smart Paste：把 cURL / fetch / Python / 原始报文解析为 RequestIR
    Parse { text: String },
    /// 从 RequestIR JSON 生成代码片段
    Codegen {
        request: PathBuf,
        #[arg(long, default_value = "curl")]
        target: String,
    },
    /// 导入 OpenAPI / Swagger / Postman 规范并生成本地集合文件
    Import {
        spec: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// TCP 端口探测
    Tcping {
        target: String,
        #[arg(long, default_value_t = 3)]
        count: usize,
    },
    /// ICMP Ping（自动降级系统 ping）
    Ping {
        host: String,
        #[arg(long, default_value_t = 4)]
        count: usize,
    },
    /// DNS 查询
    Dns {
        domain: String,
        #[arg(long = "type", default_value = "A")]
        record_type: String,
        #[arg(long, default_value = "system")]
        server: String,
    },
    /// TLS 证书与 ALPN 探测
    Tls {
        target: String,
    },
    /// HTTP 五阶段耗时瀑布
    Waterfall {
        url: String,
    },
    /// CORS 预检诊断
    Cors {
        url: String,
        #[arg(long)]
        origin: String,
        #[arg(long, default_value = "GET")]
        method: String,
        #[arg(long)]
        header: Vec<String>,
    },
    /// 本机网卡与公网 IP
    Ip {
        address: Option<String>,
    },
    /// CIDR 子网计算
    Subnet {
        cidr: String,
    },
    /// 本机监听端口
    Ports {
        #[arg(long)]
        filter: Option<String>,
    },
    /// 本地 Webhook Echo Server
    Webhook {
        #[arg(long, default_value_t = 9000)]
        port: u16,
        #[arg(long, default_value_t = 200)]
        status: u16,
        #[arg(long, default_value = "{\"code\":\"SUCCESS\"}")]
        body: String,
    },
}

fn load_request_file(path: &Path) -> Result<RequestIR> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read request file: {}", path.display()))?;
    serde_json::from_str(&text).context("request file must contain a RequestIR JSON object")
}

fn workspace_of(collection: &Path) -> &Path {
    let parent = collection.parent().unwrap_or_else(|| Path::new("."));
    if parent.file_name().map(|n| n == "collections").unwrap_or(false) {
        parent.parent().unwrap_or(parent)
    } else {
        parent
    }
}

fn env_for(workspace: &Path, name: Option<&str>) -> Result<HashMap<String, String>> {
    let file = load_environments(&environment_path(workspace))?;
    let selected = if let Some(name) = name {
        file.environments
            .iter()
            .find(|env| env.name == name || env.id == name)
            .ok_or_else(|| anyhow!("environment '{name}' not found"))?
    } else {
        file.active().ok_or_else(|| anyhow!("no active environment configured"))?
    };
    Ok(selected.as_map(true))
}

fn format_summary(summary: &RunSummary) -> String {
    let mut out = String::new();
    out.push_str(&format!("\n{GREEN}PASS{RESET}: {}  {RED}FAIL{RESET}: {}  {DIM}SKIP{RESET}: {}  TOTAL: {}  RATE: {:.1}%\n",
        summary.passed, summary.failed, summary.skipped, summary.total, summary.pass_rate * 100.0));
    out.push_str(&format!("{DIM}Duration: {}ms  Run ID: {}{RESET}\n", summary.duration_ms, summary.run_id));
    for item in &summary.results {
        let mark = if item.skipped {
            format!("{DIM}SKIP{RESET}")
        } else if item.passed {
            format!("{GREEN}PASS{RESET}")
        } else {
            format!("{RED}FAIL{RESET}")
        };
        let assertions = if item.assertions.is_empty() {
            "-".to_owned()
        } else {
            format!("{}/{}", item.assertions.iter().filter(|a| a.passed).count(), item.assertions.len())
        };
        out.push_str(&format!(
            "  [{mark}] {:<32} {:<4} {:>6}ms  assertions={:<5} {}\n",
            item.name, item.status, item.duration_ms, assertions,
            item.error.clone().unwrap_or_default()
        ));
    }
    out
}

fn print_tick(bucket: &TimeBucket) {
    println!(
        "  {DIM}t={}s{RESET}  req={}  ok={}  err={}  avg={}μs  p95={}μs",
        bucket.second, bucket.requests, bucket.success, bucket.errors, bucket.avg_us, bucket.p95_us
    );
}

fn collection_from_import(result: &ImportResult) -> Collection {
    let mut collection = Collection::new(&result.name);
    fn add_nodes(collection: &mut Collection, nodes: &[ImportedNode], parent: &str) {
        for node in nodes {
            match node {
                ImportedNode::Folder { name, children } => {
                    let folder = collection.add_folder(name, parent);
                    add_nodes(collection, children, &folder.id);
                }
                ImportedNode::Request { ir, .. } => {
                    let _ = collection.add_request(ir, parent);
                }
            }
        }
    }
    add_nodes(&mut collection, &result.roots, "");
    collection
}

async fn run_command(cli: Cli) -> Result<i32> {
    match cli.command {
        Command::Run { collection, env, concurrency, serial, stop_on_failure } => {
            let loaded = load_collection(&collection)?;
            let workspace = workspace_of(&collection);
            let env_map = env_for(workspace, env.as_deref()).unwrap_or_else(|_| HashMap::new());
            let requests: Vec<RequestIR> = loaded
                .requests
                .iter()
                .filter_map(|item| item.to_request().ok())
                .collect();
            if requests.is_empty() {
                return Err(anyhow!("collection has no requests"));
            }
            let config = RunConfig {
                mode: if serial {
                    RunMode::Serial
                } else {
                    RunMode::Parallel { concurrency: concurrency.max(1) }
                },
                stop_on_failure,
                env: env_map,
            };
            println!("{CYAN}ApiForge Runner{RESET} · {} requests · {:?}", requests.len(), config.mode);
            let runner = Runner::new(config);
            let summary = runner.run(requests, None).await;
            print!("{}", format_summary(&summary));
            Ok(if summary.failed > 0 { 1 } else { 0 })
        }
        Command::Bench { request, vus, duration, total, env, html, md, json } => {
            let ir = load_request_file(&request)?;
            let env_map = if let Some(path) = env {
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("failed to read env file: {}", path.display()))?;
                let file: apiforge_storage::EnvironmentFile = toml::from_str(&text)
                    .context("failed to parse environment TOML")?;
                file.active_map(true)
            } else {
                HashMap::new()
            };
            let mode = if let Some(count) = total {
                BenchMode::TotalRequests { count }
            } else {
                BenchMode::Duration { seconds: duration.unwrap_or(10) }
            };
            let config = BenchConfig { vus: vus.max(1), mode, assertions_enabled: !ir.assertions.is_empty() };
            let (tx, mut rx) = tokio::sync::mpsc::channel::<TimeBucket>(256);
            let printer = tokio::spawn(async move {
                while let Some(bucket) = rx.recv().await {
                    print_tick(&bucket);
                }
            });
            let report = run_benchmark(config, ir, env_map, Some(tx)).await?;
            drop(printer);

            println!("\n{CYAN}ApiForge Benchmark{RESET} · {} requests in {:.2}s", report.total_requests, report.duration_secs);
            println!("  QPS={:.2}  Success={}  Errors={}", report.qps, report.success, report.errors);
            println!("  Min={}μs Avg={}μs P50={}μs P90={}μs P95={}μs P99={}μs Max={}μs",
                report.min_us, report.avg_us, report.p50_us, report.p90_us, report.p95_us, report.p99_us, report.max_us);
            if let Some(path) = html {
                std::fs::write(&path, render_html(&report)?)
                    .with_context(|| format!("failed to write HTML report: {}", path.display()))?;
                println!("  HTML report: {}", path.display());
            }
            if let Some(path) = md {
                std::fs::write(&path, render_markdown(&report))
                    .with_context(|| format!("failed to write Markdown report: {}", path.display()))?;
                println!("  Markdown report: {}", path.display());
            }
            if let Some(path) = json {
                save_report_json(&path, &report)?;
                println!("  JSON snapshot: {}", path.display());
            }
            Ok(0)
        }
        Command::Parse { text } => {
            let input = if Path::new(&text).is_file() {
                std::fs::read_to_string(&text)?
            } else {
                text
            };
            let ir = parse_clipboard_text(&input)?;
            println!("{}", serde_json::to_string_pretty(&ir)?);
            Ok(0)
        }
        Command::Codegen { request, target } => {
            let ir = load_request_file(&request)?;
            let target: CodegenTarget = target.parse().map_err(anyhow::Error::msg)?;
            println!("{}", generate_code(&ir, target)?);
            Ok(0)
        }
        Command::Import { spec, out } => {
            let text = std::fs::read_to_string(&spec)
                .with_context(|| format!("failed to read spec: {}", spec.display()))?;
            let result = import_spec(&text)?;
            let collection = collection_from_import(&result);
            save_collection(&out, &collection)?;
            println!("{GREEN}Imported{RESET} {} requests from {}", result.request_count(), spec.display());
            println!("  Collection: {}", out.display());
            Ok(0)
        }
        Command::Tcping { target, count } => {
            let mut reachable = 0usize;
            for _ in 0..count.max(1) {
                let (host, port) = if let Some((host, port)) = target.rsplit_once(':') {
                    (host.to_owned(), port.parse::<u16>().unwrap_or(80))
                } else {
                    (target.clone(), 80)
                };
                let result = netdiag::tcping(&host, port, 2000).await;
                if result.reachable {
                    reachable += 1;
                }
                println!("{}:{} {} {}", host, port,
                    if result.reachable { format!("{GREEN}OPEN{RESET}") } else { format!("{RED}CLOSED{RESET}") },
                    result.latency_ms.map(|ms| format!("{ms:.2}ms")).unwrap_or_else(|| result.error.unwrap_or_default()));
            }
            println!("reachable {reachable}/{count}");
            Ok(if reachable > 0 { 0 } else { 1 })
        }
        Command::Ping { host, count } => {
            let result = netdiag::run_ping(&host, count, 1000).await;
            println!("{host}: sent={} received={} loss={:.1}% min={:?} avg={:?} max={:?} jitter={:?} method={}",
                result.sent, result.received, result.loss_percent, result.min_ms, result.avg_ms,
                result.max_ms, result.jitter_ms, result.method);
            if let Some(error) = result.error { println!("  note: {error}"); }
            Ok(if result.received > 0 { 0 } else { 1 })
        }
        Command::Dns { domain, record_type, server } => {
            let result = netdiag::dns_lookup(&domain, &record_type, &server).await;
            println!("{} {} @ {} ({}ms)", domain, record_type, server, result.latency_ms);
            if let Some(error) = result.error {
                println!("{RED}{error}{RESET}");
                return Ok(1);
            }
            for value in result.values {
                println!("  {value}");
            }
            Ok(0)
        }
        Command::Tls { target } => {
            let report = netdiag::inspect_tls(&target, 5000).await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(0)
        }
        Command::Waterfall { url } => {
            let report = netdiag::http_waterfall(&url, 15000).await?;
            println!("HTTP {} · total {:.1}ms", report.status_code, report.total_ms);
            println!("  DNS    {:>8.1} ms  {}\n  TCP    {:>8.1} ms\n  TLS    {:>8}\n  TTFB   {:>8.1} ms\n  Transfer {:>6.1} ms",
                report.dns_ms, report.resolved_ip, report.tcp_ms,
                report.tls_ms.map(|ms| format!("{ms:>8.1} ms")).unwrap_or_else(|| "       -".to_owned()),
                report.ttfb_ms, report.transfer_ms);
            Ok(0)
        }
        Command::Cors { url, origin, method, header } => {
            let report = netdiag::cors_check(&url, &origin, &method, &header, 5000).await?;
            println!("{}", if report.allowed { format!("{GREEN}CORS ALLOWED{RESET}") } else { format!("{RED}CORS BLOCKED{RESET}") });
            for issue in report.issues { println!("  - {issue}"); }
            Ok(if report.allowed { 0 } else { 1 })
        }
        Command::Ip { address } => {
            if let Some(ip) = address {
                println!("{}: {}", ip, netdiag::ip_location(&ip).unwrap_or_else(|| "未知".to_owned()));
            } else {
                let report = netdiag::ip_info(5000).await;
                println!("{}", serde_json::to_string_pretty(&report)?);
            }
            Ok(0)
        }
        Command::Subnet { cidr } => {
            let report = netdiag::subnet_calc(&cidr)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(0)
        }
        Command::Ports { filter } => {
            let ports = netdiag::list_local_ports(filter.as_deref().unwrap_or(""))?;
            for port in ports {
                println!("{:<4} {:<40} {:<6} {:<12} {}", port.protocol, port.address, port.port, port.state, port.process);
            }
            Ok(0)
        }
        Command::Webhook { port, status, body } => {
            let mut server = netdiag::start_webhook(port, status, body).await?;
            println!("{GREEN}Webhook listening{RESET} http://127.0.0.1:{port} (Ctrl+C to stop)");
            tokio::signal::ctrl_c().await?;
            server.stop().await?;
            let records = server.records();
            println!("received {} requests", records.len());
            for record in records {
                println!("{} {} {} {}", record.method, record.path, record.query, record.body);
            }
            Ok(0)
        }
    }
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    match run_command(cli).await {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("{RED}error:{RESET} {err:#}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiforge_runner::{RunSummary, TestItemResult};

    fn summary(passed: usize, failed: usize, skipped: usize) -> RunSummary {
        RunSummary {
            run_id: "test-run".into(),
            total: passed + failed + skipped,
            passed,
            failed,
            skipped,
            duration_ms: 100,
            pass_rate: passed as f64 / (passed + failed + skipped) as f64,
            results: Vec::<TestItemResult>::new(),
        }
    }

    #[test]
    fn summary_table_contains_counts() {
        let text = format_summary(&summary(3, 1, 2));
        assert!(text.contains("PASS"));
        assert!(text.contains("FAIL"));
        assert!(text.contains("RATE: 50.0%"));
    }

    #[test]
    fn loads_request_file() {
        let dir = std::env::temp_dir().join(format!("apiforge-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("request.json");
        let ir = RequestIR::default();
        std::fs::write(&path, serde_json::to_string(&ir).unwrap()).unwrap();
        let loaded = load_request_file(&path).unwrap();
        assert_eq!(loaded.id, ir.id);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn builds_collection_from_import_tree() {
        let result = ImportResult {
            name: "Imported".into(),
            format: "test".into(),
            roots: vec![
                ImportedNode::Folder {
                    name: "Folder".into(),
                    children: vec![ImportedNode::Request {
                        name: "Req".into(),
                        ir: RequestIR::default(),
                    }],
                },
                ImportedNode::Request { name: "Root".into(), ir: RequestIR::default() },
            ],
        };
        let collection = collection_from_import(&result);
        assert_eq!(collection.name, "Imported");
        assert_eq!(collection.folders.len(), 1);
        assert_eq!(collection.requests.len(), 2);
        assert_eq!(collection.requests[0].folder_id, collection.folders[0].id);
    }

    #[test]
    fn workspace_of_handles_collections_dir() {
        let path = Path::new("workspace/collections/api.toml");
        assert_eq!(workspace_of(path), Path::new("workspace"));
    }
}
