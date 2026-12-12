//! 解析器共享工具。

use apiforge_core::KeyValueItem;

/// 将 URL 拆成基础 URL + Query 表格（保留 `{{var}}` 占位符，解码百分号转义）。
pub fn split_url_query(url: &str) -> (String, Vec<KeyValueItem>) {
    let Some((base, query)) = url.split_once('?') else {
        return (url.to_owned(), Vec::new());
    };
    let items = url::form_urlencoded::parse(query.as_bytes())
        .map(|(key, value)| KeyValueItem::new(key.into_owned(), value.into_owned(), true))
        .collect();
    (base.to_owned(), items)
}

/// 根据内容推断请求体类型。
pub fn infer_body(content: &str) -> apiforge_core::BodyIR {
    use apiforge_core::BodyIR;
    let trimmed = content.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if serde_json::from_str::<serde_json::Value>(trimmed).is_ok() {
            return BodyIR::Json(trimmed.to_owned());
        }
    }
    if !trimmed.is_empty()
        && trimmed.contains('=')
        && !trimmed.contains('\n')
        && trimmed.split('&').all(|p| p.contains('='))
    {
        return BodyIR::FormUrlEncoded(
            url::form_urlencoded::parse(trimmed.as_bytes())
                .map(|(k, v)| KeyValueItem::new(k.into_owned(), v.into_owned(), true))
                .collect(),
        );
    }
    BodyIR::Raw {
        content: content.to_owned(),
        content_type: "text/plain".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_decodes_query() {
        let (base, query) = split_url_query("https://x.com/a?q=hello%20world&page=2");
        assert_eq!(base, "https://x.com/a");
        assert_eq!(query.len(), 2);
        assert_eq!(query[0].value, "hello world");
    }

    #[test]
    fn leaves_url_without_query_untouched() {
        let (base, query) = split_url_query("https://x.com/a");
        assert_eq!(base, "https://x.com/a");
        assert!(query.is_empty());
    }
}
