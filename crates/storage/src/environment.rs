//! 环境变量持久化（TOML），支持敏感字段掩码。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub secret: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub variables: Vec<EnvVar>,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Dev".to_owned(),
            variables: Vec::new(),
        }
    }
}

impl Environment {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>, secret: bool) {
        let key = key.into();
        if let Some(item) = self.variables.iter_mut().find(|v| v.key == key) {
            item.value = value.into();
            item.secret = secret;
        } else {
            self.variables.push(EnvVar { key, value: value.into(), secret });
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.variables.retain(|v| v.key != key);
    }

    /// 生成变量引擎使用的 HashMap；`reveal_secrets=false` 时用掩码替代敏感值。
    pub fn as_map(&self, reveal_secrets: bool) -> HashMap<String, String> {
        self.variables
            .iter()
            .map(|item| {
                let value = if item.secret && !reveal_secrets {
                    "••••••••".to_owned()
                } else {
                    item.value.clone()
                };
                (item.key.clone(), value)
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvironmentFile {
    #[serde(default = "current_version")]
    pub version: u32,
    pub active_id: String,
    pub environments: Vec<Environment>,
}

fn current_version() -> u32 {
    1
}

impl Default for EnvironmentFile {
    fn default() -> Self {
        Self {
            version: 1,
            active_id: String::new(),
            environments: Vec::new(),
        }
    }
}

impl EnvironmentFile {
    pub fn add(&mut self, name: impl Into<String>) -> &Environment {
        let env = Environment::new(name);
        if self.active_id.is_empty() {
            self.active_id = env.id.clone();
        }
        self.environments.push(env);
        self.environments.last().unwrap()
    }

    pub fn active(&self) -> Option<&Environment> {
        self.environments.iter().find(|e| e.id == self.active_id)
    }

    pub fn active_map(&self, reveal_secrets: bool) -> HashMap<String, String> {
        self.active()
            .map(|e| e.as_map(reveal_secrets))
            .unwrap_or_default()
    }
}

pub fn environment_path(workspace: &Path) -> PathBuf {
    workspace.join("environments.toml")
}

pub fn save_environments(path: &Path, file: &EnvironmentFile) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory: {}", parent.display()))?;
    }
    let content = toml::to_string_pretty(file).context("failed to serialize environments")?;
    std::fs::write(path, content)
        .with_context(|| format!("failed to write environments: {}", path.display()))?;
    Ok(())
}

pub fn load_environments(path: &Path) -> Result<EnvironmentFile> {
    if !path.exists() {
        return Ok(EnvironmentFile::default());
    }
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read environments: {}", path.display()))?;
    toml::from_str(&content).context("failed to parse environments TOML")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("apiforge-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn roundtrips_environments_and_masks_secrets() {
        let dir = temp_dir();
        let path = environment_path(&dir);
        let mut file = EnvironmentFile::default();
        let dev = file.add("Dev");
        let dev_id = dev.id.clone();
        let dev = file.environments.iter_mut().find(|e| e.id == dev_id).unwrap();
        dev.set("BASE_URL", "https://dev.example.com", false);
        dev.set("TOKEN", "super-secret", true);
        save_environments(&path, &file).unwrap();

        let loaded = load_environments(&path).unwrap();
        assert_eq!(loaded, file);
        assert_eq!(loaded.active_map(false).get("BASE_URL").unwrap(), "https://dev.example.com");
        assert_eq!(loaded.active_map(false).get("TOKEN").unwrap(), "••••••••");
        assert_eq!(loaded.active_map(true).get("TOKEN").unwrap(), "super-secret");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_yields_empty_environment_set() {
        let dir = temp_dir();
        let file = load_environments(&environment_path(&dir)).unwrap();
        assert!(file.environments.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
