//! 固定容量环形缓冲：最多保留最近 N 条记录，超出即 FIFO 淘汰。

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Mutex;

use apiforge_core::KeyValueItem;
use tokio::sync::mpsc;

use crate::model::{classify_api, CapturedExchange, CaptureFilter, MapLocalRule, MAX_CACHED_BODY_BYTES};

pub struct CaptureStore {
    entries: Mutex<VecDeque<CapturedExchange>>,
    capacity: usize,
    pending: Mutex<HashMap<String, CapturedExchange>>,
    by_client: Mutex<HashMap<SocketAddr, VecDeque<String>>>,
    rules: Mutex<Vec<MapLocalRule>>,
    events: Option<mpsc::Sender<CapturedExchange>>,
}

impl CaptureStore {
    pub fn new(capacity: usize, events: Option<mpsc::Sender<CapturedExchange>>) -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(capacity.max(1))),
            capacity: capacity.max(1),
            pending: Mutex::new(HashMap::new()),
            by_client: Mutex::new(HashMap::new()),
            rules: Mutex::new(Vec::new()),
            events,
        }
    }

    /// 请求进入时登记，返回关联 ID。
    pub fn begin(&self, client: SocketAddr, method: &str, url: &str) -> String {
        let entry = CapturedExchange::new(method, url);
        let id = entry.id.clone();
        self.by_client.lock().unwrap().entry(client).or_default().push_back(id.clone());
        self.pending.lock().unwrap().insert(id.clone(), entry);
        id
    }

    fn set_request_body(&self, id: &str, headers: Vec<KeyValueItem>, body: &[u8]) {
        let mut pending = self.pending.lock().unwrap();
        if let Some(entry) = pending.get_mut(id) {
            entry.request_headers = headers;
            entry.request_size = body.len() as u64;
            entry.request_body = truncate_body(body);
        }
    }

    fn set_response(
        &self,
        id: &str,
        status: u16,
        headers: Vec<KeyValueItem>,
        body: &[u8],
        mocked: bool,
    ) {
        let completed = {
            let mut pending = self.pending.lock().unwrap();
            let Some(mut entry) = pending.remove(id) else { return };
            entry.status = status;
            entry.response_headers = headers;
            entry.response_size = body.len() as u64;
            entry.content_type = entry
                .response_headers
                .iter()
                .find(|h| h.key.eq_ignore_ascii_case("content-type"))
                .map(|h| h.value.clone())
                .unwrap_or_default();
            entry.is_api = classify_api(&entry.url, &entry.content_type);
            // 二进制/媒体响应只保留元数据，避免把图片、视频等无意义内容缓存在内存里。
            let binary = is_binary_content_type(&entry.content_type) || body.contains(&0);
            entry.body_truncated = body.len() > MAX_CACHED_BODY_BYTES || binary;
            entry.response_body = if binary { String::new() } else { truncate_body(body) };
            entry.mocked = mocked;
            entry.duration_ms = chrono::Utc::now()
                .signed_duration_since(chrono::DateTime::parse_from_rfc3339(&entry.timestamp).unwrap())
                .num_milliseconds()
                .max(0) as u64;
            entry
        };
        self.publish(completed);
    }

    fn publish(&self, entry: CapturedExchange) {
        if let Some(tx) = &self.events {
            let _ = tx.try_send(entry.clone());
        }
        let mut entries = self.entries.lock().unwrap();
        if entries.len() >= self.capacity {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    /// 移除指定客户端最早登记的 ID（请求与响应按 client_addr 顺序配对）。
    pub fn correlate(&self, client: SocketAddr) -> Option<String> {
        self.by_client.lock().unwrap().get_mut(&client).and_then(|queue| queue.pop_front())
    }

    pub fn record_request(&self, id: &str, headers: Vec<KeyValueItem>, body: &[u8]) {
        self.set_request_body(id, headers, body);
    }

    pub fn record_response(
        &self,
        id: &str,
        status: u16,
        headers: Vec<KeyValueItem>,
        body: &[u8],
    ) {
        self.set_response(id, status, headers, body, false);
    }

    pub fn record_mocked(&self, id: &str, rule: &MapLocalRule) {
        let body = rule.body_json.as_bytes();
        let headers = vec![KeyValueItem::new("Content-Type", &rule.content_type, true)];
        self.set_response(id, rule.status, headers, body, true);
    }

    pub fn list(&self, filter: &CaptureFilter) -> Vec<CapturedExchange> {
        self.entries
            .lock()
            .unwrap()
            .iter()
            .rev()
            .filter(|entry| filter.matches(entry))
            .cloned()
            .collect()
    }

    pub fn count(&self) -> usize {
        self.entries.lock().unwrap().len()
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
        self.pending.lock().unwrap().clear();
        self.by_client.lock().unwrap().clear();
    }

    pub fn set_rules(&self, rules: Vec<MapLocalRule>) {
        *self.rules.lock().unwrap() = rules;
    }

    pub fn add_rule(&self, rule: MapLocalRule) {
        self.rules.lock().unwrap().push(rule);
    }

    pub fn remove_rule(&self, id: &str) {
        self.rules.lock().unwrap().retain(|rule| rule.id != id);
    }

    pub fn rules(&self) -> Vec<MapLocalRule> {
        self.rules.lock().unwrap().clone()
    }

    pub fn match_rule(&self, url: &str) -> Option<MapLocalRule> {
        self.rules
            .lock()
            .unwrap()
            .iter()
            .find(|rule| rule.matches(url))
            .cloned()
    }
}

/// 图片、音视频、压缩包、字体、PDF 等默认不缓存正文。
fn is_binary_content_type(content_type: &str) -> bool {
    let ct = content_type.to_ascii_lowercase();
    ct.starts_with("image/")
        || ct.starts_with("video/")
        || ct.starts_with("audio/")
        || ct.contains("octet-stream")
        || ct.contains("pdf")
        || ct.contains("zip")
        || ct.contains("gzip")
        || ct.contains("font")
        || ct.contains("wasm")
}

fn truncate_body(body: &[u8]) -> String {
    if body.len() > MAX_CACHED_BODY_BYTES {
        return String::new();
    }
    String::from_utf8_lossy(body).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    fn addr(port: u16) -> SocketAddr {
        format!("127.0.0.1:{port}").parse().unwrap()
    }

    #[test]
    fn ring_buffer_evicts_oldest_entries() {
        let store = CaptureStore::new(3, None);
        for i in 0..5 {
            let id = store.begin(addr(1000 + i), "GET", &format!("https://x.com/{i}"));
            store.record_response(&id, 200, vec![], br#"{"i":1}"#);
        }
        assert_eq!(store.count(), 3);
        let list = store.list(&CaptureFilter::default());
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].url, "https://x.com/4");
        assert_eq!(list[2].url, "https://x.com/2");
    }

    #[test]
    fn correlate_matches_client_fifo() {
        let store = CaptureStore::new(10, None);
        let first = store.begin(addr(2000), "GET", "https://x.com/a");
        let second = store.begin(addr(2000), "POST", "https://x.com/b");
        assert_eq!(store.correlate(addr(2000)), Some(first));
        assert_eq!(store.correlate(addr(2000)), Some(second));
        assert_eq!(store.correlate(addr(2000)), None);
    }

    #[test]
    fn large_bodies_are_not_cached() {
        let store = CaptureStore::new(10, None);
        let id = store.begin(addr(3000), "GET", "https://x.com/big");
        let body = vec![b'x'; MAX_CACHED_BODY_BYTES + 1];
        store.record_response(&id, 200, vec![], &body);
        let entry = &store.list(&CaptureFilter::default())[0];
        assert!(entry.body_truncated);
        assert!(entry.response_body.is_empty());
        assert_eq!(entry.response_size as usize, MAX_CACHED_BODY_BYTES + 1);
    }

    #[test]
    fn binary_bodies_are_not_cached() {
        let store = CaptureStore::new(10, None);
        let id = store.begin(addr(5000), "GET", "https://x.com/logo.png");
        store.record_response(
            &id,
            200,
            vec![KeyValueItem::new("Content-Type", "image/png", true)],
            &[0x89, b'P', b'N', b'G'],
        );
        let entry = &store.list(&CaptureFilter::default())[0];
        assert!(entry.body_truncated);
        assert!(entry.response_body.is_empty());
        assert_eq!(entry.response_size, 4);
    }

    #[test]
    fn rule_management_and_mocked_capture() {
        let store = CaptureStore::new(10, None);
        store.add_rule(MapLocalRule::new("/mock", r#"{"ok":true}"#));
        assert_eq!(store.rules().len(), 1);
        let rule = store.match_rule("https://x.com/mock").unwrap();
        let id = store.begin(addr(4000), "GET", "https://x.com/mock");
        store.record_mocked(&id, &rule);
        let entry = &store.list(&CaptureFilter::default())[0];
        assert!(entry.mocked && entry.is_api && entry.status == 200);
        assert_eq!(entry.response_body, r#"{"ok":true}"#);
        store.remove_rule(&rule.id);
        assert!(store.match_rule("https://x.com/mock").is_none());
        store.clear();
        assert_eq!(store.count(), 0);
    }
}
