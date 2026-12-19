use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

fn read_into_buf(path: &Path, buf: &mut [u8]) -> Option<usize> {
    let mut file = File::open(path).ok()?;
    let mut len = 0;
    while len < buf.len() {
        match file.read(&mut buf[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    Some(len)
}

/// Read a small sysfs text file into a stack buffer with zero heap allocation.
fn read_stack_str<'a>(path: &Path, buf: &'a mut [u8]) -> Option<&'a str> {
    let len = read_into_buf(path, buf)?;
    let s = std::str::from_utf8(&buf[..len]).ok()?.trim();
    if s.is_empty() { None } else { Some(s) }
}

pub fn read_trimmed(path: &Path) -> Option<String> {
    let mut s = fs::read_to_string(path).ok()?;
    let trimmed_len = s.trim_end().len();
    s.truncate(trimmed_len);
    let leading = s.len() - s.trim_start().len();
    if leading > 0 {
        s.drain(..leading);
    }
    if s.is_empty() { None } else { Some(s) }
}

pub fn read_attr(dir: &Path, name: &str) -> Option<String> {
    read_trimmed(&dir.join(name))
}

pub fn read_u32(dir: &Path, name: &str) -> Option<u32> {
    let mut buf = [0u8; 64];
    let s = read_stack_str(&dir.join(name), &mut buf)?;
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

pub fn read_u64(dir: &Path, name: &str) -> Option<u64> {
    let mut buf = [0u8; 64];
    read_stack_str(&dir.join(name), &mut buf)?.parse::<u64>().ok()
}

pub fn read_hex_u8(dir: &Path, name: &str) -> Option<u8> {
    let mut buf = [0u8; 32];
    let s = read_stack_str(&dir.join(name), &mut buf)?;
    let cleaned = s.trim_start_matches("0x").trim_start_matches("0X");
    u8::from_str_radix(cleaned, 16).ok()
}

pub fn read_hex_u16(dir: &Path, name: &str) -> Option<u16> {
    let mut buf = [0u8; 32];
    let s = read_stack_str(&dir.join(name), &mut buf)?;
    let cleaned = s.trim_start_matches("0x").trim_start_matches("0X");
    u16::from_str_radix(cleaned, 16).ok()
}

pub fn read_symlink_basename(path: &Path) -> Option<String> {
    let target = fs::read_link(path).ok()?;
    target.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// Collect readable small text attributes directly in `dir` for raw sysfs inspection.
/// Uses a single 257-byte stack buffer so binary, write-only, or large files cause zero heap allocation.
pub fn collect_raw_sysfs(dir: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return map;
    };
    let mut buf = [0u8; 257];
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let name = fname.to_string_lossy();
        // Skip binary/write-only/huge attributes
        if matches!(
            name.as_ref(),
            "descriptors" | "edid" | "remove" | "uevent" | "config" | "resource"
        ) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let Some(len) = read_into_buf(&path, &mut buf) else {
            continue;
        };
        if len == 0 || len > 256 {
            continue;
        }
        let bytes = &buf[..len];
        if bytes.contains(&0) {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(bytes) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                map.insert(name.into_owned(), trimmed.to_string());
            }
        }
    }
    map
}
