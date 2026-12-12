//! 抓包记录、过滤规则与 Map Local 规则模型。

use apiforge_core::KeyValueItem;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 响应体超过 2MB 时只保留元数据，不缓存正文。
pub const MAX_CACHED_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedExchange {
    pub id: String,
    pub timestamp: String,
    pub method: String,
    pub url: String,
    pub host: String,
    pub status: u16,
    pub request_headers: Vec<KeyValueItem>,
    pub response_headers: Vec<KeyValueItem>,
    pub request_body: String,
    pub response_body: String,
    pub request_size: u64,
    pub response_size: u64,
    pub content_type: String,
    pub duration_ms: u64,
    pub body_truncated: bool,
    pub mocked: bool,
    pub is_api: bool,
}

impl CapturedExchange {
    pub fn new(method: impl Into<String>, url: impl Into<String>) -> Self {
        let url = url.into();
        Self {
            id: Uuid::new_v4().to_string(),
            timestamp: Utc::now().to_rfc3339(),
            method: method.into().to_ascii_uppercase(),
            host: host_of(&url),
            url,
            status: 0,
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            request_body: String::new(),
            response_body: String::new(),
            request_size: 0,
            response_size: 0,
            content_type: String::new(),
            duration_ms: 0,
            body_truncated: false,
            mocked: false,
            is_api: false,
        }
    }
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split('@')
        .last()
        .unwrap_or("")
        .to_owned()
}

/// 只缓存业务 API（JSON / XML / XHR）或用户显式遇到的文本响应。
pub fn classify_api(url: &str, content_type: &str) -> bool {
    let ct = content_type.to_ascii_lowercase();
    let lower = url.to_ascii_lowercase();
    ct.contains("json")
        || ct.contains("xml")
        || ct.contains("javascript")
        || ct.contains("text/plain")
        || lower.contains("/api/")
        || lower.contains(".json")
        || lower.contains("/graphql")
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptureFilter {
    #[serde(default)]
    pub only_api: bool,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub keyword: Option<String>,
}

impl CaptureFilter {
    pub fn matches(&self, entry: &CapturedExchange) -> bool {
        if self.only_api && !entry.is_api {
            return false;
        }
        if let Some(domain) = self.domain.as_ref().filter(|v| !v.trim().is_empty()) {
            if !entry.host.to_ascii_lowercase().contains(&domain.to_ascii_lowercase()) {
                return false;
            }
        }
        if let Some(method) = self.method.as_ref().filter(|v| !v.trim().is_empty()) {
            if !entry.method.eq_ignore_ascii_case(method) {
                return false;
            }
        }
        if let Some(status) = self.status {
            if entry.status != status {
                return false;
            }
        }
        if let Some(keyword) = self.keyword.as_ref().filter(|v| !v.trim().is_empty()) {
            let keyword = keyword.to_ascii_lowercase();
            if !entry.url.to_ascii_lowercase().contains(&keyword)
                && !entry.response_body.to_ascii_lowercase().contains(&keyword)
            {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapLocalRule {
    pub id: String,
    pub url_pattern: String,
    pub body_json: String,
    #[serde(default = "default_status")]
    pub status: u16,
    #[serde(default = "default_content_type")]
    pub content_type: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_status() -> u16 {
    200
}

fn default_content_type() -> String {
    "application/json".to_owned()
}

fn default_enabled() -> bool {
    true
}

impl MapLocalRule {
    pub fn new(url_pattern: impl Into<String>, body_json: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            url_pattern: url_pattern.into(),
            body_json: body_json.into(),
            status: default_status(),
            content_type: default_content_type(),
            enabled: true,
        }
    }

    pub fn matches(&self, url: &str) -> bool {
        self.enabled && url.contains(&self.url_pattern)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxyStatus {
    pub enabled: bool,
    pub port: u16,
    pub system_proxy_enabled: bool,
    pub captured: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_entry_has_request_metadata() {
        let entry = CapturedExchange::new("GET", "https://api.example.com/v1/users?page=1");
        assert_eq!(entry.method, "GET");
        assert_eq!(entry.host, "api.example.com");
        assert_eq!(entry.status, 0);
        assert!(entry.id.len() > 10);
    }

    #[test]
    fn classifies_api_traffic() {
        assert!(classify_api("https://x.com/api/users", ""));
        assert!(classify_api("https://x.com/data", "application/json; charset=utf-8"));
        assert!(classify_api("https://x.com/a.graphql", "text/plain"));
        assert!(!classify_api("https://x.com/logo.png", "image/png"));
        assert!(!classify_api("https://x.com/video.mp4", "video/mp4"));
    }

    #[test]
    fn filter_matches_all_dimensions() {
        let mut entry = CapturedExchange::new("POST", "https://api.example.com/v1/orders");
        entry.status = 201;
        entry.is_api = true;
        entry.response_body = r#"{"ok":true}"#.into();
        let filter = CaptureFilter {
            only_api: true,
            domain: Some("example.com".into()),
            method: Some("POST".into()),
            status: Some(201),
            keyword: Some("ok".into()),
        };
        assert!(filter.matches(&entry));
        assert!(!CaptureFilter { only_api: true, domain: Some("other".into()), ..Default::default() }.matches(&entry));
        assert!(!CaptureFilter { status: Some(200), ..Default::default() }.matches(&entry));
    }

    #[test]
    fn map_local_rule_matches_pattern() {
        let rule = MapLocalRule::new("/v1/users", r#"{"users":[]}"#);
        assert!(rule.matches("https://x.com/v1/users?page=1"));
        assert!(!rule.matches("https://x.com/v1/orders"));
        let disabled = MapLocalRule { enabled: false, ..rule };
        assert!(!disabled.matches("https://x.com/v1/users"));
    }
}
