//! 批量测试引擎：JSONPath 断言、串行变量链、并发调度与实时取消。

pub mod assertion;
pub mod extractor;

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use apiforge_core::{send_request, render_request, RequestIR, ResponseSnapshot};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub use assertion::{evaluate, evaluate_all, AssertionOutcome};
pub use extractor::{extract_all, extract_for_request};

fn default_concurrency() -> usize {
    5
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunMode {
    Parallel {
        #[serde(default = "default_concurrency")]
        concurrency: usize,
    },
    Serial,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunConfig {
    #[serde(default = "RunMode::default")]
    pub mode: RunMode,
    #[serde(default)]
    pub stop_on_failure: bool,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            mode: RunMode::default(),
            stop_on_failure: false,
            env: HashMap::new(),
        }
    }
}

impl Default for RunMode {
    fn default() -> Self {
        Self::Parallel { concurrency: default_concurrency() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestItemResult {
    pub id: String,
    pub run_id: String,
    pub request_id: String,
    pub name: String,
    pub status: u16,
    pub duration_ms: u64,
    pub passed: bool,
    pub skipped: bool,
    pub assertions: Vec<AssertionOutcome>,
    pub extracted: HashMap<String, String>,
    pub response: ResponseSnapshot,
    /// 实际发送的请求（已渲染变量），用于失败快照回放。
    #[serde(default)]
    pub request: RequestIR,
    pub error: Option<String>,
    pub finished_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSummary {
    pub run_id: String,
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub duration_ms: u64,
    pub pass_rate: f64,
    pub results: Vec<TestItemResult>,
}

fn skipped_result(run_id: &str, request: &RequestIR, reason: &str) -> TestItemResult {
    let response = ResponseSnapshot::failed(request, 0, reason);
    TestItemResult {
        id: Uuid::new_v4().to_string(),
        run_id: run_id.to_owned(),
        request_id: request.id.clone(),
        name: request.name.clone(),
        status: 0,
        duration_ms: 0,
        passed: false,
        skipped: true,
        assertions: Vec::new(),
        extracted: HashMap::new(),
        response,
        request: request.clone(),
        error: Some(reason.to_owned()),
        finished_at: Utc::now().to_rfc3339(),
    }
}

fn build_result(
    run_id: &str,
    request: &RequestIR,
    encoded: &RequestIR,
    response: ResponseSnapshot,
    assertions: Vec<AssertionOutcome>,
    extracted: HashMap<String, String>,
) -> TestItemResult {
    let passed = response.error.is_none() && assertions.iter().all(|item| item.passed);
    let error = response.error.clone();
    TestItemResult {
        id: Uuid::new_v4().to_string(),
        run_id: run_id.to_owned(),
        request_id: request.id.clone(),
        name: request.name.clone(),
        status: response.status,
        duration_ms: response.duration_ms,
        passed,
        skipped: false,
        assertions,
        extracted,
        response,
        request: encoded.clone(),
        error,
        finished_at: Utc::now().to_rfc3339(),
    }
}

pub struct Runner {
    pub run_id: String,
    config: RunConfig,
    cancel: CancellationToken,
}

impl Runner {
    pub fn new(config: RunConfig) -> Self {
        Self {
            run_id: Uuid::new_v4().to_string(),
            config,
            cancel: CancellationToken::new(),
        }
    }

    pub fn with_id(config: RunConfig, run_id: impl Into<String>) -> Self {
        Self {
            run_id: run_id.into(),
            config,
            cancel: CancellationToken::new(),
        }
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// 执行测试；每完成一条通过 `events` 实时推送（可选）。
    pub async fn run(
        &self,
        requests: Vec<RequestIR>,
        events: Option<mpsc::Sender<TestItemResult>>,
    ) -> RunSummary {
        let started = std::time::Instant::now();
        let results = match &self.config.mode {
            RunMode::Serial => self.run_serial(requests, events).await,
            RunMode::Parallel { concurrency } => {
                self.run_parallel(requests, events, (*concurrency).max(1)).await
            }
        };
        let total = results.len();
        let passed = results.iter().filter(|r| r.passed).count();
        let skipped = results.iter().filter(|r| r.skipped).count();
        let failed = total - passed - skipped;
        RunSummary {
            run_id: self.run_id.clone(),
            total,
            passed,
            failed,
            skipped,
            duration_ms: started.elapsed().as_millis() as u64,
            pass_rate: if total == 0 { 0.0 } else { passed as f64 / total as f64 },
            results,
        }
    }

    async fn run_serial(
        &self,
        requests: Vec<RequestIR>,
        events: Option<mpsc::Sender<TestItemResult>>,
    ) -> Vec<TestItemResult> {
        let mut context = self.config.env.clone();
        let mut results = Vec::with_capacity(requests.len());
        let mut halt = false;

        for request in requests {
            let result = if halt || self.cancel.is_cancelled() {
                let reason = if halt { "stopped after previous failure" } else { "run cancelled" };
                skipped_result(&self.run_id, &request, reason)
            } else {
                let encoded = render_request(&request, &context);
                let response = send_request(&encoded, &HashMap::new()).await;
                let assertions = evaluate_all(&encoded.assertions, &response);
                let extracted = extract_all(&encoded.extractors, &response);
                context.extend(extracted.clone());
                let result = build_result(
                    &self.run_id,
                    &request,
                    &encoded,
                    response,
                    assertions,
                    extracted,
                );
                if self.config.stop_on_failure && !result.passed {
                    halt = true;
                }
                result
            };
            if let Some(tx) = &events {
                let _ = tx.send(result.clone()).await;
            }
            results.push(result);
        }
        results
    }

    async fn run_parallel(
        &self,
        requests: Vec<RequestIR>,
        events: Option<mpsc::Sender<TestItemResult>>,
        concurrency: usize,
    ) -> Vec<TestItemResult> {
        let semaphore = Arc::new(Semaphore::new(concurrency));
        let mut set = JoinSet::new();

        for request in requests {
            let semaphore = semaphore.clone();
            let cancel = self.cancel.clone();
            let run_id = self.run_id.clone();
            let base_env = self.config.env.clone();
            let request_clone = request.clone();
            set.spawn(async move {
                if cancel.is_cancelled() {
                    return skipped_result(&run_id, &request_clone, "run cancelled");
                }
                let _permit = semaphore.acquire().await.expect("semaphore closed");
                if cancel.is_cancelled() {
                    return skipped_result(&run_id, &request_clone, "run cancelled");
                }
                let encoded = render_request(&request_clone, &base_env);
                let response = send_request(&encoded, &HashMap::new()).await;
                let assertions = evaluate_all(&encoded.assertions, &response);
                build_result(
                    &run_id,
                    &request_clone,
                    &encoded,
                    response,
                    assertions,
                    HashMap::new(),
                )
            });
        }

        let mut results = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(result) => {
                    if let Some(tx) = &events {
                        let _ = tx.send(result.clone()).await;
                    }
                    results.push(result);
                }
                Err(err) => {
                    eprintln!("runner task failed: {err}");
                }
            }
        }
        results
    }
}

/// 便捷入口：一次性执行并返回汇总。
pub async fn run_requests(requests: Vec<RequestIR>, config: RunConfig) -> Result<RunSummary> {
    let runner = Runner::new(config);
    Ok(runner.run(requests, None).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiforge_core::{AssertionRule, AuthIR, CompareOp};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    struct TestServer {
        url: String,
        captured: Arc<Mutex<Vec<String>>>,
        in_flight: Arc<Mutex<(usize, usize)>>,
        handle: tokio::task::JoinHandle<()>,
    }

    impl TestServer {
        async fn spawn(serial: bool) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let captured = Arc::new(Mutex::new(Vec::new()));
            let in_flight = Arc::new(Mutex::new((0, 0)));
            let c = captured.clone();
            let f = in_flight.clone();
            let handle = tokio::spawn(async move {
                loop {
                    let Ok((mut socket, _)) = listener.accept().await else { break };
                    let c = c.clone();
                    let f = f.clone();
                    tokio::spawn(async move {
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let header_end = loop {
                            let n = socket.read(&mut tmp).await.unwrap();
                            if n == 0 { return; }
                            buf.extend_from_slice(&tmp[..n]);
                            if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") { break pos + 4; }
                        };
                        let content_len = String::from_utf8_lossy(&buf[..header_end])
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                if name.eq_ignore_ascii_case("content-length") { value.trim().parse::<usize>().ok() } else { None }
                            })
                            .unwrap_or(0);
                        while buf.len() < header_end + content_len {
                            let n = socket.read(&mut tmp).await.unwrap();
                            if n == 0 { break; }
                            buf.extend_from_slice(&tmp[..n]);
                        }
                        let request_text = String::from_utf8_lossy(&buf).into_owned();
                        c.lock().unwrap().push(request_text.clone());

                        {
                            let mut state = f.lock().unwrap();
                            state.0 += 1;
                            state.1 = state.1.max(state.0);
                        }
                        if serial {
                            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        }
                        let (status, body) = if request_text.contains("GET /login") {
                            (200, r#"{"token":"tok-123"}"#)
                        } else {
                            (201, r#"{"ok":true}"#)
                        };
                        let response = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nX-Next: /step/2\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(), body
                        );
                        let _ = socket.write_all(response.as_bytes()).await;
                        {
                            let mut state = f.lock().unwrap();
                            state.0 -= 1;
                        }
                    });
                }
            });
            Self { url, captured, in_flight, handle }
        }

        fn requests(&self) -> Vec<String> {
            self.captured.lock().unwrap().clone()
        }

        fn max_in_flight(&self) -> usize {
            self.in_flight.lock().unwrap().1
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.handle.abort();
        }
    }

    fn request(name: &str, url: &str) -> RequestIR {
        let mut ir = RequestIR::default();
        ir.name = name.to_owned();
        ir.url = url.to_owned();
        ir.assertions.push(AssertionRule::StatusCode { expected: 200 });
        ir
    }

    #[tokio::test]
    async fn serial_mode_extracts_and_propagates_variables() {
        let server = TestServer::spawn(false).await;
        let mut login = request("login", &format!("{}/login", server.url));
        login.method = "GET".to_owned();
        login.extractors.push(apiforge_core::VariableExtractor::JsonPath {
            name: "token".into(),
            path: "$.token".into(),
            default: None,
        });

        let mut next = request("next", &format!("{}/next", server.url));
        next.method = "POST".to_owned();
        next.auth = AuthIR::Bearer { token: "{{token}}".into() };
        next.assertions = vec![AssertionRule::JsonPath {
            path: "$.ok".into(),
            op: CompareOp::Eq,
            expected: Some("true".into()),
        }];

        let config = RunConfig {
            mode: RunMode::Serial,
            ..Default::default()
        };
        let summary = run_requests(vec![login, next], config).await.unwrap();
        assert_eq!(summary.total, 2);
        assert_eq!(summary.passed, 2);
        let captured = server.requests();
        assert!(captured
            .iter()
            .any(|raw| raw.to_ascii_lowercase().contains("authorization: bearer tok-123")),
        "captured requests: {captured:?}");
        assert_eq!(summary.results[0].extracted.get("token").unwrap(), "tok-123");
    }

    #[tokio::test]
    async fn parallel_mode_limits_concurrency_and_streams_results() {
        let server = TestServer::spawn(true).await;
        let requests: Vec<RequestIR> = (0..9)
            .map(|i| {
                let mut ir = request(&format!("p{i}"), &format!("{}/login", server.url));
                ir.method = "GET".to_owned();
                ir.assertions.clear();
                ir
            })
            .collect();

        let runner = Runner::new(RunConfig {
            mode: RunMode::Parallel { concurrency: 2 },
            ..Default::default()
        });
        let (tx, mut rx) = mpsc::channel(32);
        let summary = runner.run(requests, Some(tx)).await;
        let mut streamed = 0;
        while rx.try_recv().is_ok() { streamed += 1; }
        assert_eq!(summary.total, 9);
        assert_eq!(summary.passed, 9);
        assert_eq!(streamed, 9);
        assert!(server.max_in_flight() <= 2, "max in flight = {}", server.max_in_flight());
    }

    #[tokio::test]
    async fn cancellation_marks_remaining_requests_skipped() {
        let server = TestServer::spawn(true).await;
        let requests: Vec<RequestIR> = (0..12)
            .map(|i| {
                let mut ir = request(&format!("c{i}"), &format!("{}/login", server.url));
                ir.method = "GET".into();
                ir
            })
            .collect();
        let runner = Runner::new(RunConfig {
            mode: RunMode::Serial,
            ..Default::default()
        });
        let token = runner.cancellation_token();
        let handle = runner.run(requests, None);
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        token.cancel();
        let summary = handle.await;
        assert!(summary.skipped > 0, "expected skipped items after cancellation");
        assert_eq!(summary.total, 12);
    }

    #[tokio::test]
    async fn stop_on_failure_halts_the_chain() {
        let server = TestServer::spawn(false).await;
        let mut failing = request("bad", &format!("{}/bad", server.url));
        failing.assertions.push(AssertionRule::StatusCode { expected: 200 });
        let good = request("good", &format!("{}/login", server.url));
        let summary = run_requests(
            vec![failing, good],
            RunConfig { mode: RunMode::Serial, stop_on_failure: true, env: HashMap::new() },
        )
        .await
        .unwrap();
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.skipped, 1);
    }
}
