//! 串行链路变量提取器（JSONPath / Header / 整个 Body）。

use std::collections::HashMap;

use apiforge_core::{RequestIR, ResponseSnapshot, VariableExtractor};
use jsonpath_rust::JsonPath;
use serde_json::Value;

fn stringify(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn extract_one(kind: &VariableExtractor, response: &ResponseSnapshot) -> Option<String> {
    match kind {
        VariableExtractor::JsonPath { path, default, .. } => {
            let json: Value = serde_json::from_str(&response.body).ok()?;
            json.query(path)
                .ok()
                .and_then(|values| values.first().map(|value| stringify(value)))
                .or_else(|| default.clone())
        }
        VariableExtractor::Header { header, default, .. } => response
            .headers
            .iter()
            .find(|item| item.key.eq_ignore_ascii_case(header))
            .map(|item| item.value.clone())
            .or_else(|| default.clone()),
        VariableExtractor::Body { .. } => Some(response.body.clone()),
    }
}

/// 提取所有变量，返回 `变量名 -> 值`。
pub fn extract_all(
    extractors: &[VariableExtractor],
    response: &ResponseSnapshot,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for kind in extractors {
        let name = match kind {
            VariableExtractor::JsonPath { name, .. }
            | VariableExtractor::Header { name, .. }
            | VariableExtractor::Body { name } => name,
        };
        if let Some(value) = extract_one(kind, response) {
            out.insert(name.clone(), value);
        }
    }
    out
}

pub fn apply_all(
    extractors: &[VariableExtractor],
    response: &ResponseSnapshot,
    context: &mut HashMap<String, String>,
) {
    context.extend(extract_all(extractors, response));
}

/// 便于 Runner 对已渲染请求使用同一套提取逻辑。
pub fn extract_for_request(
    request: &RequestIR,
    response: &ResponseSnapshot,
    context: &mut HashMap<String, String>,
) {
    apply_all(&request.extractors, response, context);
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiforge_core::{KeyValueItem, ResponseMeta};

    fn response() -> ResponseSnapshot {
        ResponseSnapshot::new(
            ResponseMeta {
                status: 200,
                status_text: "OK".into(),
                headers: vec![KeyValueItem::new("X-Next", "/next/42", true)],
                content_type: "application/json".into(),
            },
            &RequestIR::default(),
            1,
            r#"{"token":"abc123","n":7}"#.into(),
        )
    }

    #[test]
    fn extracts_jsonpath_header_and_body() {
        let mut context = HashMap::new();
        apply_all(
            &[
                VariableExtractor::JsonPath { name: "tok".into(), path: "$.token".into(), default: None },
                VariableExtractor::JsonPath { name: "n".into(), path: "$.n".into(), default: None },
                VariableExtractor::Header { name: "next".into(), header: "X-Next".into(), default: None },
                VariableExtractor::Body { name: "raw".into() },
            ],
            &response(),
            &mut context,
        );
        assert_eq!(context.get("tok").unwrap(), "abc123");
        assert_eq!(context.get("n").unwrap(), "7");
        assert_eq!(context.get("next").unwrap(), "/next/42");
        assert!(context.get("raw").unwrap().contains("abc123"));
    }

    #[test]
    fn applies_defaults_for_missing_values() {
        let mut context = HashMap::new();
        apply_all(
            &[
                VariableExtractor::JsonPath {
                    name: "missing".into(),
                    path: "$.nope".into(),
                    default: Some("fallback".into()),
                },
                VariableExtractor::Header {
                    name: "missing_header".into(),
                    header: "X-Nope".into(),
                    default: Some("none".into()),
                },
            ],
            &response(),
            &mut context,
        );
        assert_eq!(context.get("missing").unwrap(), "fallback");
        assert_eq!(context.get("missing_header").unwrap(), "none");
    }
}
