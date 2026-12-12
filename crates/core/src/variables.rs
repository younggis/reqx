//! 动态变量引擎：内置变量 + 环境变量渲染，发送前统一作用于 `RequestIR`。

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use uuid::Uuid;

use crate::model::{BodyIR, KeyValueItem, MultipartItem, RequestIR};

fn placeholder_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{\s*([^{}]+?)\s*\}\}").unwrap())
}

fn random_u64() -> u64 {
    Uuid::new_v4().as_u128() as u64
}

fn random_in_range(min: i64, max: i64) -> i64 {
    if max <= min {
        return min;
    }
    min + (random_u64() % (max - min + 1) as u64) as i64
}

/// 解析内置变量；返回 `None` 表示该 token 不是内置变量。
fn builtin(token: &str) -> Option<String> {
    let (name, args) = match token.split_once(':') {
        Some((n, a)) => (n.trim(), Some(a.trim())),
        None => (token.trim(), None),
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    match name {
        "$uuid" => Some(Uuid::new_v4().to_string()),
        "$timestamp" => Some((now_ms / 1000).to_string()),
        "$timestampMs" | "$timestamp_ms" => Some(now_ms.to_string()),
        "$randomInt" | "$random_int" => {
            let (min, max) = args
                .and_then(|a| a.split_once(','))
                .and_then(|(a, b)| {
                    Some((a.trim().parse::<i64>().ok()?, b.trim().parse::<i64>().ok()?))
                })
                .unwrap_or((0, 10_000));
            Some(random_in_range(min, max).to_string())
        }
        "$randomEmail" | "$random_email" => {
            let n = random_u64() % 1_000_000;
            Some(format!("user{n:06}@example.com"))
        }
        "$randomString" | "$random_string" => {
            const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
            let len = args
                .and_then(|a| a.parse::<usize>().ok())
                .unwrap_or(12)
                .clamp(1, 128);
            let value: String = (0..len)
                .map(|_| CHARS[(random_u64() % CHARS.len() as u64) as usize] as char)
                .collect();
            Some(value)
        }
        _ => None,
    }
}

fn resolve(token: &str, env: &HashMap<String, String>, original: &str) -> String {
    if let Some(value) = builtin(token) {
        return value;
    }
    let (name, default) = match token.split_once(':') {
        Some((n, d)) => (n.trim(), Some(d.trim().to_owned())),
        None => (token.trim(), None),
    };
    if let Some(value) = env.get(name) {
        return value.clone();
    }
    if let Some(default) = default {
        return default;
    }
    // 未定义变量保留原样，便于用户发现拼写错误或后续再注入。
    original.to_owned()
}

/// 渲染字符串中的 `{{var}}` / `{{$builtin}}` 占位符。
pub fn render_str(input: &str, env: &HashMap<String, String>) -> String {
    placeholder_re()
        .replace_all(input, |caps: &regex::Captures| {
            let original = caps.get(0).unwrap().as_str();
            let token = caps.get(1).unwrap().as_str();
            resolve(token, env, original)
        })
        .into_owned()
}

/// 返回字符串中未被环境变量解析的占位符（去重，忽略内置变量）。
pub fn unresolved_vars(input: &str, env: &HashMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    for caps in placeholder_re().captures_iter(input) {
        let token = caps.get(1).unwrap().as_str().trim();
        let name = token.split_once(':').map(|(n, _)| n.trim()).unwrap_or(token);
        if builtin(token).is_none()
            && !env.contains_key(name)
            && !out.contains(&name.to_owned())
        {
            out.push(name.to_owned());
        }
    }
    out
}

fn render_kv(items: &[KeyValueItem], env: &HashMap<String, String>) -> Vec<KeyValueItem> {
    items
        .iter()
        .map(|item| KeyValueItem {
            key: render_str(&item.key, env),
            value: render_str(&item.value, env),
            enabled: item.enabled,
            description: item.description.clone(),
        })
        .collect()
}

fn render_multipart(items: &[MultipartItem], env: &HashMap<String, String>) -> Vec<MultipartItem> {
    items
        .iter()
        .map(|item| MultipartItem {
            key: render_str(&item.key, env),
            is_file: item.is_file,
            value: render_str(&item.value, env),
            enabled: item.enabled,
            content_type: item.content_type.as_ref().map(|v| render_str(v, env)),
            filename: item.filename.as_ref().map(|v| render_str(v, env)),
        })
        .collect()
}

/// 对整条请求的所有可渲染字段应用变量替换。
pub fn render_request(ir: &RequestIR, env: &HashMap<String, String>) -> RequestIR {
    let mut rendered = ir.clone();
    rendered.name = render_str(&ir.name, env);
    rendered.method = render_str(&ir.method, env).to_uppercase();
    rendered.url = render_str(&ir.url, env);
    rendered.query = render_kv(&ir.query, env);
    rendered.headers = render_kv(&ir.headers, env);
    rendered.body = match &ir.body {
        BodyIR::None => BodyIR::None,
        BodyIR::Json(v) => BodyIR::Json(render_str(v, env)),
        BodyIR::Raw { content, content_type } => BodyIR::Raw {
            content: render_str(content, env),
            content_type: render_str(content_type, env),
        },
        BodyIR::FormUrlEncoded(items) => BodyIR::FormUrlEncoded(render_kv(items, env)),
        BodyIR::Multipart(items) => BodyIR::Multipart(render_multipart(items, env)),
        BodyIR::Binary(path) => BodyIR::Binary(render_str(path, env)),
    };
    rendered.auth = match &ir.auth {
        crate::model::AuthIR::None => crate::model::AuthIR::None,
        crate::model::AuthIR::Bearer { token } => crate::model::AuthIR::Bearer {
            token: render_str(token, env),
        },
        crate::model::AuthIR::Basic { username, password } => crate::model::AuthIR::Basic {
            username: render_str(username, env),
            password: render_str(password, env),
        },
        crate::model::AuthIR::ApiKey { key, value, add_to } => crate::model::AuthIR::ApiKey {
            key: render_str(key, env),
            value: render_str(value, env),
            add_to: render_str(add_to, env),
        },
    };
    rendered.options.proxy_url = ir.options.proxy_url.as_ref().map(|v| render_str(v, env));
    rendered
}

#[derive(Clone, Default)]
pub struct VariableEngine {
    env: HashMap<String, String>,
}

impl VariableEngine {
    pub fn new(env: HashMap<String, String>) -> Self {
        Self { env }
    }

    pub fn with_var(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    pub fn env(&self) -> &HashMap<String, String> {
        &self.env
    }

    pub fn render(&self, input: &str) -> String {
        render_str(input, &self.env)
    }

    pub fn render_request(&self, ir: &RequestIR) -> RequestIR {
        render_request(ir, &self.env)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AuthIR;

    fn env() -> HashMap<String, String> {
        HashMap::from([
            ("BASE_URL".to_owned(), "https://api.example.com".to_owned()),
            ("TOKEN".to_owned(), "secret-token".to_owned()),
        ])
    }

    #[test]
    fn renders_environment_variables() {
        assert_eq!(
            render_str("{{BASE_URL}}/v1/users?id={{id}}", &env()),
            "https://api.example.com/v1/users?id={{id}}"
        );
    }

    #[test]
    fn supports_default_values() {
        let e = env();
        assert_eq!(render_str("{{BASE_URL:fallback}}", &e), "https://api.example.com");
        assert_eq!(render_str("{{MISSING:fallback}}", &e), "fallback");
    }

    #[test]
    fn builtin_uuid_is_unique_and_valid() {
        let a = render_str("{{$uuid}}", &HashMap::new());
        let b = render_str("{{$uuid}}", &HashMap::new());
        assert_ne!(a, b);
        assert_eq!(Uuid::parse_str(&a).is_ok(), true);
    }

    #[test]
    fn builtin_timestamps_are_numeric_and_monotonic() {
        let ms: u64 = render_str("{{$timestampMs}}", &HashMap::new()).parse().unwrap();
        let sec: u64 = render_str("{{$timestamp}}", &HashMap::new()).parse().unwrap();
        assert!(ms > 1_000_000_000_000);
        assert_eq!(ms / 1000, sec);
    }

    #[test]
    fn builtin_random_values_respect_ranges() {
        let v: i64 = render_str("{{$randomInt:5,7}}", &HashMap::new()).parse().unwrap();
        assert!((5..=7).contains(&v));
        let email = render_str("{{$randomEmail}}", &HashMap::new());
        assert!(email.ends_with("@example.com"));
        let token = render_str("{{$randomString:8}}", &HashMap::new());
        assert_eq!(token.len(), 8);
    }

    #[test]
    fn unresolved_vars_reports_only_missing_environment_variables() {
        assert_eq!(
            unresolved_vars("{{BASE_URL}}/{{MISSING}}/{{$uuid}}", &env()),
            vec!["MISSING".to_owned()]
        );
    }

    #[test]
    fn renders_every_request_field() {
        let mut ir = RequestIR::default();
        ir.url = "{{BASE_URL}}/users".into();
        ir.set_header("Authorization", "Bearer {{TOKEN}}");
        ir.set_query("trace", "{{$uuid}}");
        ir.body = BodyIR::Json(r#"{"token":"{{TOKEN}}"}"#.into());
        ir.auth = AuthIR::Bearer { token: "{{TOKEN}}".into() };
        ir.options.proxy_url = Some("{{BASE_URL}}/proxy".into());

        let out = render_request(&ir, &env());
        assert_eq!(out.url, "https://api.example.com/users");
        assert_eq!(out.header_value("Authorization"), Some("Bearer secret-token"));
        assert!(Uuid::parse_str(&out.query[0].value).is_ok());
        assert_eq!(out.body, BodyIR::Json(r#"{"token":"secret-token"}"#.into()));
        assert_eq!(out.auth, AuthIR::Bearer { token: "secret-token".into() });
        assert_eq!(out.options.proxy_url.as_deref(), Some("https://api.example.com/proxy"));
    }

    #[test]
    fn engine_builder_works() {
        let engine = VariableEngine::new(env()).with_var("EXTRA", "ok");
        assert_eq!(engine.render("{{EXTRA}}-{{TOKEN}}"), "ok-secret-token");
        assert_eq!(engine.env().len(), 3);
    }
}
