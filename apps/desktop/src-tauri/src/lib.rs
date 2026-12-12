//! ApiForge 桌面端 IPC 层：所有 Commands 与实时 Events 的实现。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use apiforge_bench::{
    compare_reports, load_report_json, render_html, render_markdown, save_report_json, BenchConfig,
    BenchDiff, BenchReport, Benchmark, ReportListItem, TimeBucket,
};
use apiforge_core::{
    send_request as http_send, send_sse as http_sse, RequestIR, ResponseSnapshot, SseEvent,
};
use apiforge_importer::{import_spec, ImportedNode, ImportResult};
use apiforge_parser_codegen::{
    generate_code as codegen, parse_clipboard_text as sniff_parse, CodegenTarget,
};
use apiforge_proxy::{
    load_or_create_ca, trust_instructions, CapturedExchange, CaptureFilter, MapLocalRule,
    ProxyController, ProxyStatus,
};
use apiforge_runner::{RunConfig, RunSummary, Runner, TestItemResult};
use apiforge_storage::{
    collection_path, environment_path, history_path, load_collection, load_environments,
    save_collection, save_environments, Collection, Environment, EnvironmentFile, HistoryStore,
};
use serde::Serialize;
use tauri::{Emitter, Listener, Manager, State};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub const EVENT_RUNNER_ITEM: &str = "runner:item_finished";
pub const EVENT_RUNNER_DONE: &str = "runner:run_completed";
pub const EVENT_BENCH_TICK: &str = "bench:tick";
pub const EVENT_BENCH_DONE: &str = "bench:completed";
pub const EVENT_PROXY_CAPTURED: &str = "proxy:captured";
pub const EVENT_SSE_EVENT: &str = "sse:event";
pub const EVENT_MONITOR_TICK: &str = "netdiag:monitor_tick";
pub const EVENT_SCAN_PROGRESS: &str = "netdiag:scan_progress";
pub const EVENT_TRACE_HOP: &str = "netdiag:trace_hop";
pub const EVENT_WEBHOOK_RECEIVED: &str = "webhook:received";
pub const EVENT_TCP_MESSAGE: &str = "tcp_client:message";

/// SSE 请求启动结果：`is_stream=true` 时通过 `sse:event` 实时推送后续帧。
#[derive(Debug, Clone, Serialize)]
pub struct SseStart {
    pub stream_id: String,
    pub is_stream: bool,
    pub response: ResponseSnapshot,
}

#[derive(Debug, Clone, Serialize)]
struct SseEventPayload {
    stream_id: String,
    event: SseEvent,
}

/// 互斥锁容错：某个后台任务 panic 导致锁中毒时继续使用内部数据，
/// 而不是让整个页面（尤其是抓包页）每次访问都报错。
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceSnapshot {
    pub workspace: String,
    pub collection: Collection,
    pub environments: EnvironmentFile,
    pub recent_history: Vec<ResponseSnapshot>,
    pub reports: Vec<ReportListItem>,
    pub proxy: ProxyStatus,
}

pub struct AppState {
    pub workspace: PathBuf,
    collection: Mutex<Collection>,
    environments: Mutex<EnvironmentFile>,
    history: Mutex<HistoryStore>,
    runners: Mutex<HashMap<String, std::sync::Arc<Runner>>>,
    bench_handles: Mutex<HashMap<String, CancellationToken>>,
    reports: Arc<Mutex<Vec<BenchReport>>>,
    proxy: Mutex<Option<ProxyController>>,
    monitors: netdiag::MonitorRegistry,
    traces: Mutex<HashMap<String, netdiag::TraceHandle>>,
    webhook: Mutex<Option<netdiag::WebhookHandle>>,
    tcp_clients: netdiag::TcpClientRegistry,
    virtual_hosts: Mutex<Vec<netdiag::VirtualHostGroup>>,
}

impl AppState {
    fn open(workspace: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&workspace)?;
        let collection_file = collection_path(&workspace, "Default");
        let collection = if collection_file.exists() {
            load_collection(&collection_file)?
        } else {
            let collection = Collection::new("Default");
            save_collection(&collection_file, &collection)?;
            collection
        };
        let environments = load_environments(&environment_path(&workspace))?;
        let history = HistoryStore::open(&history_path(&workspace))?;

        let mut reports = Vec::new();
        let reports_dir = workspace.join("reports");
        if let Ok(entries) = std::fs::read_dir(&reports_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                    if let Ok(report) = load_report_json(&path) {
                        reports.push(report);
                    }
                }
            }
        }
        reports.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let virtual_hosts = Self::load_virtual_hosts(&workspace);

        Ok(Self {
            workspace,
            collection: Mutex::new(collection),
            environments: Mutex::new(environments),
            history: Mutex::new(history),
            runners: Mutex::new(HashMap::new()),
            bench_handles: Mutex::new(HashMap::new()),
            reports: Arc::new(Mutex::new(reports)),
            proxy: Mutex::new(None),
            monitors: netdiag::MonitorRegistry::new(),
            traces: Mutex::new(HashMap::new()),
            webhook: Mutex::new(None),
            tcp_clients: netdiag::TcpClientRegistry::new(),
            virtual_hosts: Mutex::new(virtual_hosts),
        })
    }

    fn virtual_hosts_path(workspace: &Path) -> PathBuf {
        workspace.join("virtual_hosts.json")
    }

    fn load_virtual_hosts(workspace: &Path) -> Vec<netdiag::VirtualHostGroup> {
        let path = Self::virtual_hosts_path(workspace);
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    fn active_virtual_hosts(&self) -> Vec<apiforge_core::VirtualHostRule> {
        lock(&self.virtual_hosts)
            .iter()
            .filter(|group| group.enabled)
            .flat_map(|group| {
                group.rules.iter().filter(|(_, _, enabled)| *enabled).map(|(domain, ip, _)| {
                    apiforge_core::VirtualHostRule::new(domain, ip)
                })
            })
            .collect()
    }

    fn env_map(&self, env_id: Option<&str>) -> HashMap<String, String> {
        let file = lock(&self.environments);
        let selected = env_id
            .and_then(|id| file.environments.iter().find(|env| env.id == id || env.name == id))
            .or_else(|| file.active());
        selected.map(|env| env.as_map(true)).unwrap_or_default()
    }

    fn save_collection_locked(&self) -> Result<(), String> {
        let collection = lock(&self.collection);
        save_collection(&collection_path(&self.workspace, "Default"), &collection)
            .map_err(|err| err.to_string())
    }

    fn proxy_status(&self) -> ProxyStatus {
        let guard = lock(&self.proxy);
        guard
            .as_ref()
            .map(|proxy| proxy.status())
            .unwrap_or(ProxyStatus { enabled: false, port: 8888, system_proxy_enabled: false, captured: 0 })
    }
}

#[tauri::command]
fn load_workspace(state: State<'_, AppState>) -> Result<WorkspaceSnapshot, String> {
    let collection = lock(&state.collection).clone();
    let environments = lock(&state.environments).clone();
    let recent_history = lock(&state.history).list(50).unwrap_or_default();
    let reports = lock(&state.reports).iter().map(ReportListItem::from).collect();
    Ok(WorkspaceSnapshot {
        workspace: state.workspace.to_string_lossy().into_owned(),
        collection,
        environments,
        recent_history,
        reports,
        proxy: state.proxy_status(),
    })
}

#[tauri::command]
async fn send_request(
    state: State<'_, AppState>,
    ir: RequestIR,
    env_id: Option<String>,
) -> Result<ResponseSnapshot, String> {
    let env = state.env_map(env_id.as_deref());
    let mut ir = ir;
    ir.options.virtual_hosts = state.active_virtual_hosts();
    let response = http_send(&ir, &env).await;
    if let Ok(history) = state.history.lock() {
        let _ = history.insert(&response);
    }
    Ok(response)
}

#[tauri::command]
async fn send_sse_request(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    ir: RequestIR,
    env_id: Option<String>,
) -> Result<SseStart, String> {
    let env = state.env_map(env_id.as_deref());
    let mut ir = ir;
    ir.options.virtual_hosts = state.active_virtual_hosts();
    let started = std::time::Instant::now();
    let mut stream = http_sse(&ir, &env).await.map_err(|err| err.to_string())?;
    let is_stream = stream.meta.content_type.to_ascii_lowercase().contains("text/event-stream");

    if !is_stream {
        // 普通响应：核心层以单个 `raw` 事件回传完整正文，原样保留，避免被裁剪。
        let mut body = String::new();
        while let Some(event) = stream.events.recv().await {
            if event.event.as_deref() == Some("raw") {
                body = event.data;
                break;
            }
            body.push_str(&event.data);
            body.push('\n');
        }
        let response = ResponseSnapshot::new(
            stream.meta,
            &ir,
            started.elapsed().as_millis() as u64,
            body,
        );
        if let Ok(history) = state.history.lock() {
            let _ = history.insert(&response);
        }
        return Ok(SseStart { stream_id: String::new(), is_stream: false, response });
    }

    // 真正的 SSE：立即返回元信息，后续事件逐帧通过 `sse:event` 推送。
    let stream_id = uuid::Uuid::new_v4().to_string();
    let response = ResponseSnapshot::new(stream.meta, &ir, 0, String::new());
    let id = stream_id.clone();
    tokio::spawn(async move {
        while let Some(event) = stream.events.recv().await {
            let _ = app.emit(EVENT_SSE_EVENT, SseEventPayload {
                stream_id: id.clone(),
                event,
            });
        }
    });
    Ok(SseStart { stream_id, is_stream: true, response })
}

#[tauri::command]
fn parse_clipboard_text(text: String) -> Result<RequestIR, String> {
    sniff_parse(&text).map_err(|err| err.to_string())
}

#[tauri::command]
fn generate_code(ir: RequestIR, target: CodegenTarget) -> Result<String, String> {
    codegen(&ir, target).map_err(|err| err.to_string())
}

#[tauri::command]
fn save_collection_item(
    state: State<'_, AppState>,
    ir: RequestIR,
    folder_id: String,
) -> Result<Collection, String> {
    {
        let mut collection = lock(&state.collection);
        collection.add_request(&ir, &folder_id).map_err(|err| err.to_string())?;
    }
    state.save_collection_locked()?;
    Ok(lock(&state.collection).clone())
}

#[tauri::command]
fn delete_collection_item(state: State<'_, AppState>, id: String) -> Result<Collection, String> {
    {
        let mut collection = lock(&state.collection);
        collection.remove_request(&id);
    }
    state.save_collection_locked()?;
    Ok(lock(&state.collection).clone())
}

#[tauri::command]
fn create_folder(state: State<'_, AppState>, name: String, parent_id: String) -> Result<Collection, String> {
    {
        let mut collection = lock(&state.collection);
        collection.add_folder(name, parent_id);
    }
    state.save_collection_locked()?;
    Ok(lock(&state.collection).clone())
}

#[tauri::command]
fn save_environment(state: State<'_, AppState>, env: Environment) -> Result<EnvironmentFile, String> {
    {
        let mut file = lock(&state.environments);
        if let Some(existing) = file.environments.iter_mut().find(|item| item.id == env.id) {
            *existing = env;
        } else {
            file.environments.push(env);
        }
        if file.active_id.is_empty() {
            file.active_id = file.environments.first().map(|e| e.id.clone()).unwrap_or_default();
        }
        save_environments(&environment_path(&state.workspace), &file).map_err(|e| e.to_string())?;
        Ok(file.clone())
    }
}

#[tauri::command]
fn set_active_environment(state: State<'_, AppState>, id: String) -> Result<EnvironmentFile, String> {
    let mut file = lock(&state.environments);
    file.active_id = id;
    save_environments(&environment_path(&state.workspace), &file).map_err(|e| e.to_string())?;
    Ok(file.clone())
}

#[tauri::command]
fn list_history(state: State<'_, AppState>, limit: usize) -> Result<Vec<ResponseSnapshot>, String> {
    lock(&state.history).list(limit).map_err(|err| err.to_string())
}

#[tauri::command]
fn import_external_spec(
    state: State<'_, AppState>,
    text: String,
    name: Option<String>,
) -> Result<ImportResult, String> {
    let result = import_spec(&text).map_err(|err| err.to_string())?;
    let mut collection = Collection::new(name.clone().unwrap_or_else(|| result.name.clone()));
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
    let file_name = name.unwrap_or_else(|| result.name.clone());
    save_collection(&collection_path(&state.workspace, &file_name), &collection)
        .map_err(|err| err.to_string())?;
    *lock(&state.collection) = collection;
    Ok(result)
}

#[tauri::command]
fn start_test_run(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    req_ids: Vec<String>,
    config: RunConfig,
) -> Result<String, String> {
    let requests: Vec<RequestIR> = {
        let collection = lock(&state.collection);
        req_ids.iter().filter_map(|id| collection.find(id)).collect()
    };
    let runner = std::sync::Arc::new(Runner::new(config));
    let run_id = runner.run_id.clone();
    lock(&state.runners).insert(run_id.clone(), runner.clone());

    let (tx, mut rx) = mpsc::channel::<TestItemResult>(64);
    let app_events = app.clone();
    tokio::spawn(async move {
        while let Some(item) = rx.recv().await {
            let _ = app_events.emit(EVENT_RUNNER_ITEM, item);
        }
    });

    let app_done = app.clone();
    tokio::spawn(async move {
        let summary: RunSummary = runner.run(requests, Some(tx)).await;
        let _ = app_done.emit(EVENT_RUNNER_DONE, summary);
    });
    Ok(run_id)
}

#[tauri::command]
fn cancel_test_run(state: State<'_, AppState>, run_id: String) -> Result<(), String> {
    if let Some(runner) = lock(&state.runners).get(&run_id) {
        runner.cancel();
    }
    Ok(())
}

#[tauri::command]
fn start_benchmark(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    ir: RequestIR,
    config: BenchConfig,
) -> Result<String, String> {
    let env = state.env_map(None);
    let mut ir = ir;
    ir.options.virtual_hosts = state.active_virtual_hosts();
    let benchmark = Benchmark::new(config, ir, env);
    let bench_id = benchmark.id.clone();
    lock(&state.bench_handles).insert(bench_id.clone(), benchmark.cancellation_token());

    let (tx, mut rx) = mpsc::channel::<TimeBucket>(256);
    let app_tick = app.clone();
    tokio::spawn(async move {
        while let Some(bucket) = rx.recv().await {
            let _ = app_tick.emit(EVENT_BENCH_TICK, bucket);
        }
    });

    let reports_dir = state.workspace.join("reports");
    let reports = state.reports.clone();
    tokio::spawn(async move {
        if let Ok(report) = benchmark.run(Some(tx)).await {
            // 自动归档：同一会话内即可被 list_bench_reports / export_bench_report 使用。
            {
                let mut list = lock(&reports);
                list.retain(|item| item.id != report.id);
                list.push(report.clone());
                list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
                while list.len() > 100 {
                    list.pop();
                }
            }
            let _ = save_report_json(&reports_dir.join(format!("{}.json", report.id)), &report);
            let _ = app.emit(EVENT_BENCH_DONE, &report);
        }
    });
    Ok(bench_id)
}

#[tauri::command]
fn stop_benchmark(state: State<'_, AppState>, bench_id: String) -> Result<(), String> {
    if let Some(token) = lock(&state.bench_handles).get(&bench_id) {
        token.cancel();
    }
    Ok(())
}

#[tauri::command]
fn list_bench_reports(state: State<'_, AppState>) -> Vec<ReportListItem> {
    lock(&state.reports).iter().map(ReportListItem::from).collect()
}

#[tauri::command]
fn export_bench_report(
    state: State<'_, AppState>,
    bench_id: String,
    format: String,
    path: String,
) -> Result<(), String> {
    let report = state
        .reports
        .lock()
        .unwrap()
        .iter()
        .find(|report| report.id == bench_id)
        .cloned()
        .ok_or_else(|| format!("report {bench_id} not found"))?;
    let content = match format.to_ascii_lowercase().as_str() {
        "html" => render_html(&report).map_err(|err| err.to_string())?,
        "md" | "markdown" => render_markdown(&report),
        "json" => serde_json::to_string_pretty(&report).map_err(|err| err.to_string())?,
        other => return Err(format!("unsupported report format: {other}")),
    };
    if let Some(parent) = Path::new(&path).parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    std::fs::write(&path, content).map_err(|err| err.to_string())
}

#[tauri::command]
fn compare_bench_reports(
    state: State<'_, AppState>,
    id_a: String,
    id_b: String,
) -> Result<BenchDiff, String> {
    let reports = lock(&state.reports);
    let a = reports.iter().find(|r| r.id == id_a).ok_or("report A not found")?;
    let b = reports.iter().find(|r| r.id == id_b).ok_or("report B not found")?;
    Ok(compare_reports(a, b))
}

#[tauri::command]
async fn toggle_proxy(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    enable: bool,
    port: u16,
) -> Result<ProxyStatus, String> {
    if !enable {
        let existing = lock(&state.proxy).take();
        if let Some(mut proxy) = existing {
            let _ = proxy.stop().await;
        }
        return Ok(state.proxy_status());
    }

    let (tx, mut rx) = mpsc::channel::<CapturedExchange>(256);
    let app_capture = app.clone();
    tokio::spawn(async move {
        while let Some(exchange) = rx.recv().await {
            let _ = app_capture.emit(EVENT_PROXY_CAPTURED, exchange);
        }
    });

    let ca_dir = state.workspace.join("ca");
    let controller = ProxyController::start(port, &ca_dir, true, Some(tx))
        .map_err(|err| format!("{}", err.context("failed to start proxy")))?;
    // 一键接管系统代理；退出 / Ctrl+C / panic 时由 proxy crate 的兜底钩子强制还原。
    let previous = lock(&state.proxy).replace(controller);
    if let Some(mut existing) = previous {
        let _ = existing.stop().await;
    }
    Ok(state.proxy_status())
}

#[tauri::command]
fn export_ca_cert(state: State<'_, AppState>, dest_path: String) -> Result<String, String> {
    let ca_dir = state.workspace.join("ca");
    let material = load_or_create_ca(&ca_dir).map_err(|err| err.to_string())?;
    apiforge_proxy::export_ca_cert(&material, Path::new(&dest_path)).map_err(|err| err.to_string())?;
    Ok(trust_instructions(&dest_path))
}

#[tauri::command]
fn list_captured(state: State<'_, AppState>, filter: CaptureFilter) -> Vec<CapturedExchange> {
    state
        .proxy
        .lock()
        .unwrap()
        .as_ref()
        .map(|proxy| proxy.store().list(&filter))
        .unwrap_or_default()
}

#[tauri::command]
fn clear_captured(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(proxy) = lock(&state.proxy).as_ref() {
        proxy.store().clear();
    }
    Ok(())
}

#[tauri::command]
fn add_map_local_rule(state: State<'_, AppState>, rule: MapLocalRule) -> Result<(), String> {
    if let Some(proxy) = lock(&state.proxy).as_ref() {
        proxy.store().add_rule(rule);
        Ok(())
    } else {
        Err("proxy is not running".to_owned())
    }
}

#[tauri::command]
fn list_map_local_rules(state: State<'_, AppState>) -> Vec<MapLocalRule> {
    state
        .proxy
        .lock()
        .unwrap()
        .as_ref()
        .map(|proxy| proxy.store().rules())
        .unwrap_or_default()
}

/// 供前端直接构造抓包记录（右键流转到调试器时无需再次请求）。
#[tauri::command]
fn captured_to_request(exchange: CapturedExchange) -> RequestIR {
    let mut ir = RequestIR::default();
    ir.name = exchange.url.clone();
    ir.method = exchange.method;
    ir.url = exchange.url;
    ir.headers = exchange.request_headers;
    if exchange.request_body.contains('{') || exchange.request_body.contains('[') {
        ir.body = apiforge_core::BodyIR::Json(exchange.request_body);
    } else if !exchange.request_body.is_empty() {
        ir.body = apiforge_core::BodyIR::Raw {
            content: exchange.request_body,
            content_type: "text/plain".to_owned(),
        };
    }
    ir
}

#[tauri::command]
fn reorder_requests(
    state: State<'_, AppState>,
    folder_id: String,
    ordered_ids: Vec<String>,
) -> Result<Collection, String> {
    {
        let mut collection = lock(&state.collection);
        let mut in_folder = Vec::new();
        let mut others = Vec::new();
        for item in collection.requests.drain(..) {
            if item.folder_id == folder_id {
                in_folder.push(item);
            } else {
                others.push(item);
            }
        }
        in_folder.sort_by_key(|item| {
            ordered_ids
                .iter()
                .position(|id| id == &item.id)
                .unwrap_or(usize::MAX)
        });
        others.extend(in_folder);
        collection.requests = others;
    }
    state.save_collection_locked()?;
    Ok(lock(&state.collection).clone())
}

#[tauri::command]
fn read_text_file(path: String) -> Result<String, String> {
    std::fs::read_to_string(&path).map_err(|err| format!("读取文件失败: {err}"))
}

#[tauri::command]
fn write_text_file(path: String, content: String) -> Result<(), String> {
    if let Some(parent) = Path::new(&path).parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("创建目录失败: {err}"))?;
    }
    std::fs::write(&path, content).map_err(|err| format!("写入文件失败: {err}"))
}

// -------------------- 网络诊断 Commands --------------------

#[tauri::command]
async fn netdiag_tcping(host: String, port: u16, count: usize) -> Vec<netdiag::TcpPingResult> {
    let mut results = Vec::new();
    for _ in 0..count.max(1) {
        results.push(netdiag::tcping(&host, port, 2000).await);
    }
    results
}

#[tauri::command]
fn netdiag_parse_targets(input: String) -> Vec<(String, u16)> {
    netdiag::parse_targets(&input, &[80, 443, 8080, 8443, 3306, 5432, 6379])
}

#[tauri::command]
async fn netdiag_batch_port_scan(
    targets: Vec<(String, u16)>,
    concurrency: usize,
) -> Vec<netdiag::TcpPingResult> {
    netdiag::batch_tcping(targets, concurrency.max(1), 1500, None).await
}

#[tauri::command]
async fn netdiag_cidr_scan(
    app: tauri::AppHandle,
    cidr: String,
    port: u16,
    concurrency: usize,
) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, mut rx) = mpsc::channel(128);
    let app_events = app.clone();
    tokio::spawn(async move {
        while let Some(result) = rx.recv().await {
            let _ = app_events.emit(EVENT_SCAN_PROGRESS, result);
        }
    });
    tokio::spawn(async move {
        let _ = netdiag::cidr_scan(
            &cidr, port, concurrency.max(1), 1200, 4096, tx, CancellationToken::new(),
        )
        .await;
    });
    Ok(id)
}

#[tauri::command]
async fn netdiag_start_monitor(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    host: String,
    port: u16,
    interval_ms: u64,
) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, mut rx) = mpsc::channel(128);
    let app_events = app.clone();
    tokio::spawn(async move {
        while let Some(result) = rx.recv().await {
            let _ = app_events.emit(EVENT_MONITOR_TICK, result);
        }
    });
    let handle = netdiag::start_monitor(host, port, 1500, interval_ms, tx);
    state.monitors.insert(id.clone(), handle).await;
    Ok(id)
}

#[tauri::command]
async fn netdiag_stop_task(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let removed = {
        let mut traces = lock(&state.traces);
        traces.remove(&id).is_some()
    };
    if removed {
        return Ok(true);
    }
    Ok(state.monitors.stop(&id).await)
}

#[tauri::command]
async fn netdiag_dns_lookup(
    domain: String,
    record_type: String,
    server: String,
) -> netdiag::DnsLookupResult {
    netdiag::dns_lookup(&domain, &record_type, &server).await
}

#[tauri::command]
async fn netdiag_tls_inspect(target: String) -> Result<netdiag::TlsCertReport, String> {
    netdiag::inspect_tls(&target, 6000).await.map_err(|err| err.to_string())
}

#[tauri::command]
async fn netdiag_http_waterfall(url: String) -> Result<netdiag::HttpTimingWaterfall, String> {
    netdiag::http_waterfall(&url, 15000).await.map_err(|err| err.to_string())
}

#[tauri::command]
async fn netdiag_cors_check(
    url: String,
    origin: String,
    method: String,
    headers: Vec<String>,
) -> Result<netdiag::CorsDiagnoseReport, String> {
    netdiag::cors_check(&url, &origin, &method, &headers, 6000)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn netdiag_ip_info() -> netdiag::IpInfoReport {
    netdiag::ip_info(5000).await
}

#[tauri::command]
fn netdiag_subnet_calc(cidr: String) -> Result<netdiag::SubnetInfo, String> {
    netdiag::subnet_calc(&cidr).map_err(|err| err.to_string())
}

#[tauri::command]
fn netdiag_local_ports(filter: String) -> Result<Vec<netdiag::LocalPort>, String> {
    netdiag::list_local_ports(&filter).map_err(|err| err.to_string())
}

#[tauri::command]
async fn netdiag_udp_probe(
    target: String,
    payload: String,
    is_hex: bool,
    timeout_ms: u64,
) -> Result<netdiag::UdpProbeResult, String> {
    netdiag::udp_probe(&target, &payload, is_hex, timeout_ms)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn netdiag_traceroute(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    host: String,
) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut handle = netdiag::start_traceroute(&host, 30).map_err(|err| err.to_string())?;
    let mut rx = handle
        .take_rx()
        .ok_or_else(|| "trace stream already consumed".to_owned())?;
    let app_events = app.clone();
    tokio::spawn(async move {
        while let Some(hop) = rx.recv().await {
            let _ = app_events.emit(EVENT_TRACE_HOP, hop);
        }
    });
    lock(&state.traces).insert(id.clone(), handle);
    Ok(id)
}

#[tauri::command]
async fn netdiag_quick_diagnose(url: String) -> Result<netdiag::QuickDiagnoseReport, String> {
    netdiag::quick_diagnose(&url, 2500).await.map_err(|err| err.to_string())
}

// -------------------- Webhook / TCP / Virtual Hosts --------------------

#[tauri::command]
async fn webhook_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    port: u16,
    status: u16,
    body: String,
) -> Result<netdiag::WebhookStatus, String> {
    {
        let previous = lock(&state.webhook).take();
        if let Some(mut server) = previous {
            let _ = server.stop().await;
        }
    }
    let mut server = netdiag::start_webhook(port, status, body)
        .await
        .map_err(|err| err.to_string())?;
    let mut events = server.events.take().unwrap();
    let app_events = app.clone();
    tokio::spawn(async move {
        while let Some(record) = events.recv().await {
            let _ = app_events.emit(EVENT_WEBHOOK_RECEIVED, record);
        }
    });
    let status_snapshot = server.status();
    *lock(&state.webhook) = Some(server);
    Ok(status_snapshot)
}

#[tauri::command]
async fn webhook_stop(state: State<'_, AppState>) -> Result<netdiag::WebhookStatus, String> {
    let previous = lock(&state.webhook).take();
    let status = if let Some(mut server) = previous {
        let _ = server.stop().await;
        server.status()
    } else {
        netdiag::WebhookStatus {
            running: false,
            port: 9000,
            status_code: 200,
            body: String::new(),
            records: Vec::new(),
        }
    };
    Ok(status)
}

#[tauri::command]
fn webhook_status(state: State<'_, AppState>) -> netdiag::WebhookStatus {
    lock(&state.webhook)
        .as_ref()
        .map(|server| server.status())
        .unwrap_or(netdiag::WebhookStatus {
            running: false,
            port: 9000,
            status_code: 200,
            body: String::new(),
            records: Vec::new(),
        })
}

#[tauri::command]
fn webhook_clear(state: State<'_, AppState>) {
    if let Some(server) = lock(&state.webhook).as_ref() {
        server.clear();
    }
}

#[tauri::command]
async fn tcp_client_connect(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    host: String,
    port: u16,
) -> Result<String, String> {
    let mut connection = netdiag::TcpConnection::connect(&host, port, 5000)
        .await
        .map_err(|err| err.to_string())?;
    let id = connection.id.clone();
    if let Some(mut messages) = connection.take_messages() {
        let app_events = app.clone();
        let stream_id = id.clone();
        tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                let _ = app_events.emit(EVENT_TCP_MESSAGE, (stream_id.clone(), message));
            }
        });
    }
    state.tcp_clients.insert(connection).await;
    Ok(id)
}

#[tauri::command]
async fn tcp_client_send(
    state: State<'_, AppState>,
    id: String,
    payload: String,
    is_hex: bool,
) -> Result<usize, String> {
    state.tcp_clients.send(&id, &payload, is_hex).await.map_err(|err| err.to_string())
}

#[tauri::command]
async fn tcp_client_disconnect(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    Ok(state.tcp_clients.disconnect(&id).await)
}

#[tauri::command]
fn save_virtual_hosts(
    state: State<'_, AppState>,
    groups: Vec<netdiag::VirtualHostGroup>,
) -> Result<Vec<netdiag::VirtualHostGroup>, String> {
    let path = AppState::virtual_hosts_path(&state.workspace);
    let text = serde_json::to_string_pretty(&groups).map_err(|err| err.to_string())?;
    std::fs::write(&path, text).map_err(|err| err.to_string())?;
    *lock(&state.virtual_hosts) = groups.clone();
    Ok(groups)
}

#[tauri::command]
fn load_virtual_hosts(state: State<'_, AppState>) -> Vec<netdiag::VirtualHostGroup> {
    lock(&state.virtual_hosts).clone()
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let workspace = app.path().app_data_dir()?;
            apiforge_proxy::install_safety_hooks();
            // 显式设置窗口图标，确保标题栏与任务栏使用同一套应用图标。
            if let Some(window) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon().cloned() {
                    let _ = window.set_icon(icon);
                }
            }
            app.manage(AppState::open(workspace).map_err(|err| err.to_string())?);

            // 应用退出时停止 Webhook、监测任务、Traceroute 与 TCP 连接。
            let handle = app.handle().clone();
            app.listen("tauri://destroyed", move |_| {
                let state = handle.state::<AppState>();
                let webhook = lock(&state.webhook).take();
                let monitors = state.monitors.clone();
                let traces: Vec<netdiag::TraceHandle> =
                    lock(&state.traces).drain().map(|(_, handle)| handle).collect();
                let tcp = state.tcp_clients.clone();
                tokio::spawn(async move {
                    if let Some(mut server) = webhook {
                        let _ = server.stop().await;
                    }
                    monitors.stop_all().await;
                    drop(traces);
                    tcp.disconnect_all().await;
                });
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_workspace,
            send_request,
            send_sse_request,
            parse_clipboard_text,
            generate_code,
            save_collection_item,
            delete_collection_item,
            create_folder,
            save_environment,
            set_active_environment,
            list_history,
            import_external_spec,
            start_test_run,
            cancel_test_run,
            start_benchmark,
            stop_benchmark,
            list_bench_reports,
            export_bench_report,
            compare_bench_reports,
            toggle_proxy,
            export_ca_cert,
            list_captured,
            clear_captured,
            add_map_local_rule,
            list_map_local_rules,
            captured_to_request,
            reorder_requests,
            read_text_file,
            write_text_file,
            netdiag_tcping,
            netdiag_parse_targets,
            netdiag_batch_port_scan,
            netdiag_cidr_scan,
            netdiag_start_monitor,
            netdiag_stop_task,
            netdiag_dns_lookup,
            netdiag_tls_inspect,
            netdiag_http_waterfall,
            netdiag_cors_check,
            netdiag_ip_info,
            netdiag_subnet_calc,
            netdiag_local_ports,
            netdiag_udp_probe,
            netdiag_traceroute,
            netdiag_quick_diagnose,
            webhook_start,
            webhook_stop,
            webhook_status,
            webhook_clear,
            tcp_client_connect,
            tcp_client_send,
            tcp_client_disconnect,
            save_virtual_hosts,
            load_virtual_hosts,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ApiForge");
}
