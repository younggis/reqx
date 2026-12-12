//! 压测引擎：HdrHistogram 低内存采集 + 每秒分桶 + 取消控制。

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use apiforge_core::{send_request, RequestIR, ResponseSnapshot};
use apiforge_runner::evaluate_all;
use chrono::Utc;
use hdrhistogram::Histogram;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::model::{BenchConfig, BenchMode, BenchReport, TimeBucket};

const MAX_LATENCY_US: u64 = 3_600_000_000; // 1 小时
const SIGNIFICANT_FIGURES: u8 = 3;

fn new_histogram() -> Histogram<u64> {
    Histogram::new_with_bounds(1, MAX_LATENCY_US, SIGNIFICANT_FIGURES)
        .expect("valid histogram bounds")
}

fn classify_error(response: &ResponseSnapshot, assertion_failures: usize) -> String {
    if assertion_failures > 0 {
        return "Assertion".to_owned();
    }
    if let Some(error) = &response.error {
        let lower = error.to_ascii_lowercase();
        if lower.contains("timeout") {
            return "Timeout".to_owned();
        }
        if lower.contains("connect") || lower.contains("connection") || lower.contains("dns") {
            return "Connect".to_owned();
        }
        if lower.contains("tls") || lower.contains("certificate") {
            return "TLS".to_owned();
        }
        return "Network".to_owned();
    }
    match response.status {
        400..=499 => "HTTP 4xx".to_owned(),
        500..=599 => "HTTP 5xx".to_owned(),
        status => format!("HTTP {status}"),
    }
}

struct Collector {
    hist: Histogram<u64>,
    second_hist: Histogram<u64>,
    total: u64,
    success: u64,
    errors: u64,
    second_requests: u64,
    second_success: u64,
    second_errors: u64,
    second_bytes: u64,
    bytes: u64,
    statuses: BTreeMap<String, u64>,
    error_kinds: BTreeMap<String, u64>,
    error_samples: Vec<String>,
}

impl Collector {
    fn new() -> Self {
        Self {
            hist: new_histogram(),
            second_hist: new_histogram(),
            total: 0,
            success: 0,
            errors: 0,
            second_requests: 0,
            second_success: 0,
            second_errors: 0,
            second_bytes: 0,
            bytes: 0,
            statuses: BTreeMap::new(),
            error_kinds: BTreeMap::new(),
            error_samples: Vec::new(),
        }
    }

    fn record(&mut self, response: &ResponseSnapshot, latency_us: u64, assertion_failures: usize) {
        let latency = latency_us.max(1);
        let _ = self.hist.record(latency);
        let _ = self.second_hist.record(latency);
        self.total += 1;
        self.second_requests += 1;
        self.bytes += response.size_bytes;
        self.second_bytes += response.size_bytes;

        let status = if response.status == 0 {
            "NETWORK".to_owned()
        } else {
            response.status.to_string()
        };
        *self.statuses.entry(status).or_insert(0) += 1;

        let failed = response.error.is_some() || assertion_failures > 0 || response.status >= 400;
        if failed {
            self.errors += 1;
            self.second_errors += 1;
            let kind = classify_error(response, assertion_failures);
            *self.error_kinds.entry(kind.clone()).or_insert(0) += 1;
            if self.error_samples.len() < 5 {
                self.error_samples.push(format!(
                    "[{}] {} => {} | {}",
                    kind,
                    response.url,
                    response.status,
                    response
                        .error
                        .clone()
                        .unwrap_or_else(|| response.body.chars().take(300).collect())
                ));
            }
        } else {
            self.success += 1;
            self.second_success += 1;
        }
    }

    fn has_pending(&self) -> bool {
        self.second_requests > 0
    }

    fn tick(&mut self, second: u64) -> TimeBucket {
        let bucket = TimeBucket {
            second,
            requests: self.second_requests,
            success: self.second_success,
            errors: self.second_errors,
            avg_us: if self.second_requests == 0 { 0 } else { self.second_hist.mean() as u64 },
            p95_us: if self.second_requests == 0 { 0 } else { self.second_hist.value_at_quantile(0.95) },
            p99_us: if self.second_requests == 0 { 0 } else { self.second_hist.value_at_quantile(0.99) },
            bytes: self.second_bytes,
        };
        self.second_requests = 0;
        self.second_success = 0;
        self.second_errors = 0;
        self.second_bytes = 0;
        self.second_hist = new_histogram();
        bucket
    }

    fn report(&self, id: String, config: BenchConfig, request: &RequestIR, duration_secs: f64, buckets: Vec<TimeBucket>) -> BenchReport {
        let qps = if duration_secs > 0.0 { self.total as f64 / duration_secs } else { 0.0 };
        let throughput = if duration_secs > 0.0 { self.bytes as f64 / duration_secs } else { 0.0 };
        BenchReport {
            id,
            created_at: Utc::now().to_rfc3339(),
            request_name: request.name.clone(),
            method: request.method.clone(),
            url: request.url.clone(),
            config,
            total_requests: self.total,
            success: self.success,
            errors: self.errors,
            duration_secs,
            qps,
            throughput_bytes_per_sec: throughput,
            min_us: self.hist.min(),
            avg_us: self.hist.mean() as u64,
            p50_us: self.hist.value_at_quantile(0.5),
            p90_us: self.hist.value_at_quantile(0.9),
            p95_us: self.hist.value_at_quantile(0.95),
            p99_us: self.hist.value_at_quantile(0.99),
            max_us: self.hist.max(),
            status_distribution: self.statuses.clone(),
            error_kinds: self.error_kinds.clone(),
            error_samples: self.error_samples.clone(),
            buckets,
            request: request.clone(),
        }
    }
}

pub struct Benchmark {
    pub id: String,
    config: BenchConfig,
    request: RequestIR,
    env: HashMap<String, String>,
    cancel: CancellationToken,
}

impl Benchmark {
    pub fn new(config: BenchConfig, request: RequestIR, env: HashMap<String, String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            config,
            request,
            env,
            cancel: CancellationToken::new(),
        }
    }

    pub fn with_id(
        id: impl Into<String>,
        config: BenchConfig,
        request: RequestIR,
        env: HashMap<String, String>,
    ) -> Self {
        Self {
            id: id.into(),
            config,
            request,
            env,
            cancel: CancellationToken::new(),
        }
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub async fn run(self, ticks: Option<mpsc::Sender<TimeBucket>>) -> Result<BenchReport> {
        let Benchmark { id, config, request, env, cancel } = self;
        let started = Instant::now();
        let collector = Arc::new(Mutex::new(Collector::new()));
        let counter = Arc::new(AtomicU64::new(0));
        let mode = config.mode;
        let vus = config.vus.max(1);
        let assertions_enabled = config.assertions_enabled;

        if let BenchMode::Duration { seconds } = mode {
            let stopper = cancel.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(seconds.max(1))).await;
                stopper.cancel();
            });
        }

        let mut workers = JoinSet::new();
        for _ in 0..vus {
            let request = request.clone();
            let env = env.clone();
            let collector = collector.clone();
            let counter = counter.clone();
            let cancel = cancel.clone();
            workers.spawn(async move {
                loop {
                    if cancel.is_cancelled() {
                        break;
                    }
                    if let BenchMode::TotalRequests { count } = mode {
                        let before = counter.fetch_add(1, Ordering::Relaxed);
                        if before >= count {
                            break;
                        }
                    }
                    let start = Instant::now();
                    let response = send_request(&request, &env).await;
                    let latency_us = start.elapsed().as_micros() as u64;
                    let failures = if assertions_enabled {
                        evaluate_all(&request.assertions, &response)
                            .iter()
                            .filter(|outcome| !outcome.passed)
                            .count()
                    } else {
                        0
                    };
                    collector.lock().unwrap().record(&response, latency_us, failures);
                }
            });
        }

        let second = Arc::new(AtomicU64::new(0));
        let tick_collector = collector.clone();
        let tick_cancel = cancel.clone();
        let tick_second = second.clone();
        let ticker = tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            interval.tick().await; // 跳过 t=0 的立即触发
            loop {
                tokio::select! {
                    _ = tick_cancel.cancelled() => break,
                    _ = interval.tick() => {
                        let n = tick_second.fetch_add(1, Ordering::Relaxed) + 1;
                        let bucket = tick_collector.lock().unwrap().tick(n);
                        if let Some(tx) = &ticks {
                            if tx.send(bucket).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        });

        while workers.join_next().await.is_some() {}
        cancel.cancel();
        let _ = ticker.await;

        let mut buckets = Vec::new();
        let mut guard = collector.lock().unwrap();
        if guard.has_pending() {
            let n = second.fetch_add(1, Ordering::Relaxed) + 1;
            buckets.push(guard.tick(n));
        }
        let duration_secs = started.elapsed().as_secs_f64();
        Ok(guard.report(id, config, &request, duration_secs, buckets))
    }
}

/// 一次性压测入口。
pub async fn run_benchmark(
    config: BenchConfig,
    request: RequestIR,
    env: HashMap<String, String>,
    ticks: Option<mpsc::Sender<TimeBucket>>,
) -> Result<BenchReport> {
    Benchmark::new(config, request, env).run(ticks).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiforge_core::{KeyValueItem, RequestOptions, ResponseMeta};

    #[test]
    fn histogram_percentiles_are_accurate() {
        let mut c = Collector::new();
        let response = ResponseSnapshot::new(
            ResponseMeta {
                status: 200,
                status_text: "OK".into(),
                headers: vec![],
                content_type: "application/json".into(),
            },
            &RequestIR::default(),
            1,
            "{}".into(),
        );
        for i in 1..=100u64 {
            c.record(&response, i * 1000, 0);
        }
        assert_eq!(c.total, 100);
        assert_eq!(c.success, 100);
        assert!(c.hist.value_at_quantile(0.5) >= 49_000);
        assert!(c.hist.value_at_quantile(0.95) >= 94_000);
        assert_eq!(c.hist.min(), 1000);
        assert!(c.hist.max() >= 100_000 && c.hist.max() < 100_500);
        assert!(c.hist.mean() > 49_000.0 && c.hist.mean() < 52_000.0);
    }

    #[test]
    fn collector_classifies_errors_and_samples() {
        let mut c = Collector::new();
        let mut failed = ResponseSnapshot::failed(&RequestIR::default(), 5, "request timeout");
        failed.url = "http://x.com".into();
        c.record(&failed, 1000, 0);
        let http = ResponseSnapshot::new(
            ResponseMeta { status: 500, status_text: "Error".into(), headers: vec![], content_type: "text/plain".into() },
            &RequestIR::default(),
            5,
            "oops".into(),
        );
        c.record(&http, 2000, 0);
        c.record(&http, 3000, 1);
        assert_eq!(c.errors, 3);
        assert_eq!(c.error_kinds.get("Timeout"), Some(&1));
        assert_eq!(c.error_kinds.get("HTTP 5xx"), Some(&1));
        assert_eq!(c.error_kinds.get("Assertion"), Some(&1));
        assert_eq!(c.error_samples.len(), 3);
        assert_eq!(c.statuses.get("NETWORK"), Some(&1));
    }

    #[tokio::test]
    async fn runs_total_requests_benchmark() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    let body = "ok";
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(), body
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut request = RequestIR::default();
        request.method = "GET".into();
        request.url = format!("{url}/ping");
        request.headers.push(KeyValueItem::new("Connection", "close", true));
        request.options = RequestOptions { timeout_ms: 1000, ..Default::default() };

        let report = run_benchmark(
            BenchConfig {
                vus: 4,
                mode: BenchMode::TotalRequests { count: 24 },
                assertions_enabled: false,
            },
            request,
            HashMap::new(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(report.total_requests, 24);
        assert_eq!(report.success, 24);
        assert_eq!(report.errors, 0);
        assert!(report.qps > 0.0);
        assert!(report.p99_us >= report.p50_us);
        assert_eq!(report.status_distribution.get("200"), Some(&24));
    }

    #[tokio::test]
    async fn duration_mode_emits_tick_events() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                });
            }
        });

        let mut request = RequestIR::default();
        request.method = "GET".into();
        request.url = format!("{url}/tick");
        request.options.timeout_ms = 500;

        let (tx, mut rx) = mpsc::channel(32);
        let report = run_benchmark(
            BenchConfig { vus: 2, mode: BenchMode::Duration { seconds: 2 }, assertions_enabled: false },
            request,
            HashMap::new(),
            Some(tx),
        )
        .await
        .unwrap();
        let mut ticks = Vec::new();
        while let Ok(bucket) = rx.try_recv() { ticks.push(bucket); }
        assert!(!ticks.is_empty(), "expected at least one per-second tick");
        assert_eq!(ticks[0].second, 1);
        assert!(report.total_requests > 0);
        assert_eq!(report.duration_secs as u64, 2);
    }
}
