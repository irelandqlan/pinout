use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::sync::{Mutex, OnceLock};

const USB_IDS_PATHS: &[&str] = &[
    "/usr/share/hwdata/usb.ids",
    "/run/host/usr/share/hwdata/usb.ids",
    "/app/share/hwdata/usb.ids",
    "/usr/share/misc/usb.ids",
    "/run/host/usr/share/misc/usb.ids",
    "/usr/share/usb.ids",
];

const PCI_IDS_PATHS: &[&str] = &[
    "/usr/share/hwdata/pci.ids",
    "/run/host/usr/share/hwdata/pci.ids",
    "/app/share/hwdata/pci.ids",
    "/usr/share/misc/pci.ids",
    "/run/host/usr/share/misc/pci.ids",
    "/usr/share/pci.ids",
];

#[derive(Default)]
struct IdsCache {
    vendors: HashMap<u16, Option<String>>,
    products: HashMap<(u16, u16), Option<String>>,
}

/// Low-memory hardware ID resolver backed by `/usr/share/hwdata/{usb,pci}.ids`.
///
/// Instead of eagerly loading tens of thousands of entries (~8–12 MB RSS) into memory,
/// this resolver streams the IDs file with a small `BufReader` buffer, resolves only the
/// requested IDs (stopping early once matched), and caches only the handful of IDs present
/// on this system.
pub struct HwIds {
    usb: Mutex<IdsCache>,
    pci: Mutex<IdsCache>,
}

static HW_IDS: OnceLock<HwIds> = OnceLock::new();

impl HwIds {
    pub fn global() -> &'static HwIds {
        HW_IDS.get_or_init(|| Self {
            usb: Mutex::new(IdsCache::default()),
            pci: Mutex::new(IdsCache::default()),
        })
    }

    pub fn usb_pair(&self, vid: &str, pid: &str) -> (Option<String>, Option<String>) {
        let Some(v) = parse_hex_id(vid) else {
            return (None, None);
        };
        let p = parse_hex_id(pid);
        lookup_pair(&self.usb, USB_IDS_PATHS, v, p)
    }

    pub fn pci_vendor(&self, vid: &str) -> Option<String> {
        let v = parse_hex_id(vid)?;
        lookup_pair(&self.pci, PCI_IDS_PATHS, v, None).0
    }

    /// Resolve a PCI `(vid, did)` pair via streaming lookup and cache the result.
    pub fn pci_pair(&self, vid: &str, did: &str) -> (Option<String>, Option<String>) {
        let Some(v) = parse_hex_id(vid) else {
            return (None, None);
        };
        let d = parse_hex_id(did);
        lookup_pair(&self.pci, PCI_IDS_PATHS, v, d)
    }
}

/// Format a vendor/device pair without duplicating the 4-arm match across scanners.
pub fn format_vendor_device(vendor: Option<&str>, device: Option<&str>) -> Option<String> {
    match (vendor, device) {
        (Some(v), Some(d)) => Some(format!("{v} {d}")),
        (None, Some(d)) => Some(d.to_string()),
        (Some(v), None) => Some(v.to_string()),
        (None, None) => None,
    }
}

fn parse_hex_id(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    let cleaned = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if cleaned.is_empty() {
        return None;
    }
    u16::from_str_radix(cleaned, 16).ok()
}

fn parse_4hex_prefix(s: &str) -> Option<u16> {
    let bytes = s.as_bytes();
    if bytes.len() < 4 || !bytes[..4].iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u16::from_str_radix(&s[..4], 16).ok()
}

fn lookup_pair(
    cache_lock: &Mutex<IdsCache>,
    paths: &[&str],
    vid: u16,
    pid: Option<u16>,
) -> (Option<String>, Option<String>) {
    {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        let vendor_hit = cache.vendors.get(&vid);
        let prod_hit = pid.and_then(|p| cache.products.get(&(vid, p)));
        if let Some(v) = vendor_hit
            && (pid.is_none() || prod_hit.is_some())
        {
            return (v.clone(), prod_hit.cloned().flatten());
        }
    }

    let mut targets: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
    let list = targets.entry(vid).or_default();
    if let Some(p) = pid {
        list.push(p);
    }
    resolve_and_store(cache_lock, paths, targets);

    let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
    let v = cache.vendors.get(&vid).cloned().flatten();
    let p = pid.and_then(|p| cache.products.get(&(vid, p)).cloned().flatten());
    (v, p)
}

fn resolve_and_store(
    cache_lock: &Mutex<IdsCache>,
    paths: &[&str],
    targets: BTreeMap<u16, Vec<u16>>,
) {
    let Some(file) = paths.iter().find_map(|p| File::open(p).ok()) else {
        // Cache misses so we don't repeatedly stat missing files.
        let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (vid, pids) in targets {
            cache.vendors.entry(vid).or_insert(None);
            for pid in pids {
                cache.products.entry((vid, pid)).or_insert(None);
            }
        }
        return;
    };

    let reader = BufReader::with_capacity(8 * 1024, file);
    let (found_vendors, found_products) = scan_ids_stream(reader, &targets);

    let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
    for (vid, pids) in targets {
        cache.vendors.insert(vid, found_vendors.get(&vid).cloned());
        for pid in pids {
            cache
                .products
                .insert((vid, pid), found_products.get(&(vid, pid)).cloned());
        }
    }
}

/// Stream a `usb.ids` / `pci.ids` reader using a single reusable line buffer,
/// collecting only the requested vendors and product/device IDs.
pub(crate) fn scan_ids_stream(
    mut reader: impl BufRead,
    targets: &BTreeMap<u16, Vec<u16>>,
) -> (HashMap<u16, String>, HashMap<(u16, u16), String>) {
    let mut found_vendors = HashMap::new();
    let mut found_products = HashMap::new();

    if targets.is_empty() {
        return (found_vendors, found_products);
    }

    let mut line = String::with_capacity(128);
    let mut current_vendor: Option<u16> = None;
    let mut current_remaining_pids: usize = 0;
    let mut vendors_left = targets.len();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }

        let trimmed_line = line.trim_end_matches(['\r', '\n']);
        if trimmed_line.is_empty() || trimmed_line.starts_with('#') {
            continue;
        }
        // Stop at classes section (`C 00 ...`)
        if trimmed_line.starts_with("C ")
            || trimmed_line.starts_with("AT ")
            || trimmed_line.starts_with("HID ")
        {
            break;
        }
        // Skip subsystem / interface lines
        if trimmed_line.starts_with("\t\t") {
            continue;
        }
        if let Some(rest) = trimmed_line.strip_prefix('\t') {
            if let Some(vid) = current_vendor
                && current_remaining_pids > 0
                && rest.len() >= 6
                && let Some(pid) = parse_4hex_prefix(rest)
                && let Some(target_pids) = targets.get(&vid)
                && target_pids.contains(&pid)
                && !found_products.contains_key(&(vid, pid))
            {
                let name = rest[4..].trim();
                if !name.is_empty() {
                    found_products.insert((vid, pid), name.to_string());
                    current_remaining_pids -= 1;
                    if current_remaining_pids == 0 && vendors_left == 0 {
                        break;
                    }
                }
            }
            continue;
        }

        // Entering a new vendor section: stop early if all requested vendors & their PIDs are done.
        if current_vendor.is_some() && vendors_left == 0 {
            break;
        }

        current_vendor = None;
        current_remaining_pids = 0;

        if trimmed_line.len() >= 6
            && let Some(vid) = parse_4hex_prefix(trimmed_line)
            && let Some(target_pids) = targets.get(&vid)
        {
            let name = trimmed_line[4..].trim();
            if !name.is_empty() {
                found_vendors.insert(vid, name.to_string());
                current_vendor = Some(vid);
                current_remaining_pids = target_pids.len();
                vendors_left = vendors_left.saturating_sub(1);
                if vendors_left == 0 && current_remaining_pids == 0 {
                    break;
                }
            }
        }
    }

    (found_vendors, found_products)
}

/// Human-readable USB class/subclass description without heap-allocating static names.
pub fn usb_class_name(class: u8, subclass: u8, protocol: u8) -> Cow<'static, str> {
    let s = match (class, subclass, protocol) {
        (0x00, _, _) => "Defined at Interface level",
        (0x01, 0x01, _) => "Audio (Control)",
        (0x01, 0x02, _) => "Audio (Streaming)",
        (0x01, 0x03, _) => "Audio (MIDI Streaming)",
        (0x01, _, _) => "Audio",
        (0x02, 0x02, _) => "Communications (ACM / Serial)",
        (0x02, 0x06, _) => "Communications (Ethernet ECM)",
        (0x02, 0x0d, _) => "Communications (Ethernet NCM)",
        (0x02, _, _) => "Communications / CDC",
        (0x03, 0x01, 0x01) => "HID (Keyboard)",
        (0x03, 0x01, 0x02) => "HID (Mouse)",
        (0x03, _, _) => "Human Interface Device (HID)",
        (0x05, _, _) => "Physical / Force Feedback",
        (0x06, _, _) => "Still Imaging / Camera (PTP/MTP)",
        (0x07, _, _) => "Printer",
        (0x08, 0x06, 0x50) => "Mass Storage (Bulk-Only)",
        (0x08, 0x06, 0x62) => "Mass Storage (UAS)",
        (0x08, _, _) => "Mass Storage",
        (0x09, 0x00, 0x00) => "Hub (Full Speed)",
        (0x09, 0x00, 0x01) => "Hub (Single TT)",
        (0x09, 0x00, 0x02) => "Hub (Multi TT)",
        (0x09, 0x00, 0x03) => "Hub (SuperSpeed)",
        (0x09, _, _) => "Hub",
        (0x0a, _, _) => "CDC Data",
        (0x0b, _, _) => "Smart Card",
        (0x0d, _, _) => "Content Security",
        (0x0e, 0x01, _) => "Video (Control)",
        (0x0e, 0x02, _) => "Video (Streaming)",
        (0x0e, _, _) => "Video (UVC)",
        (0x0f, _, _) => "Personal Healthcare",
        (0x10, _, _) => "Audio/Video Device",
        (0x11, _, _) => "Billboard Device (USB-C Alt Mode)",
        (0x12, _, _) => "USB Type-C Bridge",
        (0xdc, _, _) => "Diagnostic Device",
        (0xe0, 0x01, 0x01) => "Wireless (Bluetooth)",
        (0xe0, _, _) => "Wireless Controller",
        (0xef, 0x02, 0x01) => "Miscellaneous (Interface Association)",
        (0xef, _, _) => "Miscellaneous",
        (0xfe, 0x01, _) => "Application Specific (DFU Firmware Upgrade)",
        (0xfe, _, _) => "Application Specific",
        (0xff, _, _) => "Vendor Specific",
        _ => return Cow::Owned(format!("Class 0x{class:02x}")),
    };
    Cow::Borrowed(s)
}

/// Common USB-C Alt Mode SVID names.
pub fn svid_name(svid: &str) -> Cow<'static, str> {
    let lower = svid.trim_start_matches("0x").to_ascii_lowercase();
    let s = match lower.as_str() {
        "ff01" => "DisplayPort Alt Mode",
        "8087" => "Thunderbolt / Intel",
        "ff00" => "USB-IF SID",
        "04b4" => "Cypress Semiconductor",
        "05ac" => "Apple",
        "17ef" => "Lenovo",
        "045e" => "Microsoft",
        "18d1" => "Google",
        "04e8" => "Samsung",
        "03f0" => "HP",
        "413c" => "Dell",
        _ => return Cow::Owned(format!("SVID 0x{lower}")),
    };
    Cow::Borrowed(s)
}

/// Common 3-letter PnP monitor manufacturer IDs from EDID.
pub fn pnp_manufacturer_name(pnp: &str) -> Cow<'static, str> {
    let s = match pnp {
        "ACI" | "AUS" => "ASUS",
        "ACR" => "Acer",
        "AOC" => "AOC",
        "APP" => "Apple",
        "AUO" => "AU Optronics",
        "BNQ" => "BenQ",
        "BOE" => "BOE",
        "CMN" | "CMO" => "Innolux / Chi Mei",
        "DEL" => "Dell",
        "EIZ" | "ENC" => "EIZO",
        "GBT" => "Gigabyte",
        "GSM" | "LGD" => "LG Display",
        "HKC" => "HKC",
        "HPN" | "HWP" => "HP",
        "HUA" => "Huawei",
        "IVM" => "Iiyama",
        "KTC" => "KTC",
        "LEN" => "Lenovo",
        "MSI" => "MSI",
        "NEC" => "NEC",
        "NVD" => "NVIDIA",
        "PHL" => "Philips",
        "SAM" | "SDC" => "Samsung",
        "SHP" => "Sharp",
        "SNY" => "Sony",
        "VSC" => "ViewSonic",
        "XMI" => "Xiaomi",
        _ => return Cow::Owned(pnp.to_string()),
    };
    Cow::Borrowed(s)
}
