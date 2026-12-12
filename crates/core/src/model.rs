//! 全链路统一数据模型。所有 crate 均围绕 `RequestIR` 流转。

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn enabled_by_default() -> bool {
    true
}

fn default_timeout_ms() -> u64 {
    30_000
}

fn default_true() -> bool {
    true
}

/// 键值对（Header / Query / Param / Cookie 通用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValueItem {
    pub key: String,
    pub value: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl KeyValueItem {
    pub fn new(key: impl Into<String>, value: impl Into<String>, enabled: bool) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            enabled,
            description: None,
        }
    }
}

/// Multipart 字段：`Text` 为文本值，`File` 为本地文件路径。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultipartItem {
    pub key: String,
    #[serde(default)]
    pub is_file: bool,
    pub value: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

impl MultipartItem {
    pub fn text(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            is_file: false,
            value: value.into(),
            enabled: true,
            content_type: None,
            filename: None,
        }
    }

    pub fn file(key: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            is_file: true,
            value: path.into(),
            enabled: true,
            content_type: None,
            filename: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum BodyIR {
    None,
    Json(String),
    Raw { content: String, content_type: String },
    FormUrlEncoded(Vec<KeyValueItem>),
    Multipart(Vec<MultipartItem>),
    /// 本地文件路径
    Binary(String),
}

impl Default for BodyIR {
    fn default() -> Self {
        Self::None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum AuthIR {
    None,
    Bearer { token: String },
    Basic { username: String, password: String },
    /// add_to: "header" | "query"
    ApiKey { key: String, value: String, add_to: String },
}

impl Default for AuthIR {
    fn default() -> Self {
        Self::None
    }
}

/// 虚拟 Hosts 规则：仅对工具内请求生效，无需修改系统 hosts 文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualHostRule {
    pub domain: String,
    pub ip: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl VirtualHostRule {
    pub fn new(domain: impl Into<String>, ip: impl Into<String>) -> Self {
        Self { domain: domain.into(), ip: ip.into(), enabled: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestOptions {
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_true")]
    pub follow_redirects: bool,
    #[serde(default = "default_true")]
    pub verify_ssl: bool,
    #[serde(default)]
    pub proxy_url: Option<String>,
    /// 当前分组的虚拟 Hosts 规则（`domain -> ip`）。
    #[serde(default)]
    pub virtual_hosts: Vec<VirtualHostRule>,
}

impl Default for RequestOptions {
    fn default() -> Self {
        Self {
            timeout_ms: default_timeout_ms(),
            follow_redirects: true,
            verify_ssl: true,
            proxy_url: None,
            virtual_hosts: Vec::new(),
        }
    }
}

/// 断言比较符，兼容 `==` / `eq` 等常见写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompareOp {
    #[serde(alias = "==", alias = "eq", alias = "equal")]
    Eq,
    #[serde(alias = "!=", alias = "ne", alias = "noteq")]
    NotEq,
    #[serde(alias = ">")]
    Gt,
    #[serde(alias = "<")]
    Lt,
    #[serde(alias = ">=")]
    Gte,
    #[serde(alias = "<=")]
    Lte,
    Contains,
    Exists,
}

impl CompareOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::NotEq => "!=",
            Self::Gt => ">",
            Self::Lt => "<",
            Self::Gte => ">=",
            Self::Lte => "<=",
            Self::Contains => "contains",
            Self::Exists => "exists",
        }
    }
}

/// 声明式断言规则。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum AssertionRule {
    StatusCode { expected: u16 },
    JsonPath {
        path: String,
        op: CompareOp,
        #[serde(default)]
        expected: Option<String>,
    },
    DurationMs { op: CompareOp, expected: u64 },
    BodyContains { text: String },
    Regex { pattern: String },
    /// JSON Schema 契约断言（草稿 2020-12 / 07 自动识别）。
    JsonSchema { schema: String },
    Header {
        name: String,
        op: CompareOp,
        #[serde(default)]
        expected: Option<String>,
    },
}

/// 串行执行链上的变量提取器。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source")]
pub enum VariableExtractor {
    JsonPath {
        name: String,
        path: String,
        #[serde(default)]
        default: Option<String>,
    },
    Header {
        name: String,
        header: String,
        #[serde(default)]
        default: Option<String>,
    },
    Body { name: String },
}

/// 统一请求中间表示。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestIR {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_get")]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub query: Vec<KeyValueItem>,
    #[serde(default)]
    pub headers: Vec<KeyValueItem>,
    #[serde(default)]
    pub body: BodyIR,
    #[serde(default)]
    pub auth: AuthIR,
    #[serde(default)]
    pub options: RequestOptions,
    #[serde(default)]
    pub assertions: Vec<AssertionRule>,
    #[serde(default)]
    pub extractors: Vec<VariableExtractor>,
}

fn default_get() -> String {
    "GET".to_owned()
}

impl Default for RequestIR {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: "Untitled Request".to_owned(),
            method: "GET".to_owned(),
            url: String::new(),
            query: Vec::new(),
            headers: Vec::new(),
            body: BodyIR::None,
            auth: AuthIR::None,
            options: RequestOptions::default(),
            assertions: Vec::new(),
            extractors: Vec::new(),
        }
    }
}

impl RequestIR {
    pub fn set_header(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        if let Some(item) = self.headers.iter_mut().find(|h| h.key.eq_ignore_ascii_case(&key)) {
            item.value = value.into();
            item.enabled = true;
        } else {
            self.headers.push(KeyValueItem::new(key, value, true));
        }
    }

    pub fn header_value(&self, key: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|h| h.enabled && h.key.eq_ignore_ascii_case(key))
            .map(|h| h.value.as_str())
    }

    pub fn set_query(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        if let Some(item) = self.query.iter_mut().find(|q| q.key == key) {
            item.value = value.into();
            item.enabled = true;
        } else {
            self.query.push(KeyValueItem::new(key, value, true));
        }
    }
}

/// 请求头/元信息，用于 SSE 流式场景。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseMeta {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<KeyValueItem>,
    pub content_type: String,
}

/// 一次完整 HTTP 响应的快照（持久化 / IPC 传输）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponseSnapshot {
    pub id: String,
    pub request_id: String,
    pub request_name: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub status_text: String,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub headers: Vec<KeyValueItem>,
    pub cookies: Vec<KeyValueItem>,
    pub body: String,
    pub content_type: String,
    pub created_at: String,
    #[serde(default)]
    pub error: Option<String>,
}

impl ResponseSnapshot {
    pub fn new(meta: ResponseMeta, request: &RequestIR, duration_ms: u64, body: String) -> Self {
        let size_bytes = body.len() as u64;
        Self {
            id: Uuid::new_v4().to_string(),
            request_id: request.id.clone(),
            request_name: request.name.clone(),
            method: request.method.clone(),
            url: request.url.clone(),
            status: meta.status,
            status_text: meta.status_text,
            duration_ms,
            size_bytes,
            headers: meta.headers,
            cookies: Vec::new(),
            body,
            content_type: meta.content_type,
            created_at: Utc::now().to_rfc3339(),
            error: None,
        }
    }

    pub fn failed(request: &RequestIR, duration_ms: u64, error: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            request_id: request.id.clone(),
            request_name: request.name.clone(),
            method: request.method.clone(),
            url: request.url.clone(),
            status: 0,
            status_text: "Network Error".to_owned(),
            duration_ms,
            size_bytes: 0,
            headers: Vec::new(),
            cookies: Vec::new(),
            body: String::new(),
            content_type: String::new(),
            created_at: Utc::now().to_rfc3339(),
            error: Some(error.into()),
        }
    }

    pub fn is_success(&self) -> bool {
        (200..400).contains(&self.status) && self.error.is_none()
    }
}

/// SSE 事件帧。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_value_defaults_to_enabled() {
        let item: KeyValueItem = serde_json::from_str(r#"{"key":"a","value":"b"}"#).unwrap();
        assert!(item.enabled);
        assert_eq!(item.description, None);
    }

    #[test]
    fn ir_json_roundtrip() {
        let mut ir = RequestIR::default();
        ir.method = "POST".into();
        ir.url = "https://example.com/api".into();
        ir.body = BodyIR::Json(r#"{"x":1}"#.into());
        ir.auth = AuthIR::Bearer { token: "t".into() };
        ir.assertions.push(AssertionRule::StatusCode { expected: 200 });
        ir.extractors.push(VariableExtractor::Body { name: "raw".into() });

        let json = serde_json::to_string(&ir).unwrap();
        let back: RequestIR = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ir);
    }

    #[test]
    fn ir_backward_compatible_with_missing_fields() {
        let ir: RequestIR = serde_json::from_str(r#"{"method":"POST","url":"http://x"}"#).unwrap();
        assert_eq!(ir.method, "POST");
        assert!(ir.query.is_empty());
        assert_eq!(ir.body, BodyIR::None);
        assert_eq!(ir.auth, AuthIR::None);
        assert_eq!(ir.options.timeout_ms, 30_000);
    }

    #[test]
    fn helper_mutators_are_case_insensitive() {
        let mut ir = RequestIR::default();
        ir.set_header("Content-Type", "application/json");
        ir.set_header("content-type", "text/plain");
        assert_eq!(ir.headers.len(), 1);
        assert_eq!(ir.header_value("CONTENT-TYPE"), Some("text/plain"));
        ir.set_query("page", "1");
        ir.set_query("page", "2");
        assert_eq!(ir.query.len(), 1);
        assert_eq!(ir.query[0].value, "2");
    }
}
