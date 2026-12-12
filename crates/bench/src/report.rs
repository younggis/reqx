//! 报告导出：单文件离线 HTML（内联 SVG）、Markdown 摘要与 JSON 快照。

use std::path::Path;

use anyhow::{Context, Result};
use minijinja::Environment;
use serde::{Deserialize, Serialize};

use crate::model::BenchReport;

const HTML_TEMPLATE: &str = r##"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>ApiForge Benchmark · {{ report.id }}</title>
<style>
  :root { color-scheme: dark; }
  body { margin:0; background:#0d1117; color:#e6edf3; font:14px/1.5 -apple-system,"Segoe UI",sans-serif; }
  .wrap { max-width:960px; margin:0 auto; padding:32px 24px 64px; }
  h1 { font-size:24px; margin:0 0 6px; }
  h2 { font-size:16px; margin:28px 0 10px; border-bottom:1px solid #30363d; padding-bottom:6px; }
  .meta { color:#8b949e; margin-bottom:24px; }
  .kpis { display:grid; grid-template-columns:repeat(auto-fit,minmax(140px,1fr)); gap:12px; }
  .kpi { background:#161b22; border:1px solid #30363d; border-radius:8px; padding:12px 14px; }
  .kpi span { display:block; color:#8b949e; font-size:12px; }
  .kpi strong { font-size:20px; font-variant-numeric:tabular-nums; }
  table { border-collapse:collapse; width:100%; }
  td, th { border-bottom:1px solid #30363d; padding:6px 10px; text-align:left; font-variant-numeric:tabular-nums; }
  th { color:#8b949e; font-weight:600; }
  .chart { background:#161b22; border:1px solid #30363d; border-radius:8px; padding:12px; }
  .legend { color:#8b949e; font-size:12px; }
  .good { color:#3fb950; } .bad { color:#f85149; }
  pre { background:#161b22; border:1px solid #30363d; border-radius:8px; padding:12px; overflow:auto; white-space:pre-wrap; }
</style>
</head>
<body>
<div class="wrap">
  <h1>ApiForge 性能压测报告</h1>
  <p class="meta">{{ report.created_at }} · {{ report.method }} {{ report.url }} · ID {{ report.id }}</p>

  <div class="kpis">
    <div class="kpi"><span>总请求</span><strong>{{ report.total_requests }}</strong></div>
    <div class="kpi"><span>QPS</span><strong>{{ qps_text }}</strong></div>
    <div class="kpi"><span>成功率</span><strong>{{ success_text }}</strong></div>
    <div class="kpi"><span>持续时间</span><strong>{{ duration_text }}s</strong></div>
    <div class="kpi"><span>吞吐量</span><strong>{{ throughput_text }} B/s</strong></div>
    <div class="kpi"><span>P99 延迟</span><strong>{{ p99_text }} μs</strong></div>
  </div>

  <h2>延迟分位数（微秒）</h2>
  <table>
    <tr><th>Min</th><th>Avg</th><th>P50</th><th>P90</th><th>P95</th><th>P99</th><th>Max</th></tr>
    <tr>
      <td>{{ report.min_us }}</td><td>{{ report.avg_us }}</td><td>{{ report.p50_us }}</td>
      <td>{{ report.p90_us }}</td><td>{{ report.p95_us }}</td><td>{{ report.p99_us }}</td><td>{{ report.max_us }}</td>
    </tr>
  </table>

  <h2>实时趋势（每秒）</h2>
  <div class="chart">
    <svg viewBox="0 0 640 180" width="100%" height="180" role="img" aria-label="QPS and P95 trend">
      <line x1="0" y1="160" x2="640" y2="160" stroke="#30363d" />
      <polyline fill="none" stroke="#58a6ff" stroke-width="2" points="{{ qps_points }}" />
      <polyline fill="none" stroke="#f778ba" stroke-width="2" points="{{ p95_points }}" />
    </svg>
    <p class="legend">蓝线：QPS（峰值 {{ max_qps_text }}） · 粉线：P95 延迟 μs（峰值 {{ max_p95 }}）</p>
    <table>
      <tr><th>秒</th><th>请求数</th><th>成功</th><th>错误</th><th>平均 μs</th><th>P95 μs</th><th>P99 μs</th></tr>
      {% for bucket in report.buckets %}
      <tr><td>{{ bucket.second }}</td><td>{{ bucket.requests }}</td><td>{{ bucket.success }}</td>
          <td>{{ bucket.errors }}</td><td>{{ bucket.avg_us }}</td><td>{{ bucket.p95_us }}</td><td>{{ bucket.p99_us }}</td></tr>
      {% endfor %}
    </table>
  </div>

  <h2>状态码分布</h2>
  <table>
    <tr><th>状态码</th><th>次数</th></tr>
    {% for row in status_rows %}
    <tr><td>{{ row.key }}</td><td>{{ row.value }}</td></tr>
    {% endfor %}
  </table>

  <h2>错误归因</h2>
  <table>
    <tr><th>类别</th><th>次数</th></tr>
    {% for row in error_rows %}
    <tr><td class="bad">{{ row.key }}</td><td>{{ row.value }}</td></tr>
    {% endfor %}
  </table>

  {% if report.error_samples %}
  <h2>错误样本（前 5 条）</h2>
  {% for sample in report.error_samples %}<pre>{{ sample }}</pre>{% endfor %}
  {% endif %}
</div>
</body>
</html>
"##;

fn polyline(values: &[f64], max_value: f64, width: f64, height: f64) -> String {
    if values.is_empty() || max_value <= 0.0 {
        return String::new();
    }
    values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = if values.len() == 1 {
                width / 2.0
            } else {
                index as f64 * width / (values.len() - 1) as f64
            };
            let y = height - (value.min(max_value) / max_value) * height;
            format!("{x:.1},{y:.1}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Serialize)]
struct ReportRow {
    key: String,
    value: u64,
}

/// 渲染完全自包含的离线 HTML（无外部 CSS/JS/图片依赖）。
pub fn render_html(report: &BenchReport) -> Result<String> {
    let qps_values: Vec<f64> = report.buckets.iter().map(|b| b.requests as f64).collect();
    let p95_values: Vec<f64> = report.buckets.iter().map(|b| b.p95_us as f64).collect();
    let max_qps = qps_values.iter().copied().fold(0.0, f64::max).max(1.0);
    let max_p95 = p95_values.iter().copied().fold(0.0, f64::max) as u64;
    let success_rate = if report.total_requests == 0 {
        0.0
    } else {
        report.success as f64 / report.total_requests as f64 * 100.0
    };
    let status_rows: Vec<ReportRow> = report
        .status_distribution
        .iter()
        .map(|(key, value)| ReportRow { key: key.clone(), value: *value })
        .collect();
    let error_rows: Vec<ReportRow> = report
        .error_kinds
        .iter()
        .map(|(key, value)| ReportRow { key: key.clone(), value: *value })
        .collect();

    let mut env = Environment::new();
    env.add_template("report", HTML_TEMPLATE)
        .context("failed to register report template")?;
    let template = env.get_template("report").context("failed to load report template")?;
    template
        .render(minijinja::context! {
            report => report,
            qps_text => format!("{:.2}", report.qps),
            success_text => format!("{:.2}%", success_rate),
            duration_text => format!("{:.2}", report.duration_secs),
            throughput_text => format!("{:.0}", report.throughput_bytes_per_sec),
            p99_text => report.p99_us,
            qps_points => polyline(&qps_values, max_qps, 640.0, 140.0),
            p95_points => polyline(&p95_values, max_p95.max(1) as f64, 640.0, 140.0),
            max_qps_text => format!("{:.0}", max_qps),
            max_p95 => max_p95,
            status_rows => status_rows,
            error_rows => error_rows,
        })
        .context("failed to render HTML report")
}

/// 生成 Markdown 摘要表格。
pub fn render_markdown(report: &BenchReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("# ApiForge 压测报告 · {}\n\n", report.id));
    out.push_str(&format!(
        "- 时间：{}\n- 目标：`{} {}`\n- 配置：VUs={}，模式={:?}，断言={}\n\n",
        report.created_at,
        report.method,
        report.url,
        report.config.vus,
        report.config.mode,
        report.config.assertions_enabled,
    ));
    out.push_str("| 指标 | 数值 |\n| --- | --- |\n");
    let success_rate = if report.total_requests == 0 {
        0.0
    } else {
        report.success as f64 / report.total_requests as f64 * 100.0
    };
    for (name, value) in [
        ("总请求", report.total_requests.to_string()),
        ("成功 / 失败", format!("{} / {}", report.success, report.errors)),
        ("成功率", format!("{success_rate:.2}%")),
        ("持续时间", format!("{:.2}s", report.duration_secs)),
        ("QPS", format!("{:.2}", report.qps)),
        ("吞吐量", format!("{:.0} B/s", report.throughput_bytes_per_sec)),
        ("Min / Avg", format!("{} / {} μs", report.min_us, report.avg_us)),
        ("P50 / P90 / P95", format!("{} / {} / {} μs", report.p50_us, report.p90_us, report.p95_us)),
        ("P99 / Max", format!("{} / {} μs", report.p99_us, report.max_us)),
    ] {
        out.push_str(&format!("| {name} | {value} |\n"));
    }
    out.push_str("\n## 状态码分布\n\n| 状态码 | 次数 |\n| --- | --- |\n");
    for (code, count) in &report.status_distribution {
        out.push_str(&format!("| {code} | {count} |\n"));
    }
    out.push_str("\n## 错误归因\n\n| 类别 | 次数 |\n| --- | --- |\n");
    for (kind, count) in &report.error_kinds {
        out.push_str(&format!("| {kind} | {count} |\n"));
    }
    if !report.error_samples.is_empty() {
        out.push_str("\n## 错误样本\n\n");
        for sample in &report.error_samples {
            out.push_str(&format!("- `{sample}`\n"));
        }
    }
    out
}

pub fn save_report_json(path: &Path, report: &BenchReport) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory: {}", parent.display()))?;
    }
    let content = serde_json::to_string_pretty(report).context("failed to serialize report")?;
    std::fs::write(path, content)
        .with_context(|| format!("failed to write report: {}", path.display()))?;
    Ok(())
}

pub fn load_report_json(path: &Path) -> Result<BenchReport> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read report: {}", path.display()))?;
    serde_json::from_str(&content).context("failed to parse report JSON")
}

/// 报告列表项（供桌面端历史列表使用）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportListItem {
    pub id: String,
    pub created_at: String,
    pub name: String,
    pub url: String,
    pub qps: f64,
    pub p99_us: u64,
    pub success_rate: f64,
}

impl From<&BenchReport> for ReportListItem {
    fn from(report: &BenchReport) -> Self {
        Self {
            id: report.id.clone(),
            created_at: report.created_at.clone(),
            name: report.request_name.clone(),
            url: report.url.clone(),
            qps: report.qps,
            p99_us: report.p99_us,
            success_rate: if report.total_requests == 0 {
                0.0
            } else {
                report.success as f64 / report.total_requests as f64
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BenchConfig, BenchMode};
    use apiforge_core::RequestIR;
    use std::collections::BTreeMap;

    fn report() -> BenchReport {
        let mut distribution = BTreeMap::new();
        distribution.insert("200".to_owned(), 90);
        distribution.insert("500".to_owned(), 10);
        let mut kinds = BTreeMap::new();
        kinds.insert("HTTP 5xx".to_owned(), 10);
        BenchReport {
            id: "bench-test".to_owned(),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            request_name: "Smoke".to_owned(),
            method: "GET".to_owned(),
            url: "http://127.0.0.1:8080/api".to_owned(),
            config: BenchConfig { vus: 10, mode: BenchMode::Duration { seconds: 5 }, assertions_enabled: true },
            total_requests: 100,
            success: 90,
            errors: 10,
            duration_secs: 5.0,
            qps: 20.0,
            throughput_bytes_per_sec: 2048.0,
            min_us: 100,
            avg_us: 500,
            p50_us: 450,
            p90_us: 800,
            p95_us: 950,
            p99_us: 1200,
            max_us: 3000,
            status_distribution: distribution,
            error_kinds: kinds,
            error_samples: vec!["[HTTP 5xx] boom".to_owned()],
            buckets: vec![],
            request: RequestIR::default(),
        }
    }

    #[test]
    fn renders_self_contained_html() {
        let html = render_html(&report()).unwrap();
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("bench-test"));
        assert!(html.contains("P99 延迟"));
        assert!(html.contains("状态码分布"));
        assert!(html.contains("错误样本"));
        assert!(!html.contains("<script src="));
        assert!(!html.contains("<link rel="));
    }

    #[test]
    fn renders_markdown_summary() {
        let md = render_markdown(&report());
        assert!(md.contains("# ApiForge 压测报告"));
        assert!(md.contains("| QPS | 20.00 |"));
        assert!(md.contains("| 500 | 10 |"));
        assert!(md.contains("HTTP 5xx"));
    }

    #[test]
    fn saves_and_loads_report_snapshot() {
        let dir = std::env::temp_dir().join(format!("apiforge-report-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("report.json");
        let original = report();
        save_report_json(&path, &original).unwrap();
        let loaded = load_report_json(&path).unwrap();
        assert_eq!(loaded.id, original.id);
        assert_eq!(loaded.p99_us, original.p99_us);
        assert_eq!(loaded.status_distribution, original.status_distribution);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn builds_svg_polylines() {
        let line = polyline(&[10.0, 20.0, 5.0], 20.0, 640.0, 140.0);
        assert_eq!(line, "0.0,70.0 320.0,0.0 640.0,105.0");
        assert!(polyline(&[], 1.0, 640.0, 140.0).is_empty());
    }
}
