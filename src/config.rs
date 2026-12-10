//! Persistent configuration and version-tracking state.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::util;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Absolute path to the classic Spotify executable. Empty means auto-detect.
    pub spotify_path: String,
    /// Absolute path to spicetify.exe, resolved with `where spicetify` at startup.
    pub spicetify_path: String,
    /// Ordered command line sequence. The leading `spicetify` token is replaced
    /// with the absolute executable path before launching.
    pub commands: Vec<String>,
    pub poll_interval_ms: u64,
    pub snooze_hours: u64,
    /// Relaunch Spotify after a successful patch when it is no longer running.
    pub relaunch_spotify_after_patch: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            spotify_path: util::default_spotify_path()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            spicetify_path: String::new(),
            commands: vec!["spicetify update".to_string(), "spicetify apply".to_string()],
            poll_interval_ms: 1500,
            snooze_hours: 24,
            relaunch_spotify_after_patch: true,
        }
    }
}

impl Config {
    /// Loads the configuration, creating it with defaults when it is missing or invalid.
    pub fn load(path: &Path) -> (Self, bool) {
        let mut created = false;
        let config = match fs::read(path) {
            Ok(bytes) => match serde_json::from_slice::<Config>(strip_bom(&bytes)) {
                Ok(config) => config,
                Err(_) => {
                    let backup = path.with_extension("json.invalid");
                    let _ = fs::rename(path, backup);
                    created = true;
                    Config::default()
                }
            },
            Err(_) => {
                created = true;
                Config::default()
            }
        };

        let config = Self::normalize(config);
        if created {
            let _ = config.save(path);
        }
        (config, created)
    }

    fn normalize(mut config: Config) -> Self {
        if config.commands.is_empty() {
            config.commands = Config::default().commands;
        }
        if config.poll_interval_ms < 250 {
            config.poll_interval_ms = 250;
        }
        if config.poll_interval_ms > 60_000 {
            config.poll_interval_ms = 60_000;
        }
        if config.snooze_hours == 0 {
            config.snooze_hours = 1;
        }
        if config.spotify_path.trim().is_empty() {
            config.spotify_path = Config::default().spotify_path;
        }
        config
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let serialized = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        util::atomic_write(path, &serialized)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_seen_version: Option<String>,
    pub last_patched_version: Option<String>,
    pub last_dismissed_version: Option<String>,
    /// Unix timestamp in seconds.
    pub last_dismissed_at: Option<u64>,
}

impl State {
    /// Loads state, returning defaults when the file is missing or unreadable.
    pub fn load(path: &Path) -> (Self, bool) {
        match fs::read(path) {
            Ok(bytes) => match serde_json::from_slice::<State>(strip_bom(&bytes)) {
                Ok(state) => (state, true),
                Err(_) => (State::default(), false),
            },
            Err(_) => (State::default(), false),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let serialized = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        util::atomic_write(path, &serialized)
    }

    pub fn is_first_run(&self) -> bool {
        self.last_seen_version.is_none()
    }
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
    pub state_file: PathBuf,
    pub log_file: PathBuf,
}

impl Paths {
    pub fn discover() -> Option<Self> {
        let data_dir = util::data_directory()?;
        Some(Self {
            config_file: data_dir.join("config.json"),
            state_file: data_dir.join("state.json"),
            log_file: data_dir.join("spotifyguard.log"),
            data_dir,
        })
    }
}
