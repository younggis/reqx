//! 压测配置与报告模型。

use std::collections::BTreeMap;

use apiforge_core::RequestIR;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BenchMode {
    Duration { seconds: u64 },
    TotalRequests { count: u64 },
}

impl Default for BenchMode {
    fn default() -> Self {
        Self::Duration { seconds: 10 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchConfig {
    #[serde(default = "default_vus")]
    pub vus: usize,
    #[serde(default)]
    pub mode: BenchMode,
    #[serde(default)]
    pub assertions_enabled: bool,
}

fn default_vus() -> usize {
    10
}

impl Default for BenchConfig {
    fn default() -> Self {
        Self { vus: default_vus(), mode: BenchMode::default(), assertions_enabled: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeBucket {
    pub second: u64,
    pub requests: u64,
    pub success: u64,
    pub errors: u64,
    pub avg_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchReport {
    pub id: String,
    pub created_at: String,
    pub request_name: String,
    pub method: String,
    pub url: String,
    pub config: BenchConfig,
    pub total_requests: u64,
    pub success: u64,
    pub errors: u64,
    pub duration_secs: f64,
    pub qps: f64,
    pub throughput_bytes_per_sec: f64,
    pub min_us: u64,
    pub avg_us: u64,
    pub p50_us: u64,
    pub p90_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
    pub status_distribution: BTreeMap<String, u64>,
    pub error_kinds: BTreeMap<String, u64>,
    pub error_samples: Vec<String>,
    pub buckets: Vec<TimeBucket>,
    /// 报告快照，便于历史对比与复现
    pub request: RequestIR,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchDiff {
    pub id_a: String,
    pub id_b: String,
    pub qps_delta: f64,
    pub qps_percent: f64,
    pub p99_delta_us: i64,
    pub p99_percent: f64,
    pub avg_delta_us: i64,
    pub avg_percent: f64,
    pub success_rate_delta: f64,
    pub improved: bool,
}

fn percent_delta(before: f64, after: f64) -> f64 {
    if before.abs() < f64::EPSILON {
        return 0.0;
    }
    (after - before) / before * 100.0
}

pub fn compare_reports(a: &BenchReport, b: &BenchReport) -> BenchDiff {
    let p99_delta = b.p99_us as i64 - a.p99_us as i64;
    let qps_delta = b.qps - a.qps;
    let improved = qps_delta >= 0.0 && p99_delta <= 0;
    BenchDiff {
        id_a: a.id.clone(),
        id_b: b.id.clone(),
        qps_delta,
        qps_percent: percent_delta(a.qps, b.qps),
        p99_delta_us: p99_delta,
        p99_percent: percent_delta(a.p99_us as f64, b.p99_us as f64),
        avg_delta_us: b.avg_us as i64 - a.avg_us as i64,
        avg_percent: percent_delta(a.avg_us as f64, b.avg_us as f64),
        success_rate_delta: percent_delta(
            if a.total_requests == 0 { 0.0 } else { a.success as f64 / a.total_requests as f64 },
            if b.total_requests == 0 { 0.0 } else { b.success as f64 / b.total_requests as f64 },
        ),
        improved,
    }
}
