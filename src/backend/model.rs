use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Return `singular` when `count == 1`, otherwise `plural_form`.
pub fn plural<'a>(count: usize, singular: &'a str, plural_form: &'a str) -> &'a str {
    if count == 1 { singular } else { plural_form }
}

/// Complete point-in-time snapshot of all ports and connected devices on the system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub captured_at: DateTime<Local>,
    pub usb_controllers: Vec<UsbController>,
    pub typec_ports: Vec<TypeCPort>,
    pub thunderbolt_devices: Vec<ThunderboltDevice>,
    pub display_ports: Vec<DisplayPort>,
    pub network_ports: Vec<NetworkPort>,
    pub audio_jacks: Vec<AudioJack>,
    pub sata_ports: Vec<SataPort>,
    pub nvme_slots: Vec<NvmeSlot>,
    pub diagnostics: Vec<Diagnostic>,
}

impl SystemSnapshot {
    pub fn summary(&self) -> PortSummary {
        let mut s = PortSummary {
            usb_controllers: self.usb_controllers.len(),
            ..Default::default()
        };
        for ctrl in &self.usb_controllers {
            for phys in &ctrl.physical_ports {
                if phys.device.is_some() {
                    s.usb_ports_occupied += 1;
                } else if phys.connect_type != "not used" {
                    s.usb_ports_empty += 1;
                } else {
                    s.usb_ports_unused += 1;
                }
                if let Some(dev) = &phys.device {
                    s.usb_devices_connected += 1;
                    s.total_usb_power_ma += dev.max_power_ma.unwrap_or(0);
                    count_usb_hub_ports(dev, &mut s);
                }
            }
        }
        s.typec_ports = self.typec_ports.len();
        s.typec_connected = self.typec_ports.iter().filter(|p| p.partner.is_some()).count();
        s.thunderbolt_devices = self.thunderbolt_devices.len();
        s.display_total = self.display_ports.len();
        s.display_connected = self.display_ports.iter().filter(|d| d.connected).count();
        s.display_empty = s.display_total.saturating_sub(s.display_connected);
        s.network_total = self.network_ports.len();
        s.network_connected = self.network_ports.iter().filter(|n| n.connected).count();
        s.audio_jacks_total = self.audio_jacks.len();
        s.audio_jacks_plugged = self
            .audio_jacks
            .iter()
            .filter(|j| j.plugged_in == Some(true) && !j.phantom)
            .count();
        s.sata_total = self.sata_ports.len();
        s.sata_connected = self.sata_ports.iter().filter(|p| p.connected).count();
        s.nvme_count = self.nvme_slots.len();
        for diag in &self.diagnostics {
            match diag.severity {
                DiagnosticSeverity::Critical => s.critical_count += 1,
                DiagnosticSeverity::Warning => s.warning_count += 1,
                DiagnosticSeverity::Info => s.info_count += 1,
            }
        }
        s
    }
}

fn count_usb_hub_ports(dev: &UsbDevice, s: &mut PortSummary) {
    for port in &dev.ports {
        if port.device.is_some() {
            s.usb_ports_occupied += 1;
        } else if port.connect_type != "not used" {
            s.usb_ports_empty += 1;
        } else {
            s.usb_ports_unused += 1;
        }
        if let Some(child) = &port.device {
            s.usb_devices_connected += 1;
            s.total_usb_power_ma += child.max_power_ma.unwrap_or(0);
            count_usb_hub_ports(child, s);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortSummary {
    pub usb_controllers: usize,
    pub usb_devices_connected: usize,
    pub usb_ports_occupied: usize,
    pub usb_ports_empty: usize,
    pub usb_ports_unused: usize,
    pub total_usb_power_ma: u32,
    pub typec_ports: usize,
    pub typec_connected: usize,
    pub thunderbolt_devices: usize,
    pub display_total: usize,
    pub display_connected: usize,
    pub display_empty: usize,
    pub network_total: usize,
    pub network_connected: usize,
    pub audio_jacks_total: usize,
    pub audio_jacks_plugged: usize,
    pub sata_total: usize,
    pub sata_connected: usize,
    pub nvme_count: usize,
    pub critical_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
}

// ============================================================================
// USB Topology
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbController {
    pub pci_address: String,
    pub name: String,
    pub vendor_name: Option<String>,
    pub device_name: Option<String>,
    pub driver: Option<String>,
    pub controller_type: String, // xHCI, EHCI, OHCI, UHCI, etc.
    pub root_hubs: Vec<UsbDevice>,
    pub physical_ports: Vec<PhysicalUsbPort>,
}

/// A physical USB receptacle on a host controller, merging paired USB 2.0 and USB 3.x peer ports.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicalUsbPort {
    pub storage_key: String,            // stable key: "{pci_address}/{id}"
    pub id: String,                     // primary logical port ID (higher-speed peer if paired)
    pub display_label: String,          // custom nickname if set, else e.g. "Port 1 (back panel, left)"
    pub default_label: String,          // auto-generated label before nickname
    pub nickname: Option<String>,       // user-assigned persistent nickname
    pub port_number: u32,
    pub usb2_port_id: Option<String>,
    pub usb3_port_id: Option<String>,
    pub max_speed_mbps: Option<u32>,
    pub max_speed_tier: SpeedTier,
    pub max_speed_label: String,
    pub verified_max_speed_mbps: Option<u32>,
    pub connect_type: String,           // hotplug, hardwired, not used, unknown
    pub state: Option<String>,
    pub over_current_count: u32,
    pub physical_location: Option<PhysicalLocation>,
    pub location_raw: Option<String>,
    pub sysfs_path: String,
    pub device: Option<Arc<UsbDevice>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbPort {
    pub id: String,              // e.g. "usb3-port5" or "3-1-port2"
    pub port_number: u32,
    pub sysfs_path: String,
    pub hub_sys_name: String,    // parent hub e.g. "usb3" or "3-1"
    pub hub_speed_mbps: Option<u32>,
    pub connect_type: String,    // hotplug, hardwired, not used, unknown
    pub state: Option<String>,   // configured, not attached, powered, suspended
    pub over_current_count: Option<u32>,
    pub peer_port: Option<String>, // e.g. "usb4-port5"
    pub physical_location: Option<PhysicalLocation>,
    pub location_raw: Option<String>,
    pub device: Option<Arc<UsbDevice>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicalLocation {
    pub panel: Option<String>,
    pub horizontal_position: Option<String>,
    pub vertical_position: Option<String>,
    pub dock: Option<String>,
    pub lid: Option<String>,
}

impl PhysicalLocation {
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(p) = &self.panel
            && !p.is_empty()
            && p != "unknown"
        {
            parts.push(format!("{p} panel"));
        }
        if let Some(v) = &self.vertical_position
            && !v.is_empty()
            && v != "unknown"
            && v != "center"
        {
            parts.push(v.clone());
        }
        if let Some(h) = &self.horizontal_position
            && !h.is_empty()
            && h != "unknown"
            && h != "center"
        {
            parts.push(h.clone());
        }
        if self.dock.as_deref() == Some("yes") {
            parts.push("dock".to_string());
        }
        if parts.is_empty() {
            "Unknown location".to_string()
        } else {
            parts.join(", ")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbDevice {
    pub sys_name: String,        // e.g. "usb3", "3-5", "5-1.2"
    pub sysfs_path: String,
    pub bus_num: u32,
    pub dev_num: u32,
    pub devpath: String,
    pub is_root_hub: bool,
    pub is_hub: bool,

    // Identity
    pub vendor_id: String,
    pub product_id: String,
    pub vendor_name: Option<String>,
    pub product_name: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    pub bcd_device: Option<String>,
    pub usb_version: Option<String>, // e.g. "2.00", "3.10", "3.20"

    // Class
    pub device_class: u8,
    pub device_subclass: u8,
    pub device_protocol: u8,
    pub class_name: String,

    // Speed & Lanes
    pub speed_mbps: Option<u32>,
    pub speed_label: String,
    pub speed_tier: SpeedTier,
    pub rx_lanes: Option<u32>,
    pub tx_lanes: Option<u32>,
    pub bos_max_speed_mbps: Option<u32>,
    pub bos_supports_usb2_ext: bool,
    pub bos_supports_ss: bool,
    pub bos_supports_ss_plus: bool,
    pub ltm_capable: Option<bool>,

    // Power & Runtime PM
    pub max_power_ma: Option<u32>,
    pub self_powered: bool,
    pub remote_wakeup: bool,
    pub bm_attributes: Option<u8>,
    pub runtime_pm_status: Option<String>,
    pub runtime_pm_control: Option<String>,
    pub autosuspend_delay_ms: Option<String>,
    pub active_duration_ms: Option<u64>,
    pub connected_duration_ms: Option<u64>,
    pub wakeup_enabled: Option<String>,

    // Misc sysfs
    pub driver: Option<String>,
    pub removable: Option<String>,
    pub authorized: Option<bool>,
    pub configuration: Option<String>,
    pub num_configurations: Option<u8>,
    pub num_interfaces: Option<u8>,
    pub max_packet_size_0: Option<u16>,
    pub urbnum: Option<u64>,
    pub maxchild: u32,
    pub physical_location: Option<PhysicalLocation>,

    // Children
    pub interfaces: Vec<UsbInterface>,
    pub ports: Vec<UsbPort>,

    // Raw inspection
    pub descriptor_bytes_len: usize,
    pub descriptor_summary: Vec<String>,
    pub raw_sysfs: BTreeMap<String, String>,
}

impl UsbDevice {
    pub fn display_name(&self) -> String {
        if let Some(p) = &self.product {
            let trimmed = p.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        if let Some(p) = &self.product_name
            && !p.is_empty()
        {
            return p.clone();
        }
        if let Some(v) = &self.vendor_name {
            return format!("{v} ({}:{})", self.vendor_id, self.product_id);
        }
        format!("USB Device {}:{}", self.vendor_id, self.product_id)
    }

    pub fn display_vendor(&self) -> String {
        if let Some(m) = &self.manufacturer {
            let trimmed = m.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        if let Some(v) = &self.vendor_name
            && !v.is_empty()
        {
            return v.clone();
        }
        format!("Vendor 0x{}", self.vendor_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeedTier {
    Unknown,
    Low,        // 1.5 Mbps (USB 1.0)
    Full,       // 12 Mbps (USB 1.1)
    High,       // 480 Mbps (USB 2.0)
    Super5G,    // 5 Gbps (USB 3.2 Gen 1)
    Super10G,   // 10 Gbps (USB 3.2 Gen 2)
    Super20G,   // 20 Gbps (USB 3.2 Gen 2x2 / USB4)
    Usb4,       // 40+ Gbps (USB4 / TB)
}

impl SpeedTier {
    pub fn from_mbps(mbps: Option<u32>, tx_lanes: Option<u32>) -> (Self, String) {
        let effective = match (mbps, tx_lanes) {
            (Some(m), Some(lanes)) if lanes > 1 && m == 10000 => m * lanes,
            (Some(m), _) => m,
            _ => return (SpeedTier::Unknown, "Unknown".to_string()),
        };
        match effective {
            0 => (SpeedTier::Unknown, "Unknown".to_string()),
            1..=2 => (SpeedTier::Low, "1.5 Mbps (USB 1.0 Low Speed)".to_string()),
            3..=12 => (SpeedTier::Full, "12 Mbps (USB 1.1 Full Speed)".to_string()),
            13..=480 => (SpeedTier::High, "480 Mbps (USB 2.0 High Speed)".to_string()),
            481..=5000 => (SpeedTier::Super5G, "5 Gbps (USB 3.2 Gen 1)".to_string()),
            5001..=10000 => (SpeedTier::Super10G, "10 Gbps (USB 3.2 Gen 2)".to_string()),
            10001..=20000 => (SpeedTier::Super20G, "20 Gbps (USB 3.2 Gen 2x2)".to_string()),
            _ => (SpeedTier::Usb4, format!("{} Gbps (USB4)", effective / 1000)),
        }
    }

    pub fn short_badge(&self) -> &'static str {
        match self {
            SpeedTier::Unknown => "?",
            SpeedTier::Low => "1.5M",
            SpeedTier::Full => "12M",
            SpeedTier::High => "480M",
            SpeedTier::Super5G => "5G",
            SpeedTier::Super10G => "10G",
            SpeedTier::Super20G => "20G",
            SpeedTier::Usb4 => "40G+",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbInterface {
    pub sys_name: String, // e.g. "5-1:1.0"
    pub interface_number: u8,
    pub alternate_setting: u8,
    pub interface_class: u8,
    pub interface_subclass: u8,
    pub interface_protocol: u8,
    pub class_name: String,
    pub description: Option<String>,
    pub driver: Option<String>,
    pub device_nodes: Vec<String>,
    pub endpoints: Vec<UsbEndpoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbEndpoint {
    pub address: String,        // e.g. "0x81"
    pub direction: String,      // "IN" or "OUT" or "BOTH"
    pub transfer_type: String,  // "Bulk", "Interrupt", "Isochronous", "Control"
    pub max_packet_size: u16,
    pub interval: String,
}

// ============================================================================
// USB-C / Power Delivery / Cables / Alt Modes
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeCPort {
    pub name: String, // e.g. "port0"
    pub sysfs_path: String,
    pub data_role: Option<String>,
    pub power_role: Option<String>,
    pub power_operation_mode: Option<String>,
    pub orientation: Option<String>,
    pub preferred_role: Option<String>,
    pub vconn_source: Option<String>,
    pub usb_typec_revision: Option<String>,
    pub usb_power_delivery_revision: Option<String>,
    pub port_type: Option<String>,
    pub partner: Option<TypeCPartner>,
    pub cable: Option<TypeCCable>,
    pub power_supply: Option<UsbPowerSupply>,
    pub alt_modes: Vec<TypeCAltMode>,
    pub raw_sysfs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeCPartner {
    pub name: String,
    pub supports_usb_power_delivery: bool,
    pub usb_power_delivery_revision: Option<String>,
    pub accessory_mode: Option<String>,
    pub id_header_vdo: Option<String>,
    pub cert_stat_vdo: Option<String>,
    pub product_vdo: Option<String>,
    pub pd_source_pdos: Vec<PowerDeliveryPdo>,
    pub pd_sink_pdos: Vec<PowerDeliveryPdo>,
    pub alt_modes: Vec<TypeCAltMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeCCable {
    pub name: String,
    pub cable_type: Option<String>,      // passive, active
    pub plug_type: Option<String>,       // type-c, type-a, type-b, captive
    pub usb_power_delivery_revision: Option<String>,
    pub id_header_vdo: Option<String>,
    pub product_vdo: Option<String>,
    pub product_type_vdo1: Option<String>,
    pub product_type_vdo2: Option<String>,
    pub decoded_speed: Option<String>,
    pub decoded_current: Option<String>,
    pub decoded_epr: Option<bool>,
    pub plugs: Vec<String>,
    pub alt_modes: Vec<TypeCAltMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerDeliveryPdo {
    pub index: String,
    pub pdo_type: String, // fixed_supply, variable_supply, battery, programmable_supply
    pub voltage_mv: Option<u32>,
    pub max_voltage_mv: Option<u32>,
    pub min_voltage_mv: Option<u32>,
    pub max_current_ma: Option<u32>,
    pub max_power_mw: Option<u32>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeCAltMode {
    pub name: String,
    pub svid: String,
    pub svid_name: String,
    pub mode: Option<String>,
    pub vdo: Option<String>,
    pub active: Option<bool>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbPowerSupply {
    pub name: String,
    pub online: Option<bool>,
    pub status: Option<String>,
    pub usb_type: Option<String>,
    pub voltage_now_mv: Option<f64>,
    pub current_now_ma: Option<f64>,
    pub power_now_w: Option<f64>,
    pub voltage_max_mv: Option<f64>,
    pub current_max_ma: Option<f64>,
}

// ============================================================================
// Thunderbolt / USB4
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThunderboltDevice {
    pub sys_name: String,
    pub sysfs_path: String,
    pub is_domain: bool,
    pub vendor_name: Option<String>,
    pub device_name: Option<String>,
    pub vendor_id: Option<String>,
    pub device_id: Option<String>,
    pub generation: Option<u32>, // 1, 2, 3, 4 (USB4)
    pub rx_speed: Option<String>,
    pub rx_lanes: Option<u32>,
    pub tx_speed: Option<String>,
    pub tx_lanes: Option<u32>,
    pub authorized: Option<String>,
    pub security_level: Option<String>,
    pub nvm_version: Option<String>,
    pub unique_id: Option<String>,
    pub raw_sysfs: BTreeMap<String, String>,
}

// ============================================================================
// Display Outputs (Connected AND Unplugged)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayPort {
    pub id: String,              // e.g. "card2-DP-2"
    pub connector_name: String,  // e.g. "DP-2", "HDMI-A-1"
    pub connector_type: String,  // "DisplayPort", "HDMI", "eDP", "DVI", "VGA", etc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub card_name: String,       // e.g. "card2"
    pub gpu_pci_address: Option<String>,
    pub gpu_name: Option<String>,
    pub sysfs_path: String,
    pub connected: bool,
    pub status: String,          // connected, disconnected, unknown
    pub enabled: bool,
    pub dpms: String,
    pub connector_id: Option<u32>,
    pub modes: Vec<String>,
    pub edid: Option<EdidInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdidInfo {
    pub raw_size: usize,
    pub manufacturer_pnp: String,
    pub manufacturer_name: String,
    pub product_code: u16,
    pub serial_number: Option<String>,
    pub model_name: Option<String>,
    pub manufacture_year: Option<u16>,
    pub manufacture_week: Option<u8>,
    pub edid_version: String,
    pub digital_input: bool,
    pub color_bit_depth: Option<u8>,
    pub digital_interface: Option<String>,
    pub width_cm: Option<u8>,
    pub height_cm: Option<u8>,
    pub width_mm: Option<u16>,
    pub height_mm: Option<u16>,
    pub diagonal_inches: Option<f64>,
    pub preferred_mode: Option<EdidTiming>,
    pub extension_blocks: u8,
    pub cta_audio_supported: bool,
    pub cta_hdr_supported: bool,
    pub cta_ycbcr444: bool,
    pub cta_ycbcr422: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdidTiming {
    pub width: u16,
    pub height: u16,
    pub refresh_hz: f64,
    pub pixel_clock_mhz: f64,
    pub interlaced: bool,
}

// ============================================================================
// Network (Ethernet / Wi-Fi), Audio Jacks, SATA Ports & NVMe / M.2 Slots
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkPort {
    pub interface_name: String,    // e.g. "enp6s0", "wlp5s0"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub is_wireless: bool,
    pub kind_label: String,        // "Ethernet (RJ45)" or "Wi-Fi Adapter"
    pub connected: bool,
    pub operstate: String,
    pub speed_mbps: Option<u32>,
    pub duplex: Option<String>,
    pub mac_address: Option<String>,
    pub mtu: Option<u32>,
    pub driver: Option<String>,
    pub pci_address: Option<String>,
    pub hardware_name: Option<String>,
    pub sysfs_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioJack {
    pub card_index: u32,
    pub card_name: String,
    pub codec_name: String,
    pub node_id: String,           // e.g. "0x14"
    pub label: String,             // e.g. "Line Out (Green)" or "SPDIF Out (Optical)"
    pub jack_type: String,         // "Line Out", "HP Out", "Mic", "Line In", "SPDIF Out"
    pub connector: String,         // "3.5mm (1/8\")", "Optical (S/PDIF)", etc.
    pub color: String,             // "Green", "Pink", "Blue", "Black", "Orange", ...
    pub location: String,          // "Ext Rear", "Ext Front", ...
    pub direction: String,         // "Output" or "Input"
    pub plugged_in: Option<bool>,  // None if unknown / no presence detection
    pub phantom: bool,             // true for S/PDIF optical or NO_PRESENCE jacks
    pub pin_default_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SataPort {
    pub id: String,                // e.g. "ata3"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub port_no: u32,
    pub connected: bool,
    pub link_speed: Option<String>, // e.g. "6.0 Gbps"
    pub device_node: Option<String>, // e.g. "/dev/sda"
    pub model: Option<String>,
    pub firmware_rev: Option<String>,
    pub capacity_bytes: Option<u64>,
    pub queue_depth: Option<u32>,
    pub sysfs_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NvmeSlot {
    pub name: String,              // e.g. "nvme0"
    pub model: String,
    pub serial: Option<String>,
    pub firmware_rev: Option<String>,
    pub transport: Option<String>,
    pub state: Option<String>,
    pub capacity_bytes: Option<u64>,
    pub device_node: Option<String>,
    pub pci_address: Option<String>,
    pub vendor_name: Option<String>,
    pub current_link_speed: Option<String>,
    pub max_link_speed: Option<String>,
    pub current_link_width: Option<u32>,
    pub max_link_width: Option<u32>,
    pub slot_max_link_speed: Option<String>,
    pub slot_max_link_width: Option<u32>,
    pub path_max_link_speed: Option<String>,
    pub path_max_link_width: Option<u32>,
    pub path_bottleneck_pci: Option<String>,
    pub is_cpu_direct: bool,
    pub pcie_chain: Vec<String>,
    pub sysfs_path: String,
}

// ============================================================================
// Diagnostics & Live Events
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    Critical,
    Warning,
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub category: String, // "Speed", "Power", "Driver", "Cable", "Thunderbolt", "Display"
    pub target_id: String,
    pub title: String,
    pub detail: String,
    pub recommendation: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    Connected,
    Disconnected,
    Changed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotplugEvent {
    pub timestamp: DateTime<Local>,
    pub subsystem: String, // "USB", "USB-C", "Thunderbolt", "Display"
    pub kind: EventKind,
    pub target_id: String,
    pub summary: String,
    pub details: String,
}
