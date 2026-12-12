//! JavaScript `fetch` / `axios` 静态 AST 解析（不执行脚本）。

use anyhow::{anyhow, Result};
use apiforge_core::{AuthIR, BodyIR, KeyValueItem, RequestIR};
use tree_sitter::{Node, Parser};

use crate::ast::{
    bindings, call_parts, children, collect_nodes, dict_pairs, node_text, resolve_node, scalar,
    string_literal,
};
use crate::denoise::denoise_headers;

fn object_entries<'tree>(node: Node<'tree>, source: &str) -> Vec<(String, Node<'tree>)> {
    children(node)
        .into_iter()
        .filter(|child| child.kind() == "pair")
        .filter_map(|child| {
            let key_node = child.child_by_field_name("key")?;
            let value_node = child.child_by_field_name("value")?;
            let key = string_literal(key_node, source).unwrap_or_else(|| node_text(key_node, source));
            Some((key, value_node))
        })
        .collect()
}

fn entry<'tree>(node: Node<'tree>, source: &str, name: &str) -> Option<Node<'tree>> {
    object_entries(node, source)
        .into_iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

fn json_pairs_to_string(pairs: Vec<(String, String)>) -> String {
    let map: serde_json::Map<String, serde_json::Value> = pairs
        .into_iter()
        .map(|(k, v)| {
            let parsed = serde_json::from_str::<serde_json::Value>(&v)
                .unwrap_or_else(|_| serde_json::Value::String(v));
            (k, parsed)
        })
        .collect();
    serde_json::to_string(&serde_json::Value::Object(map)).unwrap_or_else(|_| "{}".to_owned())
}

/// 从字面量 / 对象 / `JSON.stringify(...)` 中提取请求体。
fn body_from_node(node: Node<'_>, source: &str, content_type: &str) -> BodyIR {
    if node.kind() == "object" {
        return BodyIR::Json(json_pairs_to_string(dict_pairs(node, source)));
    }
    if node.kind() == "call_expression" {
        let (func, positional, _) = call_parts(node, source);
        if func.replace(' ', "").ends_with("JSON.stringify") {
            if let Some(object) = positional.first() {
                if object.kind() == "object" {
                    return BodyIR::Json(json_pairs_to_string(dict_pairs(*object, source)));
                }
            }
        }
    }
    let content = scalar(node, source);
    if content_type.contains("application/x-www-form-urlencoded") {
        return BodyIR::FormUrlEncoded(
            url::form_urlencoded::parse(content.as_bytes())
                .map(|(k, v)| KeyValueItem::new(k.into_owned(), v.into_owned(), true))
                .collect(),
        );
    }
    if (content.trim_start().starts_with('{') || content.trim_start().starts_with('['))
        && serde_json::from_str::<serde_json::Value>(content.trim()).is_ok()
    {
        return BodyIR::Json(content);
    }
    BodyIR::Raw {
        content,
        content_type: if content_type.is_empty() { "text/plain".to_owned() } else { content_type.to_owned() },
    }
}

fn apply_headers(ir: &mut RequestIR, node: Node<'_>, source: &str) {
    if node.kind() != "object" {
        return;
    }
    for (key, value) in dict_pairs(node, source) {
        ir.set_header(key, value);
    }
}

fn apply_params(ir: &mut RequestIR, node: Node<'_>, source: &str) {
    if node.kind() != "object" {
        return;
    }
    for (key, value) in dict_pairs(node, source) {
        ir.set_query(key, value);
    }
}

/// 将配置对象中的 method/url/headers/body/params 应用到 IR。
fn apply_config(ir: &mut RequestIR, config: Node<'_>, source: &str) -> Result<()> {
    if let Some(url) = entry(config, source, "url") {
        let url = string_literal(url, source).ok_or_else(|| anyhow!("dynamic axios URL cannot be parsed"))?;
        let (base, query) = crate::shared::split_url_query(&url);
        ir.url = base;
        ir.query = query;
    }
    if let Some(method) = entry(config, source, "method") {
        ir.method = scalar(method, source).to_uppercase();
    }
    if let Some(headers) = entry(config, source, "headers") {
        apply_headers(ir, headers, source);
    }
    if let Some(params) = entry(config, source, "params") {
        apply_params(ir, params, source);
    }
    if let Some(body) = entry(config, source, "data").or_else(|| entry(config, source, "body")) {
        let content_type = ir.header_value("Content-Type").unwrap_or("").to_owned();
        ir.body = body_from_node(body, source, &content_type);
    }
    if let Some(auth) = entry(config, source, "auth") {
        if auth.kind() == "array" {
            let values: Vec<String> = children(auth)
                .into_iter()
                .filter(|child| !matches!(child.kind(), "[" | "]" | ","))
                .map(|child| scalar(child, source))
                .collect();
            if !values.is_empty() {
                ir.auth = AuthIR::Basic {
                    username: values[0].clone(),
                    password: values.get(1).cloned().unwrap_or_default(),
                };
            }
        }
    }
    Ok(())
}

pub fn parse_javascript(text: &str) -> Result<RequestIR> {
    let mut parser = Parser::new();
    let language: tree_sitter::Language = tree_sitter_javascript::LANGUAGE.into();
    parser.set_language(&language).map_err(|e| anyhow!("javascript grammar error: {e}"))?;
    let tree = parser.parse(text, None).ok_or_else(|| anyhow!("failed to parse JavaScript"))?;
    let mut calls = Vec::new();
    collect_nodes(tree.root_node(), &["call_expression"], &mut calls);

    let call = calls.into_iter().find(|call| {
        let (func, _, _) = call_parts(*call, text);
        let name = func.replace(' ', "");
        name == "fetch" || name.starts_with("axios") || name.ends_with(".fetch")
    }).ok_or_else(|| anyhow!("no fetch/axios call found"))?;

    let (func, positional, _) = call_parts(call, text);
    let func = func.replace(' ', "");
    let bindings = bindings(tree.root_node(), text);
    let mut ir = RequestIR::default();
    ir.name = "JavaScript Request".to_owned();

    if func == "fetch" || func.ends_with(".fetch") {
        let url_node = positional.first().ok_or_else(|| anyhow!("fetch() has no URL"))?;
        let url_node = resolve_node(*url_node, &bindings, text);
        let url = string_literal(url_node, text).ok_or_else(|| anyhow!("fetch URL is not a literal"))?;
        let (base, query) = crate::shared::split_url_query(&url);
        ir.url = base;
        ir.query = query;

        if let Some(options) = positional.get(1) {
            let options = resolve_node(*options, &bindings, text);
            if options.kind() == "object" {
                if let Some(method) = entry(options, text, "method") {
                    ir.method = scalar(method, text).to_uppercase();
                }
                if let Some(headers) = entry(options, text, "headers") {
                    apply_headers(&mut ir, headers, text);
                }
                if let Some(body) = entry(options, text, "body") {
                    let content_type = ir.header_value("Content-Type").unwrap_or("").to_owned();
                    ir.body = body_from_node(body, text, &content_type);
                }
            }
        }
        if !matches!(ir.body, BodyIR::None) && ir.method == "GET" {
            ir.method = "POST".to_owned();
        }
    } else if func == "axios" {
        let config = positional.first().ok_or_else(|| anyhow!("axios() has no config object"))?;
        apply_config(&mut ir, resolve_node(*config, &bindings, text), text)?;
    } else {
        let method = func
            .rsplit('.')
            .next()
            .unwrap_or("get")
            .to_ascii_uppercase();
        ir.method = method.clone();
        let url_node = positional.first().ok_or_else(|| anyhow!("axios call has no URL"))?;
        let url_node = resolve_node(*url_node, &bindings, text);
        let url = string_literal(url_node, text).ok_or_else(|| anyhow!("axios URL is not a literal"))?;
        let (base, query) = crate::shared::split_url_query(&url);
        ir.url = base;
        ir.query = query;

        let config_index = if matches!(method.as_str(), "POST" | "PUT" | "PATCH") { 2 } else { 1 };
        if matches!(method.as_str(), "POST" | "PUT" | "PATCH") {
            if let Some(data) = positional.get(1) {
                let content_type = ir.header_value("Content-Type").unwrap_or("").to_owned();
                ir.body = body_from_node(resolve_node(*data, &bindings, text), text, &content_type);
            }
        }
        if let Some(config) = positional.get(config_index) {
            let config = resolve_node(*config, &bindings, text);
            if config.kind() == "object" {
                if let Some(headers) = entry(config, text, "headers") {
                    apply_headers(&mut ir, headers, text);
                }
                if let Some(params) = entry(config, text, "params") {
                    apply_params(&mut ir, params, text);
                }
            }
        }
    }

    if !ir.url.contains("://") && !ir.url.starts_with('/') {
        return Err(anyhow!("JavaScript call has no static URL"));
    }
    denoise_headers(&mut ir.headers);
    Ok(ir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fetch_with_object_body() {
        let code = r#"
const resp = await fetch("https://api.example.com/v1/users?page=2", {
  method: "POST",
  headers: { "Content-Type": "application/json", "X-Token": token },
  body: JSON.stringify({ name: "张三", age: 18 }),
});
"#;
        let ir = parse_javascript(code).unwrap();
        assert_eq!(ir.method, "POST");
        assert_eq!(ir.url, "https://api.example.com/v1/users");
        assert_eq!(ir.query.len(), 1);
        assert_eq!(ir.header_value("X-Token"), Some("{{token}}"));
        let BodyIR::Json(json) = &ir.body else { panic!("expected json") };
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(value["name"], "张三");
        assert_eq!(value["age"], 18);
    }

    #[test]
    fn parses_axios_shortcut_and_config() {
        let ir = parse_javascript(
            r#"axios.post("https://x.com/a", {a: 1}, { headers: { "X-A": "b" }, params: { q: "v" } })"#,
        )
        .unwrap();
        assert_eq!(ir.method, "POST");
        assert_eq!(ir.url, "https://x.com/a");
        assert_eq!(ir.header_value("X-A"), Some("b"));
        assert_eq!(ir.query[0].value, "v");
        assert_eq!(ir.body, BodyIR::Json(r#"{"a":1}"#.into()));

        let ir = parse_javascript(
            r#"axios({ method: "put", url: "https://x.com/b", data: "hello", auth: ["u", "p"] })"#,
        )
        .unwrap();
        assert_eq!(ir.method, "PUT");
        assert_eq!(ir.body, BodyIR::Raw { content: "hello".into(), content_type: "text/plain".into() });
        assert_eq!(ir.auth, AuthIR::Basic { username: "u".into(), password: "p".into() });
    }

    #[test]
    fn parses_template_string_url_and_rejects_dynamic() {
        let ir = parse_javascript("fetch(`https://x.com/${userId}/detail`)").unwrap();
        assert_eq!(ir.url, "https://x.com/{{userId}}/detail");
        assert!(parse_javascript("fetch(getUrl())").is_err());
    }
}
