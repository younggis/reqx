//! ApiForge 核心内核：统一数据模型、变量引擎与 HTTP/SSE 发送器。

pub mod client;
pub mod model;
pub mod variables;

pub use client::{client_for, prepare_request, send_request, send_sse, SseStream};
pub use model::{
    AssertionRule, AuthIR, BodyIR, CompareOp, KeyValueItem, MultipartItem, RequestIR,
    RequestOptions, ResponseMeta, ResponseSnapshot, SseEvent, VariableExtractor, VirtualHostRule,
};
pub use variables::{render_request, render_str, unresolved_vars, VariableEngine};
