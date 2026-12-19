use crate::backend::model::SystemSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortAnnotation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_max_speed_mbps: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortStore {
    pub ports: BTreeMap<String, PortAnnotation>,
}

impl PortStore {
    pub fn default_path() -> PathBuf {
        if let Ok(xdg) = env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("pinout").join("ports.json");
            }
        }
        if let Ok(home) = env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("pinout")
                .join("ports.json");
        }
        PathBuf::from("pinout-ports.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &PathBuf) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        self.save_to(&Self::default_path());
    }

    pub fn save_to(&self, path: &PathBuf) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    /// Set (or clear if empty) a custom nickname for a physical port key, then save.
    pub fn set_nickname(&mut self, port_key: &str, nickname: Option<String>) {
        let cleaned = nickname
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let entry = self.ports.entry(port_key.to_string()).or_default();
        entry.nickname = cleaned;
        if entry.nickname.is_none() && entry.verified_max_speed_mbps.is_none() {
            self.ports.remove(port_key);
        }
        self.save();
    }

    /// Apply stored nicknames & verified speeds onto a fresh `SystemSnapshot`,
    /// and automatically record any newly observed higher negotiated speeds!
    pub fn apply_and_record(&mut self, snapshot: &mut SystemSnapshot) -> bool {
        let mut dirty = false;

        for ctrl in &mut snapshot.usb_controllers {
            for phys in &mut ctrl.physical_ports {
                let key = phys.storage_key.clone();

                // Check if the currently attached device negotiated a speed higher than recorded
                if let Some(dev) = &phys.device {
                    if let Some(spd) = dev.speed_mbps {
                        if spd > 0 {
                            let entry = self.ports.entry(key.clone()).or_default();
                            if spd > entry.verified_max_speed_mbps.unwrap_or(0) {
                                entry.verified_max_speed_mbps = Some(spd);
                                dirty = true;
                            }
                        }
                    }
                }

                // Hydrate PhysicalUsbPort from store
                if let Some(ann) = self.ports.get(&key) {
                    phys.nickname = ann.nickname.clone();
                    phys.verified_max_speed_mbps = ann.verified_max_speed_mbps;
                    if let Some(nick) = &ann.nickname {
                        phys.display_label = nick.clone();
                    }
                }
            }
        }

        if dirty {
            self.save();
        }
        dirty
    }
}
