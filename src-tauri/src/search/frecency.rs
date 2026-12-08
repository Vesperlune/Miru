use crate::config::data_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppUsage {
    pub launch_count: u32,
    pub last_used_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FrecencyStore {
    pub apps: HashMap<String, AppUsage>,
    /// Keyed by lowercase query -> (app_id -> count)
    pub query_affinity: HashMap<String, HashMap<String, u32>>,
}

impl FrecencyStore {
    pub fn file_path() -> PathBuf {
        data_dir().join("frecency.json")
    }

    pub fn load() -> Self {
        match fs::read_to_string(Self::file_path()) {
            Ok(txt) => serde_json::from_str::<Self>(&txt).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = data_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("创建热度目录失败: {e}"))?;
        let json = serde_json::to_string(self).map_err(|e| format!("序列化热度数据失败: {e}"))?;
        let tmp = dir.join("frecency.json.tmp");
        fs::write(&tmp, json).map_err(|e| format!("写入临时热度文件失败: {e}"))?;
        fs::rename(&tmp, Self::file_path()).map_err(|e| format!("保存热度数据失败: {e}"))?;
        Ok(())
    }

    pub fn record_launch(&mut self, app_id: &str, query: &str) {
        let now = now_secs();
        let entry = self.apps.entry(app_id.to_string()).or_default();
        entry.launch_count = entry.launch_count.saturating_add(1);
        entry.last_used_secs = now;

        let q = query.trim().to_lowercase();
        if !q.is_empty() && q.chars().count() <= 24 {
            let map = self.query_affinity.entry(q).or_default();
            let cnt = map.entry(app_id.to_string()).or_default();
            *cnt = cnt.saturating_add(1);
            // Cap total stored queries to prevent unbounded growth
            if self.query_affinity.len() > 400 {
                if let Some(first_key) = self.query_affinity.keys().next().cloned() {
                    self.query_affinity.remove(&first_key);
                }
            }
        }
    }

    pub fn global_bonus(&self, app_id: &str, now_secs_val: u64) -> f64 {
        let Some(usage) = self.apps.get(app_id) else {
            return 0.0;
        };
        let dt_days = now_secs_val.saturating_sub(usage.last_used_secs) as f64 / 86400.0;
        let decay = (-std::f64::consts::LN_2 * dt_days / 14.0).exp();
        let raw = (usage.launch_count as f64) * 32.0 * decay;
        raw.min(220.0)
    }

    pub fn query_bonus(&self, app_id: &str, query_lower: &str) -> f64 {
        if query_lower.is_empty() {
            return 0.0;
        }
        let exact = self
            .query_affinity
            .get(query_lower)
            .and_then(|m| m.get(app_id))
            .copied()
            .unwrap_or(0) as f64;
        if exact > 0.0 {
            return (exact * 110.0).min(350.0);
        }
        // Also check prefix matches of recorded queries (e.g. learned "w" -> boosts "wx")
        let mut best = 0.0_f64;
        for (stored_q, apps_map) in &self.query_affinity {
            if stored_q.starts_with(query_lower) || query_lower.starts_with(stored_q) {
                if let Some(&cnt) = apps_map.get(app_id) {
                    best = best.max((cnt as f64 * 45.0).min(180.0));
                }
            }
        }
        best
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
