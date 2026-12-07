//! The user's gamma configuration (`<config dir>/gamma/config.toml`) and data folder.

use anyhow::Result;
use gamma_core::project::RemoteCfg;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UserConfig {
    #[serde(default, rename = "remote")]
    pub remotes: Vec<RemoteCfg>,
    #[serde(default)]
    pub updates: Updates,
    #[serde(default)]
    pub agent: AgentCfg,
    /// Where new and imported projects go (default: `gamma` in the Documents folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<std::path::PathBuf>,
}

impl UserConfig {
    /// The folder new and imported projects go into.
    pub fn projects_dir(&self) -> std::path::PathBuf {
        self.projects.clone().unwrap_or_else(|| {
            dirs::document_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(std::env::temp_dir)
                .join("gamma")
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updates {
    /// `stable` or `beta`.
    #[serde(default = "stable")]
    pub channel: String,
    /// Check for updates automatically (the only network traffic gamma starts by itself).
    #[serde(default = "yes")]
    pub check: bool,
    /// Install the updates found without asking: the new version starts the
    /// next time gamma opens (on Windows, when gamma opens).
    #[serde(default)]
    pub install: bool,
    /// Whether the person has chosen how gamma updates (the app asks once).
    #[serde(default)]
    pub asked: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Updates {
            channel: stable(),
            check: true,
            install: false,
            asked: false,
        }
    }
}

fn stable() -> String {
    "stable".into()
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AgentCfg {
    /// `claude`, `codex`, an ACP agent gamma knows (`omp`, `opencode`, `gemini`,
    /// `goose`, `claude-code-acp`, `codex-acp`) or one of `acp` below.
    #[serde(default)]
    pub provider: Option<String>,
    /// Extra arguments for Claude Code.
    #[serde(default)]
    pub args: Vec<String>,
    /// More agents that speak the Agent Client Protocol over stdio:
    /// `[[agent.acp]] name = "My agent", command = "my-agent", args = ["acp"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acp: Vec<AcpAgentCfg>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AcpAgentCfg {
    /// Short name used to choose it (default: the name, lower case, dashes for spaces).
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    /// A program on PATH or its path.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

impl AcpAgentCfg {
    pub fn id(&self) -> String {
        self.id.clone().unwrap_or_else(|| {
            self.name
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .to_string()
        })
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(d) = std::env::var("GAMMA_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("gamma")
}

pub fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("GAMMA_DATA_DIR") {
        return PathBuf::from(d);
    }
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("gamma")
}

impl UserConfig {
    pub fn path() -> PathBuf {
        config_dir().join("config.toml")
    }
    pub fn load() -> UserConfig {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<()> {
        gamma_core::fsutil::atomic_write(&Self::path(), toml::to_string_pretty(self)?.as_bytes())
    }
}
