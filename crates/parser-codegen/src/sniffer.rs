//! Smart Paste 输入嗅探器：按优先级识别剪贴板内容并分派解析器。

use std::sync::OnceLock;

use anyhow::{anyhow, Result};
use regex::Regex;
use apiforge_core::RequestIR;

use crate::{curl, js_ast, py_ast, raw_http, url_parse};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Curl,
    JavaScript,
    Python,
    RawHttp,
    Url,
    Unknown,
}

fn raw_http_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS)\s+\S+\s+HTTP/\d(?:\.\d)?")
            .unwrap()
    })
}

/// 嗅探输入类型。忽略首尾空白与 BOM。
pub fn sniff(text: &str) -> InputKind {
    let trimmed = text.trim().trim_start_matches('\u{feff}').trim_start();
    if trimmed == "curl" || trimmed.starts_with("curl ") || trimmed.starts_with("curl.exe ") {
        return InputKind::Curl;
    }
    if trimmed.starts_with("fetch(")
        || trimmed.contains("fetch(")
        || trimmed.contains("axios(")
        || trimmed.contains("axios.")
    {
        return InputKind::JavaScript;
    }
    if trimmed.contains("requests.")
        || trimmed.contains("httpx.")
        || trimmed.starts_with("import requests")
        || trimmed.starts_with("from requests")
    {
        return InputKind::Python;
    }
    if raw_http_re().is_match(trimmed) {
        return InputKind::RawHttp;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return InputKind::Url;
    }
    InputKind::Unknown
}

/// 将剪贴板文本解析为统一 `RequestIR`。
pub fn parse_clipboard_text(text: &str) -> Result<RequestIR> {
    match sniff(text) {
        InputKind::Curl => curl::parse_curl(text),
        InputKind::JavaScript => js_ast::parse_javascript(text),
        InputKind::Python => py_ast::parse_python(text),
        InputKind::RawHttp => raw_http::parse_raw_http(text),
        InputKind::Url => url_parse::parse_url(text),
        InputKind::Unknown => Err(anyhow!(
            "unrecognized input: expected cURL, fetch/axios, requests/httpx, raw HTTP or URL"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_all_supported_input_kinds() {
        assert_eq!(sniff("curl -X GET https://x.com"), InputKind::Curl);
        assert_eq!(sniff("fetch('https://x.com')"), InputKind::JavaScript);
        assert_eq!(sniff("import axios from 'axios';\naxios.get('https://x.com')"), InputKind::JavaScript);
        assert_eq!(sniff("requests.get('https://x.com')"), InputKind::Python);
        assert_eq!(sniff("GET / HTTP/1.1\nHost: x.com\n\n"), InputKind::RawHttp);
        assert_eq!(sniff("https://x.com/a?b=1"), InputKind::Url);
        assert_eq!(sniff("hello world"), InputKind::Unknown);
    }

    #[test]
    fn parses_from_sniffed_kind() {
        assert_eq!(parse_clipboard_text("curl https://x.com").unwrap().method, "GET");
        assert_eq!(parse_clipboard_text("requests.delete('https://x.com')").unwrap().method, "DELETE");
        assert_eq!(parse_clipboard_text("https://x.com?a=1").unwrap().query.len(), 1);
        assert!(parse_clipboard_text("???").is_err());
    }
}
