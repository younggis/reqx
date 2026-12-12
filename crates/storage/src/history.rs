//! SQLite 响应历史索引（结构化列用于检索，完整快照以 JSON 保存）。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use apiforge_core::ResponseSnapshot;
use rusqlite::{params, Connection, OptionalExtension};

pub struct HistoryStore {
    conn: Connection,
}

impl HistoryStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create directory: {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open history database: {}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS responses (
                 id           TEXT PRIMARY KEY,
                 request_id   TEXT NOT NULL,
                 name         TEXT NOT NULL,
                 method       TEXT NOT NULL,
                 url          TEXT NOT NULL,
                 status       INTEGER NOT NULL,
                 duration_ms  INTEGER NOT NULL,
                 created_at   TEXT NOT NULL,
                 payload      TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_responses_created_at ON responses(created_at DESC);
             CREATE INDEX IF NOT EXISTS idx_responses_url ON responses(url);",
        )
        .context("failed to initialize history schema")?;
        Ok(Self { conn })
    }

    pub fn insert(&self, snapshot: &ResponseSnapshot) -> Result<()> {
        let payload = serde_json::to_string(snapshot).context("failed to serialize response")?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO responses
                 (id, request_id, name, method, url, status, duration_ms, created_at, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    snapshot.id,
                    snapshot.request_id,
                    snapshot.request_name,
                    snapshot.method,
                    snapshot.url,
                    snapshot.status,
                    snapshot.duration_ms as i64,
                    snapshot.created_at,
                    payload,
                ],
            )
            .context("failed to insert response into history")?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<ResponseSnapshot>> {
        let payload: Option<String> = self
            .conn
            .query_row("SELECT payload FROM responses WHERE id = ?1", params![id], |row| row.get(0))
            .optional()
            .context("failed to query response")?;
        payload
            .map(|raw| serde_json::from_str(&raw).context("failed to deserialize response"))
            .transpose()
    }

    fn query(&self, sql: &str, param: &str, limit: usize) -> Result<Vec<ResponseSnapshot>> {
        let mut stmt = self.conn.prepare(sql).context("failed to prepare history query")?;
        let rows = stmt
            .query_map(params![param, limit as i64], |row| {
                let payload: String = row.get(0)?;
                Ok(payload)
            })
            .context("failed to query history")?;
        rows.map(|row| {
            let raw = row.context("failed to read history row")?;
            serde_json::from_str(&raw).context("failed to deserialize history row")
        })
        .collect()
    }

    pub fn list(&self, limit: usize) -> Result<Vec<ResponseSnapshot>> {
        self.query(
            "SELECT payload FROM responses ORDER BY created_at DESC LIMIT ?2",
            "",
            limit,
        )
    }

    pub fn search(&self, keyword: &str, limit: usize) -> Result<Vec<ResponseSnapshot>> {
        self.query(
            "SELECT payload FROM responses
             WHERE url LIKE '%' || ?1 || '%' OR name LIKE '%' || ?1 || '%'
                OR payload LIKE '%' || ?1 || '%'
             ORDER BY created_at DESC LIMIT ?2",
            keyword,
            limit,
        )
    }

    pub fn for_request(&self, request_id: &str, limit: usize) -> Result<Vec<ResponseSnapshot>> {
        self.query(
            "SELECT payload FROM responses WHERE request_id = ?1 ORDER BY created_at DESC LIMIT ?2",
            request_id,
            limit,
        )
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM responses WHERE id = ?1", params![id])
            .context("failed to delete history entry")?;
        Ok(())
    }

    pub fn clear(&self) -> Result<()> {
        self.conn
            .execute("DELETE FROM responses", [])
            .context("failed to clear history")?;
        Ok(())
    }

    pub fn count(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM responses", [], |row| row.get(0))
            .context("failed to count history entries")?;
        Ok(count as usize)
    }
}

pub fn history_path(workspace: &Path) -> PathBuf {
    workspace.join("history.sqlite3")
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiforge_core::{RequestIR, ResponseMeta};

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("apiforge-history-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn snapshot(id: &str, url: &str, status: u16, name: &str) -> ResponseSnapshot {
        let mut request = RequestIR::default();
        request.id = "req-common".to_owned();
        let meta = ResponseMeta {
            status,
            status_text: "OK".to_owned(),
            headers: vec![],
            content_type: "application/json".to_owned(),
        };
        let mut response = ResponseSnapshot::new(meta, &request, 12, format!(r#"{{"id":"{id}"}}"#));
        response.id = id.to_owned();
        response.url = url.to_owned();
        response.request_name = name.to_owned();
        response
    }

    #[test]
    fn inserts_lists_searches_and_deletes() {
        let dir = temp_dir();
        let store = HistoryStore::open(&history_path(&dir)).unwrap();
        store.insert(&snapshot("a", "https://x.com/users", 200, "Users")).unwrap();
        store.insert(&snapshot("b", "https://y.com/orders", 500, "Orders")).unwrap();
        assert_eq!(store.count().unwrap(), 2);

        let list = store.list(10).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|r| r.id == "a"));

        let found = store.search("orders", 10).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "b");

        let found = store.for_request(&list[0].request_id, 10).unwrap();
        assert_eq!(found.len(), 2);

        let one = store.get("a").unwrap().unwrap();
        assert_eq!(one.status, 200);
        assert_eq!(one.body, r#"{"id":"a"}"#);

        store.delete("a").unwrap();
        assert_eq!(store.count().unwrap(), 1);
        store.clear().unwrap();
        assert_eq!(store.count().unwrap(), 0);

        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reopening_database_preserves_schema_and_data() {
        let dir = temp_dir();
        let path = history_path(&dir);
        {
            let store = HistoryStore::open(&path).unwrap();
            store.insert(&snapshot("persist", "https://x.com", 201, "P")).unwrap();
        }
        let store = HistoryStore::open(&path).unwrap();
        assert_eq!(store.get("persist").unwrap().unwrap().status, 201);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
