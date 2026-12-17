use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::Path;
use std::time::Duration;

pub const MIN_TICK_HZ: u32 = 40;
pub const MAX_TICK_HZ: u32 = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ServerConfig {
    pub bind_addr: String,
    pub tick_hz: u32,
    pub room_ttl_secs: u64,
    pub cleanup_interval_secs: u64,
    pub max_players_per_room: usize,
    pub max_rooms: usize,
    pub telemetry_log_interval_secs: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:9001".to_string(),
            tick_hz: 50,
            room_ttl_secs: 600,
            cleanup_interval_secs: 5,
            max_players_per_room: 10,
            max_rooms: 100,
            telemetry_log_interval_secs: 10,
        }
    }
}

impl ServerConfig {
    /// Load configuration from `BANGBANG_CONFIG_FILE` (or `config.local.json` if it exists),
    /// then apply environment variable overrides.
    pub fn load() -> Result<Self, String> {
        let mut cfg = Self::default();

        let config_path =
            env::var("BANGBANG_CONFIG_FILE").unwrap_or_else(|_| "config.local.json".to_string());
        if Path::new(&config_path).exists() {
            let content = fs::read_to_string(&config_path)
                .map_err(|e| format!("failed to read config file '{}': {}", config_path, e))?;
            cfg = serde_json::from_str(&content)
                .map_err(|e| format!("failed to parse config file '{}': {}", config_path, e))?;
        }

        if let Ok(v) = env::var("BANGBANG_BIND_ADDR") {
            if !v.trim().is_empty() {
                cfg.bind_addr = v;
            }
        }
        if let Ok(v) = env::var("BANGBANG_TICK_HZ") {
            cfg.tick_hz = v
                .parse()
                .map_err(|e| format!("invalid BANGBANG_TICK_HZ '{}': {}", v, e))?;
        }
        if let Ok(v) = env::var("BANGBANG_ROOM_TTL_SECS") {
            cfg.room_ttl_secs = v
                .parse()
                .map_err(|e| format!("invalid BANGBANG_ROOM_TTL_SECS '{}': {}", v, e))?;
        }
        if let Ok(v) = env::var("BANGBANG_CLEANUP_INTERVAL_SECS") {
            cfg.cleanup_interval_secs = v
                .parse()
                .map_err(|e| format!("invalid BANGBANG_CLEANUP_INTERVAL_SECS '{}': {}", v, e))?;
        }
        if let Ok(v) = env::var("BANGBANG_MAX_PLAYERS_PER_ROOM") {
            cfg.max_players_per_room = v
                .parse()
                .map_err(|e| format!("invalid BANGBANG_MAX_PLAYERS_PER_ROOM '{}': {}", v, e))?;
        }
        if let Ok(v) = env::var("BANGBANG_MAX_ROOMS") {
            cfg.max_rooms = v
                .parse()
                .map_err(|e| format!("invalid BANGBANG_MAX_ROOMS '{}': {}", v, e))?;
        }
        if let Ok(v) = env::var("BANGBANG_TELEMETRY_LOG_INTERVAL_SECS") {
            cfg.telemetry_log_interval_secs = v.parse().map_err(|e| {
                format!(
                    "invalid BANGBANG_TELEMETRY_LOG_INTERVAL_SECS '{}': {}",
                    v, e
                )
            })?;
        }

        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.tick_hz < MIN_TICK_HZ || self.tick_hz > MAX_TICK_HZ {
            return Err(format!(
                "tick_hz must be between {} and {} Hz, got {}",
                MIN_TICK_HZ, MAX_TICK_HZ, self.tick_hz
            ));
        }
        if self.max_players_per_room == 0 {
            return Err("max_players_per_room must be >= 1".to_string());
        }
        if self.max_rooms == 0 {
            return Err("max_rooms must be >= 1".to_string());
        }
        if self.room_ttl_secs == 0 {
            return Err("room_ttl_secs must be >= 1".to_string());
        }
        if self.cleanup_interval_secs == 0 {
            return Err("cleanup_interval_secs must be >= 1".to_string());
        }
        Ok(())
    }

    pub fn tick_duration(&self) -> Duration {
        Duration::from_secs_f64(1.0 / f64::from(self.tick_hz))
    }

    pub fn room_ttl(&self) -> Duration {
        Duration::from_secs(self.room_ttl_secs)
    }

    pub fn cleanup_interval(&self) -> Duration {
        Duration::from_secs(self.cleanup_interval_secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid_and_isolated() {
        let cfg = ServerConfig::default();
        assert_eq!(cfg.bind_addr, "127.0.0.1:9001");
        assert_eq!(cfg.tick_hz, 50);
        assert!(cfg.validate().is_ok());
        assert_eq!(cfg.tick_duration(), Duration::from_millis(20));
    }

    #[test]
    fn tick_hz_bounds_enforced() {
        let mut cfg = ServerConfig::default();
        cfg.tick_hz = 39;
        assert!(cfg.validate().is_err());

        cfg.tick_hz = 40;
        assert!(cfg.validate().is_ok());

        cfg.tick_hz = 50;
        assert!(cfg.validate().is_ok());

        cfg.tick_hz = 51;
        assert!(cfg.validate().is_err());
    }
}
