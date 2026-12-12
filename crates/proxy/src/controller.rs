//! hudsucker MITM 代理控制器与 HTTP 抓包处理器。

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use apiforge_core::KeyValueItem;
use hudsucker::{
    certificate_authority::RcgenAuthority, Body, HttpContext, HttpHandler, Proxy, RequestOrResponse,
};
use http::{HeaderMap, Request, Response};
use http_body_util::BodyExt;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::ca::{issuer_from, load_or_create_ca};
use crate::model::{CapturedExchange, ProxyStatus};
use crate::store::CaptureStore;
use crate::system::{enable_system_proxy, install_safety_hooks, restore_system_proxy};

fn headers_to_items(headers: &HeaderMap) -> Vec<KeyValueItem> {
    headers
        .iter()
        .map(|(name, value)| {
            KeyValueItem::new(
                name.as_str(),
                value.to_str().unwrap_or_else(|_| "<binary>").to_owned(),
                true,
            )
        })
        .collect()
}

fn absolute_url(req: &Request<Body>) -> String {
    let uri = req.uri().to_string();
    if uri.starts_with("http://") || uri.starts_with("https://") {
        return uri;
    }
    let host = req
        .headers()
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    let scheme = if req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        == Some("https")
    {
        "https"
    } else {
        "http"
    };
    format!("{scheme}://{host}{uri}")
}

#[derive(Clone)]
struct CaptureHandler {
    store: Arc<CaptureStore>,
}

impl HttpHandler for CaptureHandler {
    async fn handle_request(&mut self, ctx: &HttpContext, req: Request<Body>) -> RequestOrResponse {
        let method = req.method().to_string();
        let url = absolute_url(&req);
        let id = self.store.begin(ctx.client_addr, &method, &url);
        let (parts, body) = req.into_parts();
        let bytes = BodyExt::collect(body)
            .await
            .map(|collected| collected.to_bytes())
            .unwrap_or_default();
        self.store.record_request(&id, headers_to_items(&parts.headers), &bytes);

        if let Some(rule) = self.store.match_rule(&url) {
            let response = Response::builder()
                .status(rule.status)
                .header("content-type", rule.content_type.as_str())
                .body(Body::from(rule.body_json.clone()))
                .unwrap_or_else(|_| Response::new(Body::from(rule.body_json.clone())));
            self.store.record_mocked(&id, &rule);
            return RequestOrResponse::Response(response);
        }

        RequestOrResponse::Request(Request::from_parts(parts, Body::from(bytes)))
    }

    async fn handle_response(&mut self, ctx: &HttpContext, res: Response<Body>) -> Response<Body> {
        let (parts, body) = res.into_parts();
        let bytes = BodyExt::collect(body)
            .await
            .map(|collected| collected.to_bytes())
            .unwrap_or_default();
        if let Some(id) = self.store.correlate(ctx.client_addr) {
            self.store.record_response(&id, parts.status.as_u16(), headers_to_items(&parts.headers), &bytes);
        }
        Response::from_parts(parts, Body::from(bytes))
    }
}

/// 运行中代理的句柄；`Drop` 时同样还原系统代理，避免异常退出断网。
pub struct ProxyController {
    store: Arc<CaptureStore>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<Result<(), hudsucker::Error>>>,
    port: u16,
    system_proxy_enabled: bool,
}

impl ProxyController {
    pub fn start(
        port: u16,
        config_dir: &Path,
        system_proxy: bool,
        events: Option<mpsc::Sender<CapturedExchange>>,
    ) -> Result<Self> {
        let store = Arc::new(CaptureStore::new(1000, events));
        let material = load_or_create_ca(config_dir)?;
        let issuer = issuer_from(&material)?;
        let provider = hudsucker::rustls::crypto::aws_lc_rs::default_provider();
        let authority = RcgenAuthority::new(issuer, 1000, provider.clone());

        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let handler = CaptureHandler { store: store.clone() };
        let proxy = Proxy::builder()
            .with_addr(SocketAddr::from(([127, 0, 0, 1], port)))
            .with_ca(authority)
            .with_rustls_connector(provider)
            .with_http_handler(handler)
            .with_graceful_shutdown(async move {
                let _ = stop_rx.await;
            })
            .build()
            .context("failed to build MITM proxy")?;

        let task = tokio::spawn(async move { proxy.start().await });
        if system_proxy {
            install_safety_hooks();
            enable_system_proxy(port)?;
        }

        Ok(Self {
            store,
            stop: Some(stop_tx),
            task: Some(task),
            port,
            system_proxy_enabled: system_proxy,
        })
    }

    pub fn store(&self) -> &Arc<CaptureStore> {
        &self.store
    }

    pub fn status(&self) -> ProxyStatus {
        ProxyStatus {
            enabled: self.task.as_ref().map(|t| !t.is_finished()).unwrap_or(false),
            port: self.port,
            system_proxy_enabled: self.system_proxy_enabled,
            captured: self.store.count(),
        }
    }

    pub async fn stop(&mut self) -> Result<()> {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        if self.system_proxy_enabled {
            restore_system_proxy();
            self.system_proxy_enabled = false;
        }
        Ok(())
    }
}

impl Drop for ProxyController {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        if self.system_proxy_enabled {
            restore_system_proxy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    #[tokio::test]
    async fn captures_http_traffic_through_proxy() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = upstream.accept().await else { break };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = socket.read(&mut buf).await;
                    let body = r#"{"ok":true}"#;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(), body
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });

        let port = free_port();
        let config_dir = std::env::temp_dir().join(format!("apiforge-proxy-{}", uuid::Uuid::new_v4()));
        let mut controller = ProxyController::start(port, &config_dir, false, None).unwrap();
        assert_eq!(controller.status().port, port);
        assert!(controller.status().enabled);

        let client = reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{port}")).unwrap())
            .build()
            .unwrap();
        let response = client
            .get(format!("http://127.0.0.1:{upstream_port}/api/users"))
            .send()
            .await;
        if let Ok(response) = response {
            assert_eq!(response.status(), 200);
        }

        let mut captured = false;
        for _ in 0..40 {
            if controller.store().count() > 0 {
                captured = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(captured, "proxy did not capture the request");
        let entries = controller.store().list(&crate::model::CaptureFilter::default());
        assert!(entries.iter().any(|entry| entry.url.contains("/api/users")));
        controller.stop().await.unwrap();
        std::fs::remove_dir_all(config_dir).unwrap();
    }

    #[test]
    fn absolute_url_uses_host_header() {
        let mut req = Request::builder()
            .uri("/users?page=1")
            .header("host", "api.example.com")
            .body(Body::empty())
            .unwrap();
        assert_eq!(absolute_url(&req), "http://api.example.com/users?page=1");
        req = Request::builder()
            .uri("http://other.com/x")
            .body(Body::empty())
            .unwrap();
        assert_eq!(absolute_url(&req), "http://other.com/x");
    }
}
