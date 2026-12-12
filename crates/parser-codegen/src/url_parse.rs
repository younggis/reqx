//! 以 http(s):// 开头的裸 URL 解析。

use anyhow::{anyhow, Result};
use apiforge_core::RequestIR;

use crate::shared::split_url_query;

pub fn parse_url(text: &str) -> Result<RequestIR> {
    let url = text.trim();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(anyhow!("not an http(s) URL"));
    }
    let (base, query) = split_url_query(url);
    let mut ir = RequestIR::default();
    ir.name = base.clone();
    ir.url = base;
    ir.query = query;
    Ok(ir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_url_into_query_table() {
        let ir = parse_url("https://example.com/api?q=a+b&page=2").unwrap();
        assert_eq!(ir.method, "GET");
        assert_eq!(ir.url, "https://example.com/api");
        assert_eq!(ir.query.len(), 2);
        assert_eq!(ir.query[0].value, "a b");
    }

    #[test]
    fn rejects_non_url() {
        assert!(parse_url("ftp://x.com").is_err());
    }
}
