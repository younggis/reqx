//! OpenAPI 3.0 / Swagger 2.0 / Postman Collection v2.1 导入器。
//!
//! 所有格式统一转换为 `ImportedNode` 目录树 + `RequestIR`，不含任何伪造示例数据。

use std::collections::BTreeMap;

use anyhow::{anyhow, Context, Result};
use apiforge_core::{
    AssertionRule, AuthIR, BodyIR, KeyValueItem, MultipartItem, RequestIR,
};
use openapiv3::{OpenAPI, Parameter, ReferenceOr, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecFormat {
    OpenApi3,
    Swagger2,
    Postman,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ImportedNode {
    Folder { name: String, children: Vec<ImportedNode> },
    Request { name: String, ir: RequestIR },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportResult {
    pub name: String,
    pub format: String,
    pub roots: Vec<ImportedNode>,
}

impl ImportResult {
    pub fn request_count(&self) -> usize {
        let mut count = 0;
        for node in &self.roots {
            count += count_requests(node);
        }
        count
    }
}

fn count_requests(node: &ImportedNode) -> usize {
    match node {
        ImportedNode::Request { .. } => 1,
        ImportedNode::Folder { children, .. } => children.iter().map(count_requests).sum(),
    }
}

/// 嗅探规范格式（同时兼容 JSON 与 YAML）。
pub fn detect_format(text: &str) -> Result<SpecFormat> {
    let value = parse_generic(text)?;
    if let Some(version) = value.get("openapi").and_then(Value::as_str) {
        if version.starts_with("3.") {
            return Ok(SpecFormat::OpenApi3);
        }
    }
    if value.get("swagger").and_then(Value::as_str) == Some("2.0") {
        return Ok(SpecFormat::Swagger2);
    }
    if value.get("item").is_some() && value.get("info").is_some() {
        return Ok(SpecFormat::Postman);
    }
    Err(anyhow!("unrecognized spec: expected OpenAPI 3, Swagger 2 or Postman v2.1"))
}

fn parse_generic(text: &str) -> Result<Value> {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return Ok(value);
    }
    let yaml: serde_yaml::Value =
        serde_yaml::from_str(text).context("failed to parse spec as JSON or YAML")?;
    serde_json::to_value(yaml).context("failed to convert YAML spec to JSON")
}

/// 统一导入入口。
pub fn import_spec(text: &str) -> Result<ImportResult> {
    match detect_format(text)? {
        SpecFormat::OpenApi3 => import_openapi3(text),
        SpecFormat::Swagger2 => import_swagger2(text),
        SpecFormat::Postman => import_postman(text),
    }
}

fn placeholder_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut chars = path.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            let mut name = String::new();
            while let Some(&next) = chars.peek() {
                chars.next();
                if next == '}' {
                    break;
                }
                name.push(next);
            }
            if !name.is_empty() {
                out.push_str("{{");
                out.push_str(&name);
                out.push_str("}}");
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn join_base(base: &str, path: &str) -> String {
    let path = placeholder_path(path);
    if base.is_empty() {
        return path;
    }
    let base = placeholder_path(base.trim_end_matches('/'));
    if path.starts_with("http://") || path.starts_with("https://") {
        return path;
    }
    format!("{base}{}", if path.starts_with('/') { path } else { format!("/{path}") })
}

fn json_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn success_assertion(codes: impl Iterator<Item = u16>) -> Option<AssertionRule> {
    codes
        .filter(|code| (200..300).contains(code))
        .min()
        .map(|expected| AssertionRule::StatusCode { expected })
}

fn split_url_query(url: &str) -> (String, Vec<KeyValueItem>) {
    let Some((base, query)) = url.split_once('?') else {
        return (url.to_owned(), Vec::new());
    };
    let items = url::form_urlencoded::parse(query.as_bytes())
        .map(|(key, value)| KeyValueItem::new(key.into_owned(), value.into_owned(), true))
        .collect();
    (base.to_owned(), items)
}

// ---------------------------------------------------------------------------
// OpenAPI 3.0
// ---------------------------------------------------------------------------

fn import_openapi3(text: &str) -> Result<ImportResult> {
    let api: OpenAPI = if text.trim_start().starts_with('{') {
        serde_json::from_str(text).context("failed to parse OpenAPI 3 JSON")?
    } else {
        serde_yaml::from_str(text).context("failed to parse OpenAPI 3 YAML")?
    };
    let base = api.servers.first().map(|server| server.url.clone()).unwrap_or_default();
    let name = api.info.title.clone();
    let mut tagged: BTreeMap<String, Vec<RequestIR>> = BTreeMap::new();
    let mut untagged = Vec::new();

    for (path, method, operation) in api.operations() {
        let mut ir = RequestIR::default();
        ir.name = operation
            .operation_id
            .clone()
            .or_else(|| operation.summary.clone())
            .unwrap_or_else(|| format!("{} {}", method.to_ascii_uppercase(), path));
        ir.method = method.to_ascii_uppercase();
        ir.url = join_base(&base, path);

        let server = operation.servers.first().or_else(|| api.servers.first());
        if let Some(server) = server {
            if server.url != base {
                ir.url = join_base(&server.url, path);
            }
        }

        for parameter in &operation.parameters {
            let ReferenceOr::Item(item) = parameter else { continue };
            let data = match item {
                Parameter::Query { parameter_data, .. }
                | Parameter::Header { parameter_data, .. }
                | Parameter::Path { parameter_data, .. }
                | Parameter::Cookie { parameter_data, .. } => parameter_data,
            };
            let value = data
                .example
                .as_ref()
                .map(json_string)
                .unwrap_or_else(|| format!("{{{{{}}}}}", data.name));
            match item {
                Parameter::Query { .. } => ir.set_query(&data.name, &value),
                Parameter::Header { .. } => ir.set_header(&data.name, &value),
                Parameter::Cookie { .. } => ir.set_header("Cookie", format!("{}={}", data.name, value)),
                Parameter::Path { .. } => {}
            }
        }

        if let Some(ReferenceOr::Item(body)) = &operation.request_body {
            // 优先 application/json，否则取第一个 media type。
            let selected = body
                .content
                .iter()
                .find(|(media, _)| media.contains("json"))
                .or_else(|| body.content.iter().next());
            if let Some((media_type, media)) = selected {
                ir.set_header("Content-Type", media_type.as_str());
                let example = media
                    .example
                    .clone()
                    .or_else(|| media.examples.values().find_map(|example| match example {
                        ReferenceOr::Item(item) => item.value.clone(),
                        ReferenceOr::Reference { .. } => None,
                    }));
                if let Some(example) = example {
                    ir.body = if media_type.contains("json") {
                        BodyIR::Json(serde_json::to_string(&example)?)
                    } else {
                        BodyIR::Raw {
                            content: json_string(&example),
                            content_type: media_type.clone(),
                        }
                    };
                }
            }
        }

        if let Some(rule) = success_assertion(operation.responses.responses.keys().filter_map(
            |code| match code {
                StatusCode::Code(value) => Some(*value),
                _ => None,
            },
        )) {
            ir.assertions.push(rule);
        }

        if let Some(tag) = operation.tags.first() {
            tagged.entry(tag.clone()).or_default().push(ir);
        } else {
            untagged.push(ir);
        }
    }

    let mut roots = Vec::new();
    for (tag, requests) in tagged {
        roots.push(ImportedNode::Folder {
            name: tag,
            children: requests
                .into_iter()
                .map(|ir| ImportedNode::Request { name: ir.name.clone(), ir })
                .collect(),
        });
    }
    roots.extend(untagged.into_iter().map(|ir| ImportedNode::Request {
        name: ir.name.clone(),
        ir,
    }));
    Ok(ImportResult { name, format: "openapi3".to_owned(), roots })
}

// ---------------------------------------------------------------------------
// Swagger 2.0
// ---------------------------------------------------------------------------

fn swagger_base(value: &Value) -> String {
    let host = value.get("host").and_then(Value::as_str).unwrap_or("");
    if host.is_empty() {
        return String::new();
    }
    let scheme = value
        .get("schemes")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_str)
        .unwrap_or("https");
    let base_path = value.get("basePath").and_then(Value::as_str).unwrap_or("");
    format!("{scheme}://{host}{base_path}")
}

fn import_swagger2(text: &str) -> Result<ImportResult> {
    let value = parse_generic(text)?;
    let base = swagger_base(&value);
    let name = value
        .get("info")
        .and_then(|info| info.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("Swagger Import")
        .to_owned();
    let mut roots = Vec::new();
    let Some(paths) = value.get("paths").and_then(Value::as_object) else {
        return Ok(ImportResult { name, format: "swagger2".to_owned(), roots });
    };

    for (path, item) in paths {
        let Some(operations) = item.as_object() else { continue };
        for (method, operation) in operations {
            let method_name = method.to_ascii_uppercase();
            if !matches!(method_name.as_str(), "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS") {
                continue;
            }
            let mut ir = RequestIR::default();
            ir.name = operation
                .get("operationId")
                .and_then(Value::as_str)
                .or_else(|| operation.get("summary").and_then(Value::as_str))
                .unwrap_or(path)
                .to_owned();
            ir.method = method_name;
            ir.url = join_base(&base, path);

            if let Some(params) = operation.get("parameters").and_then(Value::as_array) {
                for param in params {
                    let Some(key) = param.get("name").and_then(Value::as_str) else { continue };
                    let example = param.get("x-example").or_else(|| param.get("default"));
                    let value = example.map(json_string).unwrap_or_else(|| format!("{{{{{key}}}}}"));
                    match param.get("in").and_then(Value::as_str) {
                        Some("query") => ir.set_query(key, value),
                        Some("header") => ir.set_header(key, value),
                        Some("body") => {
                            if let Some(example) = param.pointer("/schema/example") {
                                ir.body = BodyIR::Json(serde_json::to_string(example)?);
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Some(content_type) = operation
                .get("consumes")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(Value::as_str)
            {
                ir.set_header("Content-Type", content_type);
            }
            if let Some(codes) = operation.get("responses").and_then(Value::as_object) {
                if let Some(rule) = success_assertion(codes.keys().filter_map(|code| code.parse::<u16>().ok())) {
                    ir.assertions.push(rule);
                }
            }
            roots.push(ImportedNode::Request { name: ir.name.clone(), ir });
        }
    }
    Ok(ImportResult { name, format: "swagger2".to_owned(), roots })
}

// ---------------------------------------------------------------------------
// Postman Collection v2.1
// ---------------------------------------------------------------------------

fn postman_url(raw: &Value) -> String {
    if let Some(text) = raw.as_str() {
        return text.trim().to_owned();
    }
    let Some(object) = raw.as_object() else { return String::new() };
    if let Some(text) = object.get("raw").and_then(Value::as_str) {
        return text.to_owned();
    }
    let protocol = object.get("protocol").and_then(Value::as_str).unwrap_or("https");
    let host: Vec<String> = object
        .get("host")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(json_string).collect())
        .unwrap_or_default();
    let path: Vec<String> = object
        .get("path")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(json_string).collect())
        .unwrap_or_default();
    let mut url = format!("{protocol}://{}/{}", host.join("."), path.join("/"));
    if let Some(query) = object.get("query").and_then(Value::as_array) {
        let pairs: Vec<(String, String)> = query
            .iter()
            .filter_map(|item| {
                let key = item.get("key")?.as_str()?;
                let value = item.get("value").map(json_string).unwrap_or_default();
                Some((key.to_owned(), value))
            })
            .collect();
        if !pairs.is_empty() {
            let mut serializer = url::form_urlencoded::Serializer::new(String::new());
            for (key, value) in pairs {
                serializer.append_pair(&key, &value);
            }
            url.push('?');
            url.push_str(&serializer.finish());
        }
    }
    url
}

fn import_postman(text: &str) -> Result<ImportResult> {
    let collection: Value = serde_json::from_str(text).context("Postman collections must be JSON")?;
    let name = collection
        .pointer("/info/name")
        .and_then(Value::as_str)
        .unwrap_or("Postman Import")
        .to_owned();
    let items = collection
        .get("item")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut roots = Vec::new();
    for item in &items {
        if let Some(node) = postman_node(item)? {
            roots.push(node);
        }
    }
    Ok(ImportResult { name, format: "postman_v21".to_owned(), roots })
}

fn postman_node(item: &Value) -> Result<Option<ImportedNode>> {
    if let Some(children) = item.get("item").and_then(Value::as_array) {
        let mut converted = Vec::new();
        for child in children {
            if let Some(node) = postman_node(child)? {
                converted.push(node);
            }
        }
        return Ok(Some(ImportedNode::Folder {
            name: item.get("name").and_then(Value::as_str).unwrap_or("Folder").to_owned(),
            children: converted,
        }));
    }
    let Some(request) = item.get("request") else { return Ok(None) };
    let mut ir = RequestIR::default();
    ir.name = item.get("name").and_then(Value::as_str).unwrap_or("Request").to_owned();
    ir.method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .to_ascii_uppercase();

    let raw_url = request.get("url").cloned().unwrap_or(Value::Null);
    let full_url = postman_url(&raw_url);
    let (base, query) = split_url_query(&full_url);
    ir.url = base;
    ir.query = query;

    if let Some(headers) = request.get("header").and_then(Value::as_array) {
        for header in headers {
            let Some(key) = header.get("key").and_then(Value::as_str) else { continue };
            let value = header.get("value").and_then(Value::as_str).unwrap_or("");
            let enabled = !header.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            let item = KeyValueItem { key: key.to_owned(), value: value.to_owned(), enabled, description: None };
            if let Some(existing) = ir.headers.iter_mut().find(|h| h.key == key) {
                *existing = item;
            } else {
                ir.headers.push(item);
            }
        }
    }

    if let Some(body) = request.get("body") {
        match body.get("mode").and_then(Value::as_str) {
            Some("raw") => {
                let raw = body.get("raw").and_then(Value::as_str).unwrap_or("");
                let language = body
                    .pointer("/options/raw/language")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if language.eq_ignore_ascii_case("json")
                    || serde_json::from_str::<Value>(raw).is_ok()
                {
                    ir.body = BodyIR::Json(raw.to_owned());
                } else {
                    ir.body = BodyIR::Raw {
                        content: raw.to_owned(),
                        content_type: body
                            .get("options")
                            .and_then(|o| o.get("raw"))
                            .and_then(|r| r.get("language"))
                            .and_then(Value::as_str)
                            .unwrap_or("text/plain")
                            .to_owned(),
                    };
                }
            }
            Some("urlencoded") => {
                if let Some(items) = body.get("urlencoded").and_then(Value::as_array) {
                    ir.body = BodyIR::FormUrlEncoded(
                        items
                            .iter()
                            .filter_map(|entry| {
                                let key = entry.get("key")?.as_str()?;
                                let value = entry.get("value").map(json_string).unwrap_or_default();
                                let enabled = !entry.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                                Some(KeyValueItem::new(key, value, enabled))
                            })
                            .collect(),
                    );
                }
            }
            Some("formdata") => {
                if let Some(items) = body.get("formdata").and_then(Value::as_array) {
                    ir.body = BodyIR::Multipart(
                        items
                            .iter()
                            .filter_map(|entry| {
                                let key = entry.get("key")?.as_str()?;
                                let is_file = entry.get("type").and_then(Value::as_str) == Some("file");
                                let value = entry.get("src").or_else(|| entry.get("value")).map(json_string).unwrap_or_default();
                                let mut part = if is_file {
                                    MultipartItem::file(key, value)
                                } else {
                                    MultipartItem::text(key, value)
                                };
                                part.enabled = !entry.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                                Some(part)
                            })
                            .collect(),
                    );
                }
            }
            _ => {}
        }
    }

    if let Some(auth) = request.get("auth") {
        let auth_type = auth.get("type").and_then(Value::as_str).unwrap_or("");
        let entries = auth.get(auth_type).and_then(Value::as_array);
        let find = |key: &str| {
            entries.and_then(|list| {
                list.iter()
                    .find(|entry| entry.get("key").and_then(Value::as_str) == Some(key))
                    .and_then(|entry| entry.get("value").and_then(Value::as_str))
                    .map(str::to_owned)
            })
        };
        ir.auth = match auth_type {
            "bearer" => AuthIR::Bearer { token: find("token").unwrap_or_default() },
            "basic" => AuthIR::Basic {
                username: find("username").unwrap_or_default(),
                password: find("password").unwrap_or_default(),
            },
            "apikey" => AuthIR::ApiKey {
                key: find("key").unwrap_or_default(),
                value: find("value").unwrap_or_default(),
                add_to: find("in").unwrap_or_else(|| "header".to_owned()),
            },
            _ => AuthIR::None,
        };
    }

    Ok(Some(ImportedNode::Request { name: ir.name.clone(), ir }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_spec_formats() {
        assert_eq!(detect_format(r#"{"openapi":"3.0.3","info":{},"paths":{}}"#).unwrap(), SpecFormat::OpenApi3);
        assert_eq!(detect_format(r#"{"swagger":"2.0","info":{},"paths":{}}"#).unwrap(), SpecFormat::Swagger2);
        assert_eq!(detect_format(r#"{"info":{"name":"P"},"item":[]}"#).unwrap(), SpecFormat::Postman);
        assert!(detect_format("hello").is_err());
    }

    #[test]
    fn imports_openapi3_yaml_with_tags_and_examples() {
        let spec = r#"
openapi: 3.0.3
info:
  title: Pet Store
  version: 1.0.0
servers:
  - url: https://api.example.com/v1
paths:
  /pets/{petId}:
    get:
      tags: [Pets]
      operationId: getPet
      parameters:
        - name: petId
          in: path
          required: true
          schema: { type: string }
        - name: verbose
          in: query
          schema: { type: boolean }
          example: true
      responses:
        '200': { description: OK }
  /pets:
    post:
      tags: [Pets]
      summary: Create pet
      requestBody:
        content:
          application/json:
            example:
              name: Rex
      responses:
        '201': { description: Created }
"#;
        let result = import_spec(spec).unwrap();
        assert_eq!(result.name, "Pet Store");
        assert_eq!(result.format, "openapi3");
        assert_eq!(result.request_count(), 2);
        let ImportedNode::Folder { name, children } = &result.roots[0] else { panic!("expected folder") };
        assert_eq!(name, "Pets");
        let get = &children[0];
        let ImportedNode::Request { ir, .. } = get else { panic!("expected request") };
        assert_eq!(ir.method, "GET");
        assert_eq!(ir.url, "https://api.example.com/v1/pets/{{petId}}");
        assert_eq!(ir.query[0].key, "verbose");
        assert_eq!(ir.query[0].value, "true");
        assert_eq!(ir.assertions, vec![AssertionRule::StatusCode { expected: 200 }]);

        let ImportedNode::Request { ir: post, .. } = &children[1] else { panic!("expected request") };
        assert_eq!(post.method, "POST");
        assert_eq!(post.header_value("Content-Type"), Some("application/json"));
        assert_eq!(post.body, BodyIR::Json(r#"{"name":"Rex"}"#.into()));
        assert_eq!(post.assertions, vec![AssertionRule::StatusCode { expected: 201 }]);
    }

    #[test]
    fn imports_swagger2_json() {
        let spec = r#"{
          "swagger":"2.0",
          "info":{"title":"Legacy API","version":"1"},
          "host":"old.example.com",
          "basePath":"/api",
          "schemes":["https"],
          "paths":{
            "/users":{
              "get":{
                "operationId":"listUsers",
                "parameters":[{"name":"page","in":"query","default":1}],
                "responses":{"200":{"description":"OK"}}
              }
            }
          }
        }"#;
        let result = import_spec(spec).unwrap();
        assert_eq!(result.format, "swagger2");
        assert_eq!(result.request_count(), 1);
        let ImportedNode::Request { ir, .. } = &result.roots[0] else { panic!("expected request") };
        assert_eq!(ir.url, "https://old.example.com/api/users");
        assert_eq!(ir.query[0].value, "1");
        assert_eq!(ir.assertions, vec![AssertionRule::StatusCode { expected: 200 }]);
    }

    #[test]
    fn imports_postman_collection_with_folder_and_auth() {
        let spec = r#"{
          "info":{"name":"My API","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
          "item":[{
            "name":"Auth",
            "item":[{
              "name":"Login",
              "request":{
                "method":"POST",
                "header":[{"key":"X-Client","value":"app","disabled":false},{"key":"Sec-Fetch-Site","value":"same-origin","disabled":true}],
                "auth":{"type":"bearer","bearer":[{"key":"token","value":"t-1","type":"string"}]},
                "body":{"mode":"raw","raw":"{\"user\":\"a\"}","options":{"raw":{"language":"json"}}},
                "url":{"raw":"https://x.com/login?trace=1","protocol":"https","host":["x","com"],"path":["login"],"query":[{"key":"trace","value":"1"}]}
              }
            }]
          }]
        }"#;
        let result = import_spec(spec).unwrap();
        assert_eq!(result.name, "My API");
        assert_eq!(result.format, "postman_v21");
        let ImportedNode::Folder { name, children } = &result.roots[0] else { panic!("expected folder") };
        assert_eq!(name, "Auth");
        let ImportedNode::Request { ir, .. } = &children[0] else { panic!("expected request") };
        assert_eq!(ir.method, "POST");
        assert_eq!(ir.url, "https://x.com/login");
        assert_eq!(ir.query[0].value, "1");
        assert_eq!(ir.auth, AuthIR::Bearer { token: "t-1".into() });
        assert_eq!(ir.body, BodyIR::Json(r#"{"user":"a"}"#.into()));
        assert_eq!(ir.headers.len(), 2);
        assert!(ir.headers[0].enabled);
        assert!(!ir.headers[1].enabled);
    }
}
