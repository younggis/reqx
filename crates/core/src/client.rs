//! 基于 reqwest(rustls) 的 HTTP / SSE 发送器。

use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use reqwest::{
    header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE, SET_COOKIE},
    redirect::Policy,
    Method, Request,
};
use tokio::sync::mpsc;

use crate::model::{
    AuthIR, BodyIR, KeyValueItem, RequestIR, RequestOptions, ResponseMeta, ResponseSnapshot,
    SseEvent,
};
use crate::variables::render_request;

/// 按单条请求的选项构造复用的 HTTP 客户端。
pub fn client_for(
    options: &RequestOptions,
    virtual_hosts: &[crate::model::VirtualHostRule],
) -> Result<reqwest::Client> {
    let timeout = Duration::from_millis(options.timeout_ms.max(1));
    let mut builder = reqwest::Client::builder().timeout(timeout);
    builder = if options.follow_redirects {
        builder.redirect(Policy::limited(10))
    } else {
        builder.redirect(Policy::none())
    };
    builder = builder.danger_accept_invalid_certs(!options.verify_ssl);
    if let Some(proxy) = options.proxy_url.as_ref().filter(|p| !p.trim().is_empty()) {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    for rule in virtual_hosts {
        if !rule.enabled || rule.domain.trim().is_empty() {
            continue;
        }
        let addr: std::net::IpAddr = rule.ip.trim().parse().with_context(|| {
            format!("invalid virtual host IP for {}: {}", rule.domain, rule.ip)
        })?;
        builder = builder.resolve_to_addrs(&rule.domain, &[std::net::SocketAddr::new(addr, 0)]);
    }
    builder.build().context("failed to build HTTP client")
}

fn append_query(url: &str, pairs: &[KeyValueItem]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    let mut count = 0usize;
    for item in pairs {
        if item.enabled {
            serializer.append_pair(&item.key, &item.value);
            count += 1;
        }
    }
    if count == 0 {
        return url.to_owned();
    }
    let query = serializer.finish();
    if url.contains('?') {
        if url.ends_with('?') || url.ends_with('&') {
            format!("{url}{query}")
        } else {
            format!("{url}&{query}")
        }
    } else {
        format!("{url}?{query}")
    }
}

fn has_header(ir: &RequestIR, name: &str) -> bool {
    ir.headers
        .iter()
        .any(|h| h.enabled && h.key.eq_ignore_ascii_case(name))
}

fn apply_headers(
    mut builder: reqwest::RequestBuilder,
    headers: &[KeyValueItem],
) -> Result<reqwest::RequestBuilder> {
    for item in headers {
        if !item.enabled || item.key.trim().is_empty() {
            continue;
        }
        let name = HeaderName::from_bytes(item.key.trim().as_bytes())
            .with_context(|| format!("invalid header name: {}", item.key))?;
        let value = HeaderValue::from_str(&item.value)
            .with_context(|| format!("invalid value for header: {}", item.key))?;
        builder = builder.header(name, value);
    }
    Ok(builder)
}

/// 将 `RequestIR` + 环境变量编译成可直接执行的 reqwest 请求。
pub async fn prepare_request(
    client: &reqwest::Client,
    ir: &RequestIR,
    env: &std::collections::HashMap<String, String>,
) -> Result<Request> {
    let ir = render_request(ir, env);
    let method = Method::from_bytes(ir.method.trim().to_uppercase().as_bytes())
        .with_context(|| format!("invalid HTTP method: {}", ir.method))?;

    let mut query = ir.query.clone();
    if let AuthIR::ApiKey { key, value, add_to } = &ir.auth {
        if add_to.eq_ignore_ascii_case("query") {
            query.push(KeyValueItem::new(key, value, true));
        }
    }
    let url = append_query(&ir.url, &query);
    if url.is_empty() {
        return Err(anyhow!("request URL is empty"));
    }

    let builder = client.request(method, &url);
    let mut builder = apply_headers(builder, &ir.headers)?;

    match &ir.auth {
        AuthIR::Bearer { token } if !has_header(&ir, AUTHORIZATION.as_str()) => {
            builder = builder.bearer_auth(token);
        }
        AuthIR::Basic { username, password } if !has_header(&ir, AUTHORIZATION.as_str()) => {
            builder = builder.basic_auth(username, Some(password));
        }
        AuthIR::ApiKey { key, value, add_to } if add_to.eq_ignore_ascii_case("header") => {
            if !has_header(&ir, key) {
                builder = builder.header(
                    HeaderName::from_bytes(key.as_bytes())
                        .with_context(|| format!("invalid api key header: {key}"))?,
                    HeaderValue::from_str(value)
                        .with_context(|| format!("invalid api key value for: {key}"))?,
                );
            }
        }
        _ => {}
    }

    match &ir.body {
        BodyIR::None => {}
        BodyIR::Json(content) => {
            if !has_header(&ir, CONTENT_TYPE.as_str()) && !content.trim().is_empty() {
                builder = builder.header(CONTENT_TYPE, "application/json");
            }
            builder = builder.body(content.clone());
        }
        BodyIR::Raw { content, content_type } => {
            if !has_header(&ir, CONTENT_TYPE.as_str()) && !content_type.trim().is_empty() {
                builder = builder.header(CONTENT_TYPE, content_type.as_str());
            }
            builder = builder.body(content.clone());
        }
        BodyIR::FormUrlEncoded(items) => {
            let mut serializer = url::form_urlencoded::Serializer::new(String::new());
            for item in items {
                if item.enabled {
                    serializer.append_pair(&item.key, &item.value);
                }
            }
            if !has_header(&ir, CONTENT_TYPE.as_str()) {
                builder = builder.header(CONTENT_TYPE, "application/x-www-form-urlencoded");
            }
            builder = builder.body(serializer.finish());
        }
        BodyIR::Multipart(items) => {
            let mut form = reqwest::multipart::Form::new();
            for item in items {
                if !item.enabled {
                    continue;
                }
                let mut part = if item.is_file {
                    let bytes = tokio::fs::read(&item.value)
                        .await
                        .with_context(|| format!("failed to read multipart file: {}", item.value))?;
                    reqwest::multipart::Part::bytes(bytes)
                } else {
                    reqwest::multipart::Part::text(item.value.clone())
                };
                let filename: Option<String> = item.filename.clone().or_else(|| {
                    if item.is_file {
                        std::path::Path::new(&item.value)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(str::to_owned)
                    } else {
                        None
                    }
                });
                if let Some(filename) = filename {
                    part = part.file_name(filename);
                }
                if let Some(mime) = item.content_type.as_ref() {
                    part = part.mime_str(mime)
                        .with_context(|| format!("invalid multipart MIME type: {mime}"))?;
                }
                form = form.part(item.key.clone(), part);
            }
            builder = builder.multipart(form);
        }
        BodyIR::Binary(path) => {
            let bytes = tokio::fs::read(path)
                .await
                .with_context(|| format!("failed to read binary body: {path}"))?;
            builder = builder.body(bytes);
        }
    }

    builder.build().context("failed to build request")
}

fn response_meta(response: &reqwest::Response) -> ResponseMeta {
    let headers: Vec<KeyValueItem> = response
        .headers()
        .iter()
        .map(|(name, value)| {
            KeyValueItem::new(
                name.as_str(),
                value.to_str().unwrap_or_else(|_| "<binary>").to_owned(),
                true,
            )
        })
        .collect();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    ResponseMeta {
        status: response.status().as_u16(),
        status_text: response.status().canonical_reason().unwrap_or("").to_owned(),
        headers,
        content_type,
    }
}

fn collect_cookies(headers: &HeaderMap) -> Vec<KeyValueItem> {
    let mut out = Vec::new();
    for value in headers.get_all(SET_COOKIE) {
        let Ok(text) = value.to_str() else { continue };
        if let Some(pair) = text.split(';').next() {
            if let Some((key, value)) = pair.split_once('=') {
                out.push(KeyValueItem::new(key.trim(), value.trim(), true));
            }
        }
    }
    out
}

/// 统一的发送入口（非流式）。网络异常会被记录为 `ResponseSnapshot::error`，而不是 panic。
pub async fn send_request(
    ir: &RequestIR,
    env: &std::collections::HashMap<String, String>,
) -> ResponseSnapshot {
    let started = std::time::Instant::now();
    match send_request_checked(ir, env).await {
        Ok(mut snapshot) => {
            snapshot.duration_ms = started.elapsed().as_millis() as u64;
            snapshot
        }
        Err(err) => ResponseSnapshot::failed(ir, started.elapsed().as_millis() as u64, format!("{err:#}")),
    }
}

async fn send_request_checked(
    ir: &RequestIR,
    env: &std::collections::HashMap<String, String>,
) -> Result<ResponseSnapshot> {
    let client = client_for(&ir.options, &ir.options.virtual_hosts)?;
    let request = prepare_request(&client, ir, env).await?;
    let response = client.execute(request).await.context("request failed")?;
    let meta = response_meta(&response);
    let mut snapshot = ResponseSnapshot::new(meta, ir, 0, String::new());
    snapshot.cookies = collect_cookies(response.headers());
    let bytes = response.bytes().await.context("failed to read response body")?;
    snapshot.body = String::from_utf8_lossy(&bytes).into_owned();
    snapshot.size_bytes = bytes.len() as u64;
    Ok(snapshot)
}

/// 将已收集的 SSE 帧推送到 channel；返回 false 表示接收端已关闭。
async fn dispatch_sse_frame(
    data_lines: &mut Vec<String>,
    event_name: &mut Option<String>,
    event_id: &mut Option<String>,
    tx: &mpsc::Sender<SseEvent>,
) -> bool {
    if data_lines.is_empty() {
        return true;
    }
    let event = SseEvent {
        event: event_name.take(),
        data: data_lines.join("\n"),
        id: event_id.take(),
    };
    data_lines.clear();
    tx.send(event).await.is_ok()
}

/// SSE 流式接收器：先返回响应元信息，再通过 channel 逐帧推送事件。
pub struct SseStream {
    pub meta: ResponseMeta,
    pub events: mpsc::Receiver<SseEvent>,
}

/// 发送 SSE 请求并拆解 `data:` / `event:` / `id:` 帧。
pub async fn send_sse(
    ir: &RequestIR,
    env: &std::collections::HashMap<String, String>,
) -> Result<SseStream> {
    let client = client_for(&ir.options, &ir.options.virtual_hosts)?;
    let request = prepare_request(&client, ir, env).await?;
    let response = client.execute(request).await.context("SSE request failed")?;
    let meta = response_meta(&response);
    let is_sse = meta.content_type.to_ascii_lowercase().contains("text/event-stream");
    let (tx, rx) = mpsc::channel::<SseEvent>(256);

    tokio::spawn(async move {
        let mut stream = response.bytes_stream();

        if !is_sse {
            // 普通响应没有 SSE 帧，必须原样回传整个响应体，否则内容会被帧解析器丢弃。
            let mut bytes = Vec::new();
            while let Some(chunk) = stream.next().await {
                match chunk {
                    Ok(chunk) => bytes.extend_from_slice(&chunk),
                    Err(err) => {
                        let _ = tx
                            .send(SseEvent {
                                event: Some("error".to_owned()),
                                data: err.to_string(),
                                id: None,
                            })
                            .await;
                        return;
                    }
                }
            }
            let _ = tx
                .send(SseEvent {
                    event: Some("raw".to_owned()),
                    data: String::from_utf8_lossy(&bytes).into_owned(),
                    id: None,
                })
                .await;
            return;
        }

        let mut pending = String::new();
        let mut data_lines: Vec<String> = Vec::new();
        let mut event_name: Option<String> = None;
        let mut event_id: Option<String> = None;

        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(bytes) => pending.push_str(&String::from_utf8_lossy(&bytes)),
                Err(err) => {
                    let _ = tx
                        .send(SseEvent {
                            event: Some("error".to_owned()),
                            data: err.to_string(),
                            id: None,
                        })
                        .await;
                    break;
                }
            }

            while let Some(pos) = pending.find('\n') {
                let line = pending[..pos].trim_end_matches('\r').to_owned();
                pending = pending[pos + 1..].to_owned();
                if line.is_empty() {
                    if !dispatch_sse_frame(&mut data_lines, &mut event_name, &mut event_id, &tx).await {
                        return;
                    }
                    continue;
                }
                if line.starts_with(':') {
                    continue;
                }
                let (field, value) = line.split_once(':').unwrap_or((&line, ""));
                let value = value.strip_prefix(' ').unwrap_or(value);
                match field {
                    "data" => data_lines.push(value.to_owned()),
                    "event" => event_name = Some(value.to_owned()),
                    "id" => event_id = Some(value.to_owned()),
                    _ => {}
                }
            }
        }
        let _ = dispatch_sse_frame(&mut data_lines, &mut event_name, &mut event_id, &tx).await;
    });

    Ok(SseStream { meta, events: rx })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    /// 启动一次性本地 HTTP 服务，返回 (base_url, 捕获到的请求字节)。
    async fn one_shot_server(
        response_body: &'static str,
        extra_headers: &'static str,
    ) -> (String, tokio::task::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut captured = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end = loop {
                let n = socket.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break captured.len();
                }
                captured.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_subslice(&captured, b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let head = String::from_utf8_lossy(&captured[..header_end]).to_string();
            let content_length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            while captured.len() < header_end + content_length {
                let n = socket.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                captured.extend_from_slice(&tmp[..n]);
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nSet-Cookie: sid=abc123; Path=/\r\nContent-Length: {}\r\n{}\r\n{}",
                response_body.len(),
                extra_headers,
                response_body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            captured
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn sends_request_and_captures_snapshot() {
        let (base, handle) = one_shot_server(r#"{"ok":true}"#, "").await;
        let mut ir = RequestIR::default();
        ir.method = "POST".into();
        ir.url = format!("{base}/users");
        ir.set_header("X-Trace", "abc");
        ir.set_query("page", "2");
        ir.body = BodyIR::Json(r#"{"name":"张三"}"#.into());

        let snapshot = send_request(&ir, &HashMap::new()).await;
        assert_eq!(snapshot.status, 200);
        assert_eq!(snapshot.body, r#"{"ok":true}"#);
        assert!(snapshot.is_success());
        assert_eq!(snapshot.cookies.len(), 1);
        assert_eq!(snapshot.cookies[0].key, "sid");
        assert!(snapshot.content_type.contains("application/json"));
        assert!(snapshot.duration_ms < 5_000);

        let raw = String::from_utf8(handle.await.unwrap()).unwrap();
        assert!(raw.starts_with("POST /users?page=2 HTTP/1.1"));
        assert!(raw.contains("x-trace: abc"));
        assert!(raw.contains("content-type: application/json"));
        assert!(raw.contains("张三") || raw.contains("\\u5f20"));
    }

    #[tokio::test]
    async fn renders_variables_before_sending() {
        let (base, handle) = one_shot_server("ok", "").await;
        let mut ir = RequestIR::default();
        ir.url = format!("{base}/{{{{TENANT}}}}");
        ir.auth = AuthIR::Bearer { token: "{{TOKEN}}".into() };
        let env = HashMap::from([
            ("TENANT".to_owned(), "acme".to_owned()),
            ("TOKEN".to_owned(), "t-123".to_owned()),
        ]);

        let snapshot = send_request(&ir, &env).await;
        assert_eq!(snapshot.status, 200);
        let raw = String::from_utf8(handle.await.unwrap()).unwrap();
        assert!(raw.contains("GET /acme HTTP/1.1"));
        assert!(raw.contains("authorization: Bearer t-123"));
    }

    #[tokio::test]
    async fn form_body_is_url_encoded() {
        let (base, handle) = one_shot_server("ok", "").await;
        let mut ir = RequestIR::default();
        ir.method = "POST".into();
        ir.url = format!("{base}/form");
        ir.body = BodyIR::FormUrlEncoded(vec![
            KeyValueItem::new("a", "1 & 2", true),
            KeyValueItem::new("ignored", "x", false),
        ]);

        let snapshot = send_request(&ir, &HashMap::new()).await;
        assert_eq!(snapshot.status, 200);
        let raw = String::from_utf8(handle.await.unwrap()).unwrap();
        assert!(raw.contains("application/x-www-form-urlencoded"));
        assert!(raw.contains("a=1+%26+2"));
        assert!(!raw.contains("ignored"));
    }

    #[tokio::test]
    async fn virtual_hosts_redirect_request_without_system_hosts() {
        let (base, _handle) = one_shot_server("ok", "").await;
        let port = base.rsplit(':').next().unwrap();
        let mut ir = RequestIR::default();
        ir.url = format!("http://apiforge-virtual.test:{port}/virtual");
        ir.options.virtual_hosts.push(crate::model::VirtualHostRule::new(
            "apiforge-virtual.test",
            "127.0.0.1",
        ));
        let snapshot = send_request(&ir, &HashMap::new()).await;
        assert_eq!(snapshot.status, 200, "error={:?}", snapshot.error);
        assert_eq!(snapshot.body, "ok");
    }

    #[tokio::test]
    async fn api_key_and_basic_auth_are_applied() {
        let (base, handle) = one_shot_server("ok", "").await;
        let mut ir = RequestIR::default();
        ir.method = "POST".into();
        ir.url = format!("{base}/auth");
        ir.auth = AuthIR::ApiKey {
            key: "X-Api-Key".into(),
            value: "k-1".into(),
            add_to: "header".into(),
        };
        assert_eq!(send_request(&ir, &HashMap::new()).await.status, 200);
        let raw = String::from_utf8(handle.await.unwrap()).unwrap();
        assert!(raw.contains("x-api-key: k-1"));

        let (base, handle) = one_shot_server("ok", "").await;
        ir.url = format!("{base}/auth");
        ir.auth = AuthIR::Basic { username: "u".into(), password: "p".into() };
        assert_eq!(send_request(&ir, &HashMap::new()).await.status, 200);
        let raw = String::from_utf8(handle.await.unwrap()).unwrap();
        assert!(raw.contains("authorization: Basic dTpw"));
    }

    #[tokio::test]
    async fn network_error_is_captured_not_panicked() {
        let mut ir = RequestIR::default();
        ir.url = "http://127.0.0.1:1/unreachable".into();
        ir.options.timeout_ms = 300;
        let snapshot = send_request(&ir, &HashMap::new()).await;
        assert_eq!(snapshot.status, 0);
        assert!(snapshot.error.is_some());
        assert!(!snapshot.is_success());
    }

    #[tokio::test]
    async fn send_sse_forwards_plain_body_as_raw_event() {
        let (base, _handle) = one_shot_server(r#"{"code":500,"message":"no tenant"}"#, "").await;
        let mut ir = RequestIR::default();
        ir.url = format!("{base}/plain");
        let mut stream = send_sse(&ir, &HashMap::new()).await.unwrap();
        assert!(!stream.meta.content_type.contains("text/event-stream"));
        let event = stream.events.recv().await.unwrap();
        assert_eq!(event.event.as_deref(), Some("raw"));
        assert_eq!(event.data, r#"{"code":500,"message":"no tenant"}"#);
    }

    #[tokio::test]
    async fn streams_sse_events() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
event: message\ndata: {\"n\":1}\n\n\
data: line one\ndata: line two\n\n\
: heartbeat\n\n",
                )
                .await
                .unwrap();
            socket.flush().await.unwrap();
        });

        let mut ir = RequestIR::default();
        ir.url = format!("http://{addr}/events");
        let mut stream = send_sse(&ir, &HashMap::new()).await.unwrap();
        assert_eq!(stream.meta.status, 200);
        assert!(stream.meta.content_type.contains("text/event-stream"));

        let first = stream.events.recv().await.unwrap();
        assert_eq!(first.event.as_deref(), Some("message"));
        assert_eq!(first.data, r#"{"n":1}"#);
        let second = stream.events.recv().await.unwrap();
        assert_eq!(second.data, "line one\nline two");
        assert_eq!(second.id, None);
    }
}
