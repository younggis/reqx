//! 一键诊断：DNS → IP 归属地 → TCP 连通性 → TLS 证书，并给出人类可读结论。

use anyhow::{anyhow, Context, Result};

use crate::dns::dns_lookup;
use crate::ip_info::ip_location;
use crate::models::{QuickDiagnoseReport, TlsCertReport};
use crate::tcping::tcping;
use crate::tls::inspect_tls;

fn parse_target(url: &str) -> Result<(String, u16, bool)> {
    let with_scheme = if url.contains("://") {
        url.to_owned()
    } else {
        let port = url.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok());
        let scheme = if port == Some(443) { "https" } else { "http" };
        format!("{scheme}://{url}")
    };
    let parsed = url::Url::parse(&with_scheme).context("invalid target URL")?;
    let host = parsed.host_str().ok_or_else(|| anyhow!("target has no host"))?.to_owned();
    let secure = parsed.scheme() == "https";
    let port = parsed.port_or_known_default().unwrap_or(if secure { 443 } else { 80 });
    Ok((host, port, secure))
}

pub async fn quick_diagnose(url: &str, timeout_ms: u64) -> Result<QuickDiagnoseReport> {
    let (host, port, secure) = parse_target(url)?;
    let dns = dns_lookup(&host, "A", "system").await;
    let dns_ips = dns.values.clone();
    let primary_ip = dns_ips
        .first()
        .cloned()
        .unwrap_or_else(|| if host.parse::<std::net::IpAddr>().is_ok() { host.clone() } else { String::new() });
    let ip_loc = if primary_ip.is_empty() {
        None
    } else {
        ip_location(&primary_ip)
    };
    let tcp_check = tcping(&primary_ip, port, timeout_ms).await;
    let tls_check: Option<TlsCertReport> = if secure && tcp_check.reachable {
        inspect_tls(&format!("{host}:{port}"), timeout_ms).await.ok()
    } else {
        None
    };

    let mut summary_parts = Vec::new();
    if dns.error.is_some() || dns_ips.is_empty() {
        summary_parts.push(format!("DNS 解析失败：{}", dns.error.clone().unwrap_or_else(|| "无 A 记录".to_owned())));
    } else {
        summary_parts.push(format!("DNS 正常，解析到 {} 个 IPv4 地址", dns_ips.len()));
    }
    summary_parts.push(if tcp_check.reachable {
        format!("TCP {host}:{port} 可达，延迟 {:.1}ms", tcp_check.latency_ms.unwrap_or(0.0))
    } else {
        format!("TCP {host}:{port} 不可达：{}", tcp_check.error.clone().unwrap_or_else(|| "连接失败".to_owned()))
    });
    if let Some(cert) = &tls_check {
        summary_parts.push(format!(
            "TLS {}，证书剩余 {} 天，颁发者 {}",
            cert.negotiated_protocol, cert.days_remaining, cert.issuer
        ));
    } else if secure {
        summary_parts.push("TLS 证书未能获取（端口不可达或握手失败）".to_owned());
    }
    if let Some(location) = &ip_loc {
        summary_parts.push(format!("IP 信息：{location}"));
    }

    Ok(QuickDiagnoseReport {
        target_host: host,
        target_port: port,
        dns_ips,
        ip_location: ip_loc,
        tcp_check,
        tls_check,
        summary: summary_parts.join("；"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_targets() {
        let (host, port, secure) = parse_target("https://example.com/api").unwrap();
        assert_eq!(host, "example.com");
        assert_eq!(port, 443);
        assert!(secure);
        let (host, port, secure) = parse_target("127.0.0.1:8080").unwrap();
        assert_eq!(host, "127.0.0.1");
        assert_eq!(port, 8080);
        assert!(!secure);
    }

    #[tokio::test]
    async fn diagnoses_local_service() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let report = quick_diagnose(&format!("http://127.0.0.1:{port}"), 500)
            .await
            .unwrap();
        assert_eq!(report.target_port, port);
        assert!(report.tcp_check.reachable);
        assert!(report.summary.contains("TCP"));
    }
}
