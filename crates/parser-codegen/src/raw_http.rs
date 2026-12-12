//! 原始 HTTP 报文解析（从 DevTools “Copy as cURL” 之外的 raw 报文粘贴场景）。

use anyhow::{anyhow, Result};
use apiforge_core::{BodyIR, KeyValueItem, RequestIR};

use crate::denoise::denoise_headers;
use crate::shared::{infer_body, split_url_query};

pub fn parse_raw_http(text: &str) -> Result<RequestIR> {
    let normalized = text.replace("\r\n", "\n");
    let (head, body) = normalized
        .split_once("\n\n")
        .ok_or_else(|| anyhow!("raw HTTP request has no header/body separator"))?;
    let mut lines = head.lines();
    let request_line = lines.next().ok_or_else(|| anyhow!("empty raw HTTP request"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or_else(|| anyhow!("missing method"))?.to_uppercase();
    let path = parts.next().ok_or_else(|| anyhow!("missing request target"))?;
    let _version = parts.next();

    let mut ir = RequestIR::default();
    ir.name = path.to_owned();
    ir.method = method;

    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            ir.set_header(key.trim(), value.trim());
        }
    }

    let host = ir
        .header_value("Host")
        .ok_or_else(|| anyhow!("raw HTTP request has no Host header"))?
        .to_owned();
    let scheme = if host.ends_with(":443") { "https" } else { "http" };
    let full_url = format!("{scheme}://{host}{path}");
    let (base, query) = split_url_query(&full_url);
    ir.url = base;
    ir.query = query;
    ir.headers.retain(|h| !h.key.eq_ignore_ascii_case("Host"));

    if !body.is_empty() {
        let content_type = ir
            .header_value("Content-Type")
            .unwrap_or("")
            .to_ascii_lowercase();
        ir.body = if content_type.contains("application/json") {
            BodyIR::Json(body.to_owned())
        } else if content_type.contains("application/x-www-form-urlencoded") {
            BodyIR::FormUrlEncoded(
                url::form_urlencoded::parse(body.as_bytes())
                    .map(|(k, v)| KeyValueItem::new(k.into_owned(), v.into_owned(), true))
                    .collect(),
            )
        } else {
            infer_body(body)
        };
    }

    denoise_headers(&mut ir.headers);
    Ok(ir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_raw_http_request() {
        let raw = "POST /v1/orders?dry=1 HTTP/1.1\nHost: api.example.com\nContent-Type: application/json\nUser-Agent: TestAgent\nSec-Fetch-Site: same-site\n\n{\"id\":1}";
        let ir = parse_raw_http(raw).unwrap();
        assert_eq!(ir.method, "POST");
        assert_eq!(ir.url, "http://api.example.com/v1/orders");
        assert_eq!(ir.query, vec![KeyValueItem::new("dry", "1", true)]);
        assert_eq!(ir.body, BodyIR::Json(r#"{"id":1}"#.into()));
        assert_eq!(ir.header_value("User-Agent"), Some("TestAgent"));
        assert!(ir.header_value("Host").is_none());
        assert!(ir.headers.iter().any(|h| h.key == "Sec-Fetch-Site" && !h.enabled));
    }

    #[test]
    fn rejects_invalid_raw_request() {
        assert!(parse_raw_http("GET / HTTP/1.1\nHost: x").is_err());
        assert!(parse_raw_http("GET / HTTP/1.1\n\nbody").is_err());
    }
}
