//! 浏览器复制请求中的噪声 Header 降噪：标记禁用并移动到列表末尾。

use apiforge_core::KeyValueItem;

const NOISE_HEADERS: &[&str] = &[
    "sec-ch-ua",
    "sec-ch-ua-mobile",
    "sec-ch-ua-platform",
    "sec-ch-ua-platform-version",
    "sec-fetch-dest",
    "sec-fetch-mode",
    "sec-fetch-site",
    "sec-fetch-user",
    "sec-gpc",
    "accept-language",
    "priority",
    "upgrade-insecure-requests",
    "accept-encoding",
    "cache-control",
    "connection",
];

fn is_noise(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase();
    NOISE_HEADERS.iter().any(|noise| {
        if let Some(prefix) = noise.strip_suffix('*') {
            key.starts_with(prefix)
        } else {
            key == *noise || key.starts_with(&format!("{noise}-"))
        }
    })
}

/// 原地降噪；保留原有相对顺序，业务头在前、噪声头在后且默认取消勾选。
pub fn denoise_headers(headers: &mut Vec<KeyValueItem>) {
    let mut business = Vec::with_capacity(headers.len());
    let mut noise = Vec::new();
    for mut item in headers.drain(..) {
        if is_noise(&item.key) {
            item.enabled = false;
            noise.push(item);
        } else {
            business.push(item);
        }
    }
    business.extend(noise);
    *headers = business;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_headers_are_disabled_and_moved_to_end() {
        let mut headers = vec![
            KeyValueItem::new("Sec-Fetch-Site", "same-origin", true),
            KeyValueItem::new("Content-Type", "application/json", true),
            KeyValueItem::new("sec-ch-ua-platform", "\"Windows\"", true),
            KeyValueItem::new("Authorization", "Bearer x", true),
            KeyValueItem::new("accept-language", "zh-CN", true),
        ];
        denoise_headers(&mut headers);
        assert_eq!(headers[0].key, "Content-Type");
        assert_eq!(headers[1].key, "Authorization");
        assert_eq!(headers[2].key, "Sec-Fetch-Site");
        assert_eq!(headers[3].key, "sec-ch-ua-platform");
        assert_eq!(headers[4].key, "accept-language");
        assert!(headers[0].enabled && headers[1].enabled);
        assert!(!headers[2].enabled && !headers[3].enabled && !headers[4].enabled);
    }

    #[test]
    fn business_headers_are_untouched() {
        let mut headers = vec![KeyValueItem::new("X-Trace-Id", "1", false)];
        denoise_headers(&mut headers);
        assert_eq!(headers.len(), 1);
        assert!(!headers[0].enabled);
    }
}
