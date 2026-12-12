//! Python `requests` / `httpx` 静态 AST 解析（不执行脚本）。

use anyhow::{anyhow, Result};
use apiforge_core::{AuthIR, BodyIR, KeyValueItem, MultipartItem, RequestIR};
use tree_sitter::{Node, Parser};

use crate::ast::{
    bindings, call_parts, collect_nodes, dict_pairs, node_text, resolve_node, scalar, string_literal,
};
use crate::denoise::denoise_headers;

fn json_scalar(value: &str) -> serde_json::Value {
    match value {
        "true" | "True" => serde_json::Value::Bool(true),
        "false" | "False" => serde_json::Value::Bool(false),
        "null" | "None" => serde_json::Value::Null,
        _ => serde_json::from_str(value).unwrap_or_else(|_| serde_json::Value::String(value.to_owned())),
    }
}

fn json_from_pairs(pairs: Vec<(String, String)>) -> String {
    let map: serde_json::Map<String, serde_json::Value> = pairs
        .into_iter()
        .map(|(k, v)| (k, json_scalar(&v)))
        .collect();
    serde_json::to_string(&serde_json::Value::Object(map)).unwrap_or_else(|_| "{}".to_owned())
}

fn is_supported_call(func: &str) -> bool {
    let name = func.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if func.contains("requests.") || func.contains("httpx.") || func.starts_with("session.") || func.starts_with("client.") {
        matches!(name.as_str(), "get" | "post" | "put" | "delete" | "patch" | "head" | "options" | "request")
    } else {
        false
    }
}

/// 提取一对 auth 元组，例如 `auth=("user", "pass")`。
fn auth_tuple(node: Node<'_>, source: &str) -> Option<AuthIR> {
    if node.kind() != "tuple" && node.kind() != "list" {
        return None;
    }
    let values: Vec<String> = crate::ast::children(node)
        .iter()
        .filter(|child| !matches!(child.kind(), "(" | ")" | "[" | "]" | ","))
        .map(|child| scalar(*child, source))
        .collect();
    if values.is_empty() {
        None
    } else {
        Some(AuthIR::Basic {
            username: values[0].clone(),
            password: values.get(1).cloned().unwrap_or_default(),
        })
    }
}

pub fn parse_python(text: &str) -> Result<RequestIR> {
    let mut parser = Parser::new();
    let language: tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
    parser.set_language(&language).map_err(|e| anyhow!("python grammar error: {e}"))?;
    let tree = parser.parse(text, None).ok_or_else(|| anyhow!("failed to parse Python"))?;
    let mut calls = Vec::new();
    collect_nodes(tree.root_node(), &["call"], &mut calls);

    let call = calls
        .into_iter()
        .find(|call| {
            let (func, _, _) = call_parts(*call, text);
            is_supported_call(&func)
        })
        .ok_or_else(|| anyhow!("no requests/httpx call found"))?;

    let (func, positional, keyword) = call_parts(call, text);
    let bindings = bindings(tree.root_node(), text);
    let mut ir = RequestIR::default();
    ir.name = "Python Request".to_owned();

    let method_name = func.rsplit('.').next().unwrap_or("get").to_ascii_uppercase();
    if method_name == "REQUEST" {
        ir.method = positional
            .first()
            .and_then(|node| string_literal(*node, text))
            .unwrap_or_else(|| "GET".to_owned())
            .to_uppercase();
    } else {
        ir.method = method_name;
    }

    let positional_offset = usize::from(func.rsplit('.').next().unwrap_or("get") == "request");
    let url_node = positional
        .get(positional_offset)
        .copied()
        .map(|node| resolve_node(node, &bindings, text));
    let url = url_node
        .and_then(|node| string_literal(node, text))
        .or_else(|| {
            keyword
                .iter()
                .find(|(name, _)| name == "url")
                .and_then(|(_, node)| string_literal(resolve_node(*node, &bindings, text), text))
        })
        .ok_or_else(|| anyhow!("Python call has no URL literal"))?;
    let (base, query) = crate::shared::split_url_query(&url);
    ir.url = base;
    ir.query = query;

    let find_kw = |name: &str| {
        keyword
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, node)| resolve_node(*node, &bindings, text))
    };

    if let Some(node) = find_kw("params") {
        if node.kind() == "dictionary" {
            ir.query.extend(
                dict_pairs(node, text)
                    .into_iter()
                    .map(|(k, v)| KeyValueItem::new(k, v, true)),
            );
        }
    }
    if let Some(node) = find_kw("headers") {
        if node.kind() == "dictionary" {
            ir.headers = dict_pairs(node, text)
                .into_iter()
                .map(|(k, v)| KeyValueItem::new(k, v, true))
                .collect();
        }
    }
    if let Some(node) = find_kw("json") {
        if node.kind() == "dictionary" {
            ir.body = BodyIR::Json(json_from_pairs(dict_pairs(node, text)));
            if !ir.headers.iter().any(|h| h.key.eq_ignore_ascii_case("Content-Type")) {
                ir.set_header("Content-Type", "application/json");
            }
        } else {
            ir.body = BodyIR::Json(scalar(node, text));
        }
    } else if let Some(node) = find_kw("data") {
        if node.kind() == "dictionary" {
            ir.body = BodyIR::FormUrlEncoded(
                dict_pairs(node, text)
                    .into_iter()
                    .map(|(k, v)| KeyValueItem::new(k, v, true))
                    .collect(),
            );
        } else {
            ir.body = BodyIR::Raw {
                content: scalar(node, text),
                content_type: ir
                    .header_value("Content-Type")
                    .unwrap_or("text/plain")
                    .to_owned(),
            };
        }
    } else if let Some(node) = find_kw("files") {
        if node.kind() == "dictionary" {
            ir.body = BodyIR::Multipart(
                dict_pairs(node, text)
                    .into_iter()
                    .map(|(k, v)| {
                        if v.starts_with('@') {
                            MultipartItem::file(k, v.trim_start_matches('@'))
                        } else {
                            MultipartItem::text(k, v)
                        }
                    })
                    .collect(),
            );
        }
    }

    if let Some(node) = find_kw("auth") {
        if let Some(auth) = auth_tuple(node, text) {
            ir.auth = auth;
        }
    }
    if let Some(node) = find_kw("timeout") {
        let seconds = scalar(node, text).parse::<f64>().unwrap_or(30.0);
        ir.options.timeout_ms = (seconds * 1000.0) as u64;
    }
    if let Some(node) = find_kw("verify") {
        if node_text(node, text).trim() == "False" {
            ir.options.verify_ssl = false;
        }
    }

    denoise_headers(&mut ir.headers);
    Ok(ir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_requests_post_with_dicts() {
        let code = r#"
import requests
resp = requests.post(
    "https://api.example.com/v1/users?page=2",
    json={"name": "张三", "age": 18, "active": True},
    headers={"Content-Type": "application/json", "X-Token": token},
    params={"trace": trace_id},
    auth=("u", "p"),
    timeout=5,
    verify=False,
)
"#;
        let ir = parse_python(code).unwrap();
        assert_eq!(ir.method, "POST");
        assert_eq!(ir.url, "https://api.example.com/v1/users");
        assert_eq!(ir.query.len(), 2);
        assert_eq!(ir.query[1].key, "trace");
        assert_eq!(ir.header_value("X-Token"), Some("{{token}}"));
        let BodyIR::Json(json) = &ir.body else { panic!("expected json") };
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(value["name"], "张三");
        assert_eq!(value["age"], 18);
        assert_eq!(value["active"], true);
        assert_eq!(ir.auth, AuthIR::Basic { username: "u".into(), password: "p".into() });
        assert_eq!(ir.options.timeout_ms, 5000);
        assert!(!ir.options.verify_ssl);
    }

    #[test]
    fn parses_httpx_get_and_request() {
        let ir = parse_python(r#"httpx.get("https://x.com/a", headers={"Accept": "application/json"})"#).unwrap();
        assert_eq!(ir.method, "GET");
        assert_eq!(ir.url, "https://x.com/a");

        let ir = parse_python(r#"requests.request("DELETE", f"https://x.com/{user_id}")"#).unwrap();
        assert_eq!(ir.method, "DELETE");
        assert_eq!(ir.url, "https://x.com/{{user_id}}");
    }

    #[test]
    fn rejects_code_without_http_calls() {
        assert!(parse_python("print('hello')").is_err());
    }
}
