//! 代码生成器：`RequestIR` → cURL / Python / JavaScript。

use std::fmt::Write as _;

use anyhow::Result;
use apiforge_core::{AuthIR, BodyIR, RequestIR};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodegenTarget {
    #[serde(alias = "curl", alias = "linux_curl")]
    Curl,
    #[serde(alias = "python-requests")]
    PythonRequests,
    #[serde(alias = "python-httpx")]
    PythonHttpx,
    #[serde(alias = "javascript-fetch", alias = "js_fetch")]
    JsFetch,
    #[serde(alias = "javascript-axios", alias = "js_axios")]
    JsAxios,
}

impl std::str::FromStr for CodegenTarget {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().replace('-', "_").as_str() {
            "curl" | "linux_curl" => Ok(Self::Curl),
            "python_requests" => Ok(Self::PythonRequests),
            "python_httpx" => Ok(Self::PythonHttpx),
            "js_fetch" | "javascript_fetch" | "fetch" => Ok(Self::JsFetch),
            "js_axios" | "javascript_axios" | "axios" => Ok(Self::JsAxios),
            other => Err(format!("unsupported codegen target: {other}")),
        }
    }
}

/// POSIX shell 单引号转义。
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn js_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{}\"", value.replace('"', "\\\"")))
}

fn url_with_query(ir: &RequestIR) -> String {
    let mut pairs = Vec::new();
    if let AuthIR::ApiKey { key, value, add_to } = &ir.auth {
        if add_to.eq_ignore_ascii_case("query") {
            pairs.push((key.clone(), value.clone()));
        }
    }
    pairs.extend(
        ir.query
            .iter()
            .filter(|item| item.enabled)
            .map(|item| (item.key.clone(), item.value.clone())),
    );
    if pairs.is_empty() {
        return ir.url.clone();
    }
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        serializer.append_pair(&key, &value);
    }
    let query = serializer.finish();
    if ir.url.contains('?') {
        format!("{}&{}", ir.url, query)
    } else {
        format!("{}?{}", ir.url, query)
    }
}

fn enabled_headers(ir: &RequestIR) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = ir
        .headers
        .iter()
        .filter(|item| item.enabled && !item.key.trim().is_empty())
        .map(|item| (item.key.clone(), item.value.clone()))
        .collect();
    match &ir.auth {
        AuthIR::Bearer { token } => {
            if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Authorization")) {
                headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
            }
        }
        AuthIR::ApiKey { key, value, add_to } if add_to.eq_ignore_ascii_case("header") => {
            if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(key)) {
                headers.push((key.clone(), value.clone()));
            }
        }
        _ => {}
    }
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Type")) {
        match &ir.body {
            BodyIR::Json(_) => headers.push(("Content-Type".to_owned(), "application/json".to_owned())),
            BodyIR::FormUrlEncoded(_) => {
                headers.push(("Content-Type".to_owned(), "application/x-www-form-urlencoded".to_owned()))
            }
            BodyIR::Raw { content_type, .. } if !content_type.trim().is_empty() => {
                headers.push(("Content-Type".to_owned(), content_type.clone()))
            }
            _ => {}
        }
    }
    headers
}

fn render_curl(ir: &RequestIR) -> String {
    let mut lines = vec![format!("curl -X {}", ir.method.to_ascii_uppercase())];
    lines.push(shell_quote(&url_with_query(ir)));
    if let AuthIR::Basic { username, password } = &ir.auth {
        lines.push(format!("-u {}", shell_quote(&format!("{username}:{password}"))));
    }
    for (key, value) in enabled_headers(ir) {
        lines.push(format!("-H {}", shell_quote(&format!("{key}: {value}"))));
    }
    match &ir.body {
        BodyIR::None | BodyIR::Multipart(_) => {}
        BodyIR::Json(content) | BodyIR::Raw { content, .. } => {
            if !content.is_empty() {
                lines.push(format!("-d {}", shell_quote(content)));
            }
        }
        BodyIR::Binary(path) => lines.push(format!("--data-binary {}", shell_quote(&format!("@{path}")))),
        BodyIR::FormUrlEncoded(items) => {
            for item in items.iter().filter(|i| i.enabled) {
                lines.push(format!("-d {}", shell_quote(&format!("{}={}", item.key, item.value))));
            }
        }
    }
    if !ir.options.verify_ssl {
        lines.push("-k".to_owned());
    }
    lines.join(" \\\n")
}

fn py_object(pairs: &[(String, String)], indent: &str) -> String {
    if pairs.is_empty() {
        return "{}".to_owned();
    }
    let mut out = String::from("{\n");
    for (key, value) in pairs {
        let _ = writeln!(out, "{indent}    {}: {},", js_string(key), js_string(value));
    }
    let _ = write!(out, "{indent}}}");
    out
}

fn py_body_argument(ir: &RequestIR, indent: &str) -> Option<String> {
    match &ir.body {
        BodyIR::None | BodyIR::Multipart(_) => None,
        BodyIR::Json(content) => {
            let value = serde_json::from_str::<serde_json::Value>(content)
                .unwrap_or_else(|_| serde_json::Value::String(content.clone()));
            let pretty = serde_json::to_string_pretty(&value).unwrap_or_else(|_| content.clone());
            Some(format!("json={pretty}"))
        }
        BodyIR::Raw { content, .. } => Some(format!("data={}", js_string(content))),
        BodyIR::Binary(path) => Some(format!("data=open({}, 'rb').read()", js_string(path))),
        BodyIR::FormUrlEncoded(items) => {
            let pairs: Vec<(String, String)> = items
                .iter()
                .filter(|i| i.enabled)
                .map(|i| (i.key.clone(), i.value.clone()))
                .collect();
            Some(format!("data={}", py_object(&pairs, indent)))
        }
    }
}

fn render_python(ir: &RequestIR, module: &str) -> String {
    let mut out = format!("import {module}\n\n");
    let _ = writeln!(out, "url = {}", js_string(&url_with_query(ir)));
    let headers = enabled_headers(ir);
    if !headers.is_empty() {
        let _ = writeln!(out, "headers = {}", py_object(&headers, ""));
    }
    let params: Vec<(String, String)> = ir
        .query
        .iter()
        .filter(|i| i.enabled)
        .map(|i| (i.key.clone(), i.value.clone()))
        .collect();
    if !params.is_empty() && url_with_query(ir) == ir.url {
        let _ = writeln!(out, "params = {}", py_object(&params, ""));
    }

    let _ = write!(out, "response = {module}.{}(", ir.method.to_ascii_lowercase());
    let mut args = vec!["url".to_owned()];
    if !headers.is_empty() {
        args.push("headers=headers".to_owned());
    }
    if !params.is_empty() && url_with_query(ir) == ir.url {
        args.push("params=params".to_owned());
    }
    if let Some(body) = py_body_argument(ir, "    ") {
        args.push(body);
    }
    match &ir.auth {
        AuthIR::Basic { username, password } => {
            args.push(format!("auth=({}, {})", js_string(username), js_string(password)));
        }
        AuthIR::Bearer { token } => {
            // Bearer 已通过 headers 输出，避免重复。
            let _ = token;
        }
        _ => {}
    }
    args.push(format!("timeout={}", ir.options.timeout_ms as f64 / 1000.0));
    if !ir.options.verify_ssl {
        args.push("verify=False".to_owned());
    }
    for (index, arg) in args.iter().enumerate() {
        if index == 0 {
            let _ = write!(out, "\n    {arg},");
        } else {
            let _ = write!(out, "\n    {arg},");
        }
    }
    out.push_str("\n)\n\nprint(response.status_code)\nprint(response.text)\n");
    out
}

fn js_object(pairs: &[(String, String)], indent: &str) -> String {
    if pairs.is_empty() {
        return "{}".to_owned();
    }
    let mut out = String::from("{\n");
    for (key, value) in pairs {
        let _ = writeln!(out, "{indent}    {}: {},", js_string(key), js_string(value));
    }
    let _ = write!(out, "{indent}}}");
    out
}

fn js_body_argument(ir: &RequestIR, indent: &str) -> Option<String> {
    match &ir.body {
        BodyIR::None | BodyIR::Multipart(_) => None,
        BodyIR::Json(content) => {
            let value = serde_json::from_str::<serde_json::Value>(content)
                .unwrap_or_else(|_| serde_json::Value::String(content.clone()));
            let pretty = serde_json::to_string_pretty(&value).unwrap_or_else(|_| content.clone());
            Some(format!("JSON.stringify({pretty})"))
        }
        BodyIR::Raw { content, .. } => Some(js_string(content)),
        BodyIR::Binary(path) => Some(format!("readFileSync({})", js_string(path))),
        BodyIR::FormUrlEncoded(items) => {
            let pairs: Vec<(String, String)> = items
                .iter()
                .filter(|i| i.enabled)
                .map(|i| (i.key.clone(), i.value.clone()))
                .collect();
            Some(format!("new URLSearchParams({})", js_object(&pairs, indent)))
        }
    }
}

fn render_js_fetch(ir: &RequestIR) -> String {
    let mut out = format!(
        "const response = await fetch({},\n{{\n  method: {},\n",
        js_string(&url_with_query(ir)),
        js_string(&ir.method.to_ascii_uppercase())
    );
    let headers = enabled_headers(ir);
    if !headers.is_empty() {
        let _ = writeln!(out, "  headers: {},", js_object(&headers, "  "));
    }
    if let Some(body) = js_body_argument(ir, "  ") {
        let _ = writeln!(out, "  body: {body},");
    }
    out.push_str("});\n\nconst text = await response.text();\nconsole.log(response.status, text);\n");
    out
}

fn render_js_axios(ir: &RequestIR) -> String {
    let mut out = String::from("import axios from \"axios\";\n\nconst response = await axios({\n");
    let _ = writeln!(out, "  method: {},", js_string(&ir.method.to_ascii_lowercase()));
    let _ = writeln!(out, "  url: {},", js_string(&url_with_query(ir)));
    let headers = enabled_headers(ir);
    if !headers.is_empty() {
        let _ = writeln!(out, "  headers: {},", js_object(&headers, "  "));
    }
    let params: Vec<(String, String)> = ir
        .query
        .iter()
        .filter(|i| i.enabled)
        .map(|i| (i.key.clone(), i.value.clone()))
        .collect();
    if !params.is_empty() && url_with_query(ir) == ir.url {
        let _ = writeln!(out, "  params: {},", js_object(&params, "  "));
    }
    if let Some(body) = js_body_argument(ir, "  ") {
        let _ = writeln!(out, "  data: {body},");
    }
    if let AuthIR::Basic { username, password } = &ir.auth {
        let _ = writeln!(
            out,
            "  auth: {{ username: {}, password: {} }},",
            js_string(username),
            js_string(password)
        );
    }
    out.push_str("});\n\nconsole.log(response.status, response.data);\n");
    out
}

pub fn generate_code(ir: &RequestIR, target: CodegenTarget) -> Result<String> {
    Ok(match target {
        CodegenTarget::Curl => render_curl(ir),
        CodegenTarget::PythonRequests => render_python(ir, "requests"),
        CodegenTarget::PythonHttpx => render_python(ir, "httpx"),
        CodegenTarget::JsFetch => render_js_fetch(ir),
        CodegenTarget::JsAxios => render_js_axios(ir),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiforge_core::KeyValueItem;

    fn sample_ir() -> RequestIR {
        let mut ir = RequestIR::default();
        ir.method = "POST".to_owned();
        ir.url = "https://api.example.com/v1/users".to_owned();
        ir.set_header("Content-Type", "application/json");
        ir.set_header("X-Token", "abc'def");
        ir.set_query("page", "2");
        ir.body = BodyIR::Json(r#"{"name":"张三"}"#.to_owned());
        ir.auth = AuthIR::Bearer { token: "t-1".to_owned() };
        ir.headers.push(KeyValueItem::new("Sec-Fetch-Site", "same-origin", false));
        ir
    }

    #[test]
    fn generates_shell_safe_curl() {
        let code = generate_code(&sample_ir(), CodegenTarget::Curl).unwrap();
        assert!(code.contains("curl -X POST"));
        assert!(code.contains("page=2"));
        assert!(code.contains("X-Token: abc'\\''def"));
        assert!(code.contains("Bearer t-1"));
        assert!(code.contains(r#"-d '{"name":"张三"}'"#));
        assert!(!code.contains("Sec-Fetch-Site"));
        assert!(code.contains(" \\\n"));
    }

    #[test]
    fn generates_python_requests_and_httpx() {
        let code = generate_code(&sample_ir(), CodegenTarget::PythonRequests).unwrap();
        assert!(code.contains("import requests"));
        assert!(code.contains("requests.post("));
        assert!(code.contains("\"name\": \"张三\""));
        assert!(code.contains("Bearer t-1"));
        let httpx = generate_code(&sample_ir(), CodegenTarget::PythonHttpx).unwrap();
        assert!(httpx.contains("import httpx"));
        assert!(httpx.contains("httpx.post("));
    }

    #[test]
    fn generates_js_fetch_and_axios() {
        let code = generate_code(&sample_ir(), CodegenTarget::JsFetch).unwrap();
        assert!(code.contains("await fetch("));
        assert!(code.contains("JSON.stringify("));
        assert!(code.contains("body:"));
        let axios = generate_code(&sample_ir(), CodegenTarget::JsAxios).unwrap();
        assert!(axios.contains("import axios"));
        assert!(axios.contains("method: \"post\""));
        assert!(axios.contains("data:"));
    }

    #[test]
    fn roundtrip_curl_and_python_and_js() {
        use crate::{parse_clipboard_text, CodegenTarget as ParseTarget};
        let original = sample_ir();
        for target in [
            CodegenTarget::Curl,
            CodegenTarget::PythonRequests,
            CodegenTarget::JsFetch,
            CodegenTarget::JsAxios,
        ] {
            let code = generate_code(&original, target).unwrap();
            let parsed = parse_clipboard_text(&code).unwrap_or_else(|e| panic!("{target:?}: {e}\n{code}"));
            assert_eq!(parsed.method, "POST", "target={target:?}");
            assert_eq!(parsed.url, original.url, "target={target:?}");
            assert_eq!(parsed.header_value("X-Token"), Some("abc'def"), "target={target:?}");
            assert_eq!(parsed.query[0].value, "2", "target={target:?}");
            if let BodyIR::Json(json) = &parsed.body {
                let value: serde_json::Value = serde_json::from_str(json).unwrap();
                assert_eq!(value["name"], "张三", "target={target:?}");
            } else {
                panic!("expected JSON body for {target:?}");
            }
            let _ = ParseTarget::Curl;
        }
    }
}
