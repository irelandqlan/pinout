use std::collections::HashMap;
use std::fs;
use std::sync::OnceLock;

/// Cached lookup tables loaded lazily from `/usr/share/hwdata/{usb,pci}.ids`.
pub struct HwIds {
    usb_vendors: HashMap<String, String>,
    usb_products: HashMap<(String, String), String>,
    pci_vendors: HashMap<String, String>,
    pci_devices: HashMap<(String, String), String>,
}

static HW_IDS: OnceLock<HwIds> = OnceLock::new();

impl HwIds {
    pub fn global() -> &'static HwIds {
        HW_IDS.get_or_init(HwIds::load)
    }

    fn load() -> Self {
        let (usb_vendors, usb_products) = parse_ids_file(&[
            "/usr/share/hwdata/usb.ids",
            "/run/host/usr/share/hwdata/usb.ids",
            "/app/share/hwdata/usb.ids",
            "/usr/share/misc/usb.ids",
            "/run/host/usr/share/misc/usb.ids",
            "/usr/share/usb.ids",
        ]);
        let (pci_vendors, pci_devices) = parse_ids_file(&[
            "/usr/share/hwdata/pci.ids",
            "/run/host/usr/share/hwdata/pci.ids",
            "/app/share/hwdata/pci.ids",
            "/usr/share/misc/pci.ids",
            "/run/host/usr/share/misc/pci.ids",
            "/usr/share/pci.ids",
        ]);
        Self {
            usb_vendors,
            usb_products,
            pci_vendors,
            pci_devices,
        }
    }

    pub fn usb_vendor(&self, vid: &str) -> Option<&str> {
        self.usb_vendors.get(&vid.to_ascii_lowercase()).map(String::as_str)
    }

    pub fn usb_product(&self, vid: &str, pid: &str) -> Option<&str> {
        self.usb_products
            .get(&(vid.to_ascii_lowercase(), pid.to_ascii_lowercase()))
            .map(String::as_str)
    }

    pub fn pci_vendor(&self, vid: &str) -> Option<&str> {
        let key = vid.trim_start_matches("0x").to_ascii_lowercase();
        self.pci_vendors.get(&key).map(String::as_str)
    }

    pub fn pci_device(&self, vid: &str, did: &str) -> Option<&str> {
        let v = vid.trim_start_matches("0x").to_ascii_lowercase();
        let d = did.trim_start_matches("0x").to_ascii_lowercase();
        self.pci_devices.get(&(v, d)).map(String::as_str)
    }
}

fn parse_ids_file(paths: &[&str]) -> (HashMap<String, String>, HashMap<(String, String), String>) {
    let mut vendors = HashMap::new();
    let mut products = HashMap::new();

    let content = paths
        .iter()
        .find_map(|p| fs::read_to_string(p).ok())
        .unwrap_or_default();

    let mut current_vendor: Option<String> = None;

    for line in content.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Stop at classes section (`C 00 ...`)
        if line.starts_with("C ") || line.starts_with("AT ") || line.starts_with("HID ") {
            break;
        }
        if let Some(rest) = line.strip_prefix("\t\t") {
            let _ = rest; // subsystem/interface, skip
            continue;
        }
        if let Some(rest) = line.strip_prefix('\t') {
            if let Some(vid) = &current_vendor {
                if rest.len() >= 6 {
                    let pid = rest[..4].to_ascii_lowercase();
                    let name = rest[4..].trim().to_string();
                    if pid.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty() {
                        products.insert((vid.clone(), pid), name);
                    }
                }
            }
            continue;
        }
        if line.len() >= 6 {
            let vid = line[..4].to_ascii_lowercase();
            let name = line[4..].trim().to_string();
            if vid.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty() {
                vendors.insert(vid.clone(), name);
                current_vendor = Some(vid);
            } else {
                current_vendor = None;
            }
        }
    }

    (vendors, products)
}

/// Human-readable USB class/subclass description.
pub fn usb_class_name(class: u8, subclass: u8, protocol: u8) -> String {
    match (class, subclass, protocol) {
        (0x00, _, _) => "Defined at Interface level".to_string(),
        (0x01, 0x01, _) => "Audio (Control)".to_string(),
        (0x01, 0x02, _) => "Audio (Streaming)".to_string(),
        (0x01, 0x03, _) => "Audio (MIDI Streaming)".to_string(),
        (0x01, _, _) => "Audio".to_string(),
        (0x02, 0x02, _) => "Communications (ACM / Serial)".to_string(),
        (0x02, 0x06, _) => "Communications (Ethernet ECM)".to_string(),
        (0x02, 0x0d, _) => "Communications (Ethernet NCM)".to_string(),
        (0x02, _, _) => "Communications / CDC".to_string(),
        (0x03, 0x01, 0x01) => "HID (Keyboard)".to_string(),
        (0x03, 0x01, 0x02) => "HID (Mouse)".to_string(),
        (0x03, _, _) => "Human Interface Device (HID)".to_string(),
        (0x05, _, _) => "Physical / Force Feedback".to_string(),
        (0x06, _, _) => "Still Imaging / Camera (PTP/MTP)".to_string(),
        (0x07, _, _) => "Printer".to_string(),
        (0x08, 0x06, 0x50) => "Mass Storage (Bulk-Only)".to_string(),
        (0x08, 0x06, 0x62) => "Mass Storage (UAS)".to_string(),
        (0x08, _, _) => "Mass Storage".to_string(),
        (0x09, 0x00, 0x00) => "Hub (Full Speed)".to_string(),
        (0x09, 0x00, 0x01) => "Hub (Single TT)".to_string(),
        (0x09, 0x00, 0x02) => "Hub (Multi TT)".to_string(),
        (0x09, 0x00, 0x03) => "Hub (SuperSpeed)".to_string(),
        (0x09, _, _) => "Hub".to_string(),
        (0x0a, _, _) => "CDC Data".to_string(),
        (0x0b, _, _) => "Smart Card".to_string(),
        (0x0d, _, _) => "Content Security".to_string(),
        (0x0e, 0x01, _) => "Video (Control)".to_string(),
        (0x0e, 0x02, _) => "Video (Streaming)".to_string(),
        (0x0e, _, _) => "Video (UVC)".to_string(),
        (0x0f, _, _) => "Personal Healthcare".to_string(),
        (0x10, _, _) => "Audio/Video Device".to_string(),
        (0x11, _, _) => "Billboard Device (USB-C Alt Mode)".to_string(),
        (0x12, _, _) => "USB Type-C Bridge".to_string(),
        (0xdc, _, _) => "Diagnostic Device".to_string(),
        (0xe0, 0x01, 0x01) => "Wireless (Bluetooth)".to_string(),
        (0xe0, _, _) => "Wireless Controller".to_string(),
        (0xef, 0x02, 0x01) => "Miscellaneous (Interface Association)".to_string(),
        (0xef, _, _) => "Miscellaneous".to_string(),
        (0xfe, 0x01, _) => "Application Specific (DFU Firmware Upgrade)".to_string(),
        (0xfe, _, _) => "Application Specific".to_string(),
        (0xff, _, _) => "Vendor Specific".to_string(),
        _ => format!("Class 0x{class:02x}"),
    }
}

/// Common USB-C Alt Mode SVID names.
pub fn svid_name(svid: &str) -> String {
    match svid.trim_start_matches("0x").to_ascii_lowercase().as_str() {
        "ff01" => "DisplayPort Alt Mode".to_string(),
        "8087" => "Thunderbolt / Intel".to_string(),
        "ff00" => "USB-IF SID".to_string(),
        "04b4" => "Cypress Semiconductor".to_string(),
        "05ac" => "Apple".to_string(),
        "17ef" => "Lenovo".to_string(),
        "045e" => "Microsoft".to_string(),
        "18d1" => "Google".to_string(),
        "04e8" => "Samsung".to_string(),
        "03f0" => "HP".to_string(),
        "413c" => "Dell".to_string(),
        other => format!("SVID 0x{other}"),
    }
}

/// Common 3-letter PnP monitor manufacturer IDs from EDID.
pub fn pnp_manufacturer_name(pnp: &str) -> String {
    match pnp {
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
        _ => return pnp.to_string(),
    }
    .to_string()
}
