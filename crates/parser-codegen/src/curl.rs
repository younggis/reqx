//! cURL 文本解析（基于 shlex 拆词）。

use anyhow::{anyhow, Result};
use apiforge_core::{AuthIR, BodyIR, MultipartItem, RequestIR};

use crate::denoise::denoise_headers;
use crate::shared::{infer_body, split_url_query};

/// 处理 shell 反斜杠换行，使多行 cURL 可解析。
fn normalize(text: &str) -> String {
    text.replace("\\\r\n", " ").replace("\\\n", " ")
}

pub fn parse_curl(text: &str) -> Result<RequestIR> {
    let normalized = normalize(text.trim());
    let tokens = shlex::split(&normalized)
        .ok_or_else(|| anyhow!("invalid shell quoting in cURL command"))?;
    if tokens.first().map(|t| t.as_str()) != Some("curl")
        && tokens.first().map(|t| t.as_str()) != Some("curl.exe")
    {
        return Err(anyhow!("not a cURL command"));
    }

    let mut ir = RequestIR::default();
    ir.name = "cURL Request".to_owned();
    let mut explicit_method: Option<String> = None;
    let mut data_parts: Vec<String> = Vec::new();
    let mut form_parts: Vec<String> = Vec::new();
    let mut multipart: Vec<MultipartItem> = Vec::new();
    let mut basic_auth: Option<(String, String)> = None;
    let mut cookie: Option<String> = None;

    fn take_value(tokens: &[String], index: &mut usize, flag: &str) -> Result<String> {
        *index += 1;
        tokens
            .get(*index)
            .cloned()
            .ok_or_else(|| anyhow!("missing value for {flag}"))
    }

    let mut i = 1usize;
    while i < tokens.len() {
        let token = tokens[i].clone();

        match token.as_str() {
            "-X" | "--request" => explicit_method = Some(take_value(&tokens, &mut i, &token)?.to_uppercase()),
            "-H" | "--header" => {
                let header = take_value(&tokens, &mut i, &token)?;
                if let Some((key, value)) = header.split_once(':') {
                    ir.set_header(key.trim(), value.trim());
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii"
            | "--data-urlencode" => data_parts.push(take_value(&tokens, &mut i, &token)?),
            "-F" | "--form" => form_parts.push(take_value(&tokens, &mut i, &token)?),
            "-u" | "--user" => {
                let value = take_value(&tokens, &mut i, &token)?;
                if let Some((user, password)) = value.split_once(':') {
                    basic_auth = Some((user.to_owned(), password.to_owned()));
                } else {
                    basic_auth = Some((value, String::new()));
                }
            }
            "-b" | "--cookie" => cookie = Some(take_value(&tokens, &mut i, &token)?),
            "-A" | "--user-agent" => {
                let value = take_value(&tokens, &mut i, &token)?;
                ir.set_header("User-Agent", value);
            }
            "-e" | "--referer" => {
                let value = take_value(&tokens, &mut i, &token)?;
                ir.set_header("Referer", value);
            }
            "-x" | "--proxy" => ir.options.proxy_url = Some(take_value(&tokens, &mut i, &token)?),
            "--max-time" => {
                let seconds = take_value(&tokens, &mut i, &token)?.parse::<f64>().unwrap_or(30.0);
                ir.options.timeout_ms = (seconds * 1000.0) as u64;
            }
            "--connect-timeout" => {
                let seconds = take_value(&tokens, &mut i, &token)?.parse::<f64>().unwrap_or(30.0);
                ir.options.timeout_ms = (seconds * 1000.0) as u64;
            }
            "--url" => {
                let url = take_value(&tokens, &mut i, &token)?;
                let (base, query) = split_url_query(&url);
                ir.url = base;
                ir.query = query;
            }
            "-o" | "--output" | "-c" | "--cookie-jar" | "--referrer" => {
                let _ = take_value(&tokens, &mut i, &token)?;
            }
            "-k" | "--insecure" => ir.options.verify_ssl = false,
            "-L" | "--location" => ir.options.follow_redirects = true,
            "-s" | "--silent" | "-v" | "--verbose" | "--compressed" | "-i" | "--include"
            | "--http1.1" | "--http2" => {}
            _ if token.starts_with('-') => {}
            _ => {
                if ir.url.is_empty() {
                    let (base, query) = split_url_query(&token);
                    ir.url = base;
                    ir.query = query;
                }
            }
        }
        i += 1;
    }

    for part in form_parts {
        if let Some(rest) = part.strip_prefix('@') {
            multipart.push(MultipartItem::file(
                "file",
                rest.trim_matches(|c| c == '\'' || c == '"'),
            ));
        } else if let Some((key, value)) = part.split_once('=') {
            if let Some(path) = value.strip_prefix('@') {
                multipart.push(MultipartItem::file(key.trim(), path));
            } else {
                multipart.push(MultipartItem::text(key.trim(), value));
            }
        }
    }

    if !multipart.is_empty() {
        ir.body = BodyIR::Multipart(multipart);
    } else if !data_parts.is_empty() {
        let joined = if data_parts.iter().all(|p| p.contains('=') && !p.contains(' ')) {
            data_parts.join("&")
        } else {
            data_parts.join("\n")
        };
        ir.body = infer_body(&joined);
    }

    if let Some((user, password)) = basic_auth {
        ir.auth = AuthIR::Basic { username: user, password };
    }
    if let Some(cookie) = cookie {
        ir.set_header("Cookie", cookie);
    }

    if let Some(method) = explicit_method {
        ir.method = method;
    } else if !matches!(ir.body, BodyIR::None) {
        ir.method = "POST".to_owned();
    }

    denoise_headers(&mut ir.headers);
    Ok(ir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_curl_command() {
        let text = r#"curl -X POST 'https://api.example.com/v1/users?page=2&q=hello%20world' \
  -H 'Content-Type: application/json' \
  -H 'sec-fetch-site: same-origin' \
  -H 'Authorization: Bearer abc' \
  -d '{"name":"张三"}' \
  -u user:pass -b 'sid=123' -k --max-time 7"#;
        let ir = parse_curl(text).unwrap();
        assert_eq!(ir.method, "POST");
        assert_eq!(ir.url, "https://api.example.com/v1/users");
        assert_eq!(ir.query.len(), 2);
        assert_eq!(ir.query[1].value, "hello world");
        assert_eq!(ir.body, BodyIR::Json(r#"{"name":"张三"}"#.into()));
        assert_eq!(ir.auth, AuthIR::Basic { username: "user".into(), password: "pass".into() });
        assert_eq!(ir.options.timeout_ms, 7000);
        assert!(!ir.options.verify_ssl);
        assert_eq!(ir.header_value("Authorization"), Some("Bearer abc"));
        assert_eq!(ir.header_value("Cookie"), Some("sid=123"));
        assert_eq!(ir.headers.last().unwrap().key, "sec-fetch-site");
        assert!(!ir.headers.last().unwrap().enabled);
    }

    #[test]
    fn defaults_method_from_body() {
        let ir = parse_curl("curl https://x.com -d 'a=1&b=2'").unwrap();
        assert_eq!(ir.method, "POST");
        assert_eq!(ir.body, BodyIR::FormUrlEncoded(vec![
            apiforge_core::KeyValueItem::new("a", "1", true),
            apiforge_core::KeyValueItem::new("b", "2", true),
        ]));
    }

    #[test]
    fn parses_multipart_and_invalid_quotes() {
        let ir = parse_curl("curl -F 'name=张三' -F 'file=@/tmp/a.png' http://x.com").unwrap();
        let BodyIR::Multipart(items) = ir.body else { panic!("expected multipart") };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].value, "张三");
        assert!(items[1].is_file);
        assert!(parse_curl("curl -H 'unclosed http://x.com").is_err());
    }
}
