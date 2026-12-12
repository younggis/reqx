//! 性能压测引擎与离线报告导出。

pub mod engine;
pub mod model;
pub mod report;

pub use engine::{run_benchmark, Benchmark};
pub use model::{
    compare_reports, BenchConfig, BenchDiff, BenchMode, BenchReport, TimeBucket,
};
pub use report::{
    load_report_json, render_html, render_markdown, save_report_json, ReportListItem,
};
