//! 本地集合文件（TOML，Git 友好），`RequestIR` 以 JSON 字符串内联保存。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use apiforge_core::RequestIR;
use serde::{Deserialize, Serialize};

fn current_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredRequest {
    pub id: String,
    #[serde(default)]
    pub folder_id: String,
    pub name: String,
    /// RequestIR 的 JSON 序列化文本
    pub ir_json: String,
}

impl StoredRequest {
    pub fn from_request(request: &RequestIR, folder_id: impl Into<String>) -> Result<Self> {
        Ok(Self {
            id: request.id.clone(),
            folder_id: folder_id.into(),
            name: request.name.clone(),
            ir_json: serde_json::to_string(request).context("failed to serialize RequestIR")?,
        })
    }

    pub fn to_request(&self) -> Result<RequestIR> {
        serde_json::from_str(&self.ir_json).context("failed to deserialize RequestIR")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Collection {
    #[serde(default = "current_version")]
    pub version: u32,
    pub name: String,
    pub folders: Vec<Folder>,
    pub requests: Vec<StoredRequest>,
}

impl Default for Collection {
    fn default() -> Self {
        Self {
            version: current_version(),
            name: "Default Collection".to_owned(),
            folders: Vec::new(),
            requests: Vec::new(),
        }
    }
}

impl Collection {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn add_folder(&mut self, name: impl Into<String>, parent_id: impl Into<String>) -> Folder {
        let folder = Folder {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            parent_id: parent_id.into(),
        };
        self.folders.push(folder.clone());
        folder
    }

    pub fn rename_folder(&mut self, id: &str, name: impl Into<String>) -> bool {
        if let Some(folder) = self.folders.iter_mut().find(|f| f.id == id) {
            folder.name = name.into();
            true
        } else {
            false
        }
    }

    pub fn remove_folder(&mut self, id: &str) -> usize {
        let before = self.folders.len();
        self.folders.retain(|f| f.id != id);
        // 删除文件夹时，其中的接口回到根目录，避免数据丢失。
        for request in &mut self.requests {
            if request.folder_id == id {
                request.folder_id.clear();
            }
        }
        before - self.folders.len()
    }

    pub fn add_request(&mut self, request: &RequestIR, folder_id: impl Into<String>) -> Result<()> {
        self.remove_request(&request.id);
        self.requests
            .push(StoredRequest::from_request(request, folder_id)?);
        Ok(())
    }

    pub fn remove_request(&mut self, id: &str) -> Option<StoredRequest> {
        let mut removed = None;
        self.requests.retain(|item| {
            if item.id == id {
                removed = Some(item.clone());
                false
            } else {
                true
            }
        });
        removed
    }

    pub fn find(&self, id: &str) -> Option<RequestIR> {
        self.requests
            .iter()
            .find(|item| item.id == id)
            .and_then(|item| item.to_request().ok())
    }
}

pub fn collection_path(workspace: &Path, name: &str) -> PathBuf {
    workspace
        .join("collections")
        .join(format!("{name}.toml"))
}

pub fn save_collection(path: &Path, collection: &Collection) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory: {}", parent.display()))?;
    }
    let content = toml::to_string_pretty(collection).context("failed to serialize collection")?;
    std::fs::write(path, content)
        .with_context(|| format!("failed to write collection: {}", path.display()))?;
    Ok(())
}

pub fn load_collection(path: &Path) -> Result<Collection> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read collection: {}", path.display()))?;
    toml::from_str(&content).context("failed to parse collection TOML")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("apiforge-collection-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_and_loads_collection_with_nested_items() {
        let dir = temp_dir();
        let path = collection_path(&dir, "smoke");
        let mut collection = Collection::new("Smoke");
        let auth = collection.add_folder("Auth", "");
        let mut ir = RequestIR::default();
        ir.name = "Login".to_owned();
        ir.method = "POST".to_owned();
        ir.url = "https://x.com/login".to_owned();
        ir.body = apiforge_core::BodyIR::Json(r#"{"u":"a"}"#.to_owned());
        collection.add_request(&ir, &auth.id).unwrap();
        save_collection(&path, &collection).unwrap();

        let loaded = load_collection(&path).unwrap();
        assert_eq!(loaded, collection);
        assert_eq!(loaded.requests.len(), 1);
        let back = loaded.find(&ir.id).unwrap();
        assert_eq!(back.name, "Login");
        assert_eq!(back.body, ir.body);
        assert_eq!(loaded.requests[0].folder_id, auth.id);

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mutators_keep_collection_consistent() {
        let mut collection = Collection::new("T");
        let folder = collection.add_folder("Old", "");
        let ir = RequestIR::default();
        collection.add_request(&ir, &folder.id).unwrap();
        assert!(collection.rename_folder(&folder.id, "New"));
        assert_eq!(collection.folders[0].name, "New");
        assert_eq!(collection.remove_folder(&folder.id), 1);
        assert_eq!(collection.requests[0].folder_id, "");
        assert!(collection.remove_request(&ir.id).is_some());
        assert!(collection.find(&ir.id).is_none());
    }

    #[test]
    fn rejects_corrupted_toml() {
        let dir = temp_dir();
        let path = dir.join("broken.toml");
        std::fs::write(&path, "not = [valid").unwrap();
        assert!(load_collection(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
