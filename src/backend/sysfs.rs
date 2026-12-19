use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub fn read_trimmed(path: &Path) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    let trimmed = s.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn read_attr(dir: &Path, name: &str) -> Option<String> {
    read_trimmed(&dir.join(name))
}

pub fn read_u32(dir: &Path, name: &str) -> Option<u32> {
    let s = read_attr(dir, name)?;
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

pub fn read_u64(dir: &Path, name: &str) -> Option<u64> {
    read_attr(dir, name)?.parse::<u64>().ok()
}

pub fn read_hex_u8(dir: &Path, name: &str) -> Option<u8> {
    let s = read_attr(dir, name)?;
    let cleaned = s.trim_start_matches("0x").trim_start_matches("0X");
    u8::from_str_radix(cleaned, 16).ok()
}

pub fn read_hex_u16(dir: &Path, name: &str) -> Option<u16> {
    let s = read_attr(dir, name)?;
    let cleaned = s.trim_start_matches("0x").trim_start_matches("0X");
    u16::from_str_radix(cleaned, 16).ok()
}

pub fn read_symlink_basename(path: &Path) -> Option<String> {
    let target = fs::read_link(path).ok()?;
    target.file_name().map(|n| n.to_string_lossy().to_string())
}

/// Collect readable small text attributes directly in `dir` for raw sysfs inspection.
pub fn collect_raw_sysfs(dir: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return map;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        // Skip binary/write-only/huge attributes
        if matches!(
            name.as_str(),
            "descriptors" | "edid" | "remove" | "uevent" | "config" | "resource"
        ) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_file() {
            if let Ok(bytes) = fs::read(&path) {
                if bytes.len() <= 256 {
                    if let Ok(text) = String::from_utf8(bytes) {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() && !trimmed.contains('\0') {
                            map.insert(name, trimmed.to_string());
                        }
                    }
                }
            }
        }
    }
    map
}
