use crate::backend::display::parse_edid;
use crate::backend::hwids::scan_ids_stream;
use crate::backend::scan_system;
use crate::backend::typec::decode_cable_vdo;
use crate::backend::usb::parse_usb_descriptors;
use std::collections::BTreeMap;
use std::io::Cursor;

#[test]
fn test_scan_ids_stream_early_stop_and_lookup() {
    let sample = "\
# Comment line
1d6b  Linux Foundation
\t0002  2.0 root hub
\t0003  3.0 root hub
\t\t0001  ignored subsystem
8086  Intel Corporation
\t9a1f  Tiger Lake-LP Thunderbolt 4 USB Controller
\t1234  Another Device
C 00  Classes stop here
";
    let mut targets = BTreeMap::new();
    targets.insert(0x1d6b, vec![0x0003]);
    targets.insert(0x8086, vec![0x9a1f, 0xffff]);

    let (vendors, products) = scan_ids_stream(Cursor::new(sample.as_bytes()), &targets);
    assert_eq!(vendors.get(&0x1d6b).map(String::as_str), Some("Linux Foundation"));
    assert_eq!(vendors.get(&0x8086).map(String::as_str), Some("Intel Corporation"));
    assert_eq!(products.get(&(0x1d6b, 0x0003)).map(String::as_str), Some("3.0 root hub"));
    assert_eq!(
        products.get(&(0x8086, 0x9a1f)).map(String::as_str),
        Some("Tiger Lake-LP Thunderbolt 4 USB Controller")
    );
    assert!(!products.contains_key(&(0x1d6b, 0x0002)));
    assert!(!products.contains_key(&(0x8086, 0x1234)));
    assert!(!products.contains_key(&(0x8086, 0xffff)));
}

#[test]
fn test_decode_cable_vdo_usb4_5a_epr() {
        // Speed = 3 (USB4 Gen 3 40G), Current = 2 (5A, bits 6..5 = 0b10 -> 0x40), EPR bit 17 = 0x20000
        let vdo = 0x0002_0043u32;
        let (speed, current, epr) = decode_cable_vdo(Some(&format!("0x{vdo:08x}")), Some("passive"));
        assert!(speed.unwrap().contains("40 Gbps"));
        assert!(current.unwrap().contains("5 A"));
        assert_eq!(epr, Some(true));
    }

    #[test]
    fn test_decode_cable_vdo_usb2_3a() {
        // Speed = 0 (USB 2.0 only), Current = 1 (3A, bits 6..5 = 0b01 -> 0x20)
        let (speed, current, epr) = decode_cable_vdo(Some("0x00000020"), Some("passive"));
        assert!(speed.unwrap().contains("USB 2.0 only"));
        assert!(current.unwrap().contains("3 A"));
        assert_eq!(epr, Some(false));
    }

    #[test]
    fn test_parse_usb_descriptors_bos_superspeed() {
        // Minimal Device descriptor (18B) + BOS (5B) + SS Device Capability (10B, speed mask 0x0f -> 5G)
        let mut data = vec![0u8; 18 + 5 + 10];
        // Device descriptor
        data[0] = 18;
        data[1] = 0x01;
        data[2] = 0x00;
        data[3] = 0x03; // USB 3.00
        data[7] = 9;    // EP0 max packet
        // BOS descriptor
        data[18] = 5;
        data[19] = 0x0f;
        data[22] = 1;
        // SuperSpeed Capability descriptor
        data[23] = 10;
        data[24] = 0x10;
        data[25] = 0x03; // SS USB Device Cap
        data[27] = 0x0f; // Supports 1.5M, 12M, 480M, 5G

        let parsed = parse_usb_descriptors(&data);
        assert!(parsed.bos_supports_ss);
        assert_eq!(parsed.bos_max_speed_mbps, Some(5000));
        assert!(parsed.summary.len() >= 3);
    }

    #[test]
    fn test_parse_edid_minimal_1080p() {
        let mut edid = [0u8; 128];
        // Header
        edid[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
        // PnP ID "DEL" -> D=4, E=5, L=12 => (4<<10)|(5<<5)|12 = 0x10AC
        edid[8] = 0x10;
        edid[9] = 0xAC;
        edid[16] = 10; // Week 10
        edid[17] = 34; // 1990 + 34 = 2024
        edid[18] = 1;
        edid[19] = 4; // EDID 1.4
        edid[20] = 0xA5; // Digital, 8-bit (0b010 << 4 = 0x20), DisplayPort (0x05)
        edid[21] = 60; // 60 cm
        edid[22] = 34; // 34 cm

        // Descriptor 1: Monitor Name "U2723QE" (tag 0xFC)
        let d1 = 54;
        edid[d1 + 3] = 0xFC;
        edid[d1 + 5..d1 + 12].copy_from_slice(b"U2723QE");
        edid[d1 + 12] = 0x0A;

        let info = parse_edid(&edid).expect("valid EDID");
        assert_eq!(info.manufacturer_pnp, "DEL");
        assert_eq!(info.manufacturer_name, "Dell");
        assert_eq!(info.model_name.as_deref(), Some("U2723QE"));
        assert_eq!(info.manufacture_year, Some(2024));
        assert_eq!(info.color_bit_depth, Some(8));
        assert_eq!(info.digital_interface.as_deref(), Some("DisplayPort"));
    }

    #[test]
    fn test_live_system_scan() {
        let snap = scan_system();
        // Should cleanly scan without panicking and produce valid summary
        let summary = snap.summary();
        assert!(summary.usb_controllers > 0 || summary.display_total > 0);
    }

    #[test]
    fn test_port_store_roundtrip() {
        use crate::backend::store::PortStore;
        let tmp = std::env::temp_dir().join("pinout-test-ports.json");
        let _ = std::fs::remove_file(&tmp);

        let mut store = PortStore::default();
        store
            .ports
            .entry("0000:0b:00.3/usb6-port1".to_string())
            .or_default()
            .verified_max_speed_mbps = Some(10000);
        store
            .ports
            .entry("0000:0b:00.3/usb6-port1".to_string())
            .or_default()
            .nickname = Some("Rear Teal USB-A".to_string());
        store.save_to(&tmp);

        let loaded = PortStore::load_from(&tmp);
        let ann = loaded
            .ports
            .get("0000:0b:00.3/usb6-port1")
            .expect("saved port annotation");
        assert_eq!(ann.nickname.as_deref(), Some("Rear Teal USB-A"));
        assert_eq!(ann.verified_max_speed_mbps, Some(10000));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_parse_amixer_and_hda_codec_jacks() {
        use crate::backend::ports::{parse_amixer_jack_contents, parse_hda_codec_jacks};
        let amixer_sample = "\
numid=43,iface=CARD,name='Front Headphone Jack'
  ; type=BOOLEAN,access=r-------,values=1
  : values=on
numid=44,iface=CARD,name='SPDIF Phantom Jack'
  ; type=BOOLEAN,access=r-------,values=1
  : values=on
";
        let states = parse_amixer_jack_contents(amixer_sample);
        assert_eq!(states.get("Front Headphone Jack"), Some(&true));

        let codec_sample = "\
Codec: Realtek ALCS1200A
Node 0x1b [Pin Complex]
  Pin Default 0x02214020: [Jack] HP Out at Ext Front
    Conn = 1/8, Color = Green
Node 0x1e [Pin Complex]
  Pin Default 0x01456140: [Jack] SPDIF Out at Ext Rear
    Conn = Optical, Color = Orange
    Misc = NO_PRESENCE
Node 0x12 [Pin Complex]
  Pin Default 0x411111f0: [N/A] Speaker at Ext Rear
Node 0x05 [Pin Complex]
  Pin Default 0x185600f0: [Jack] Digital Out at Int HDMI
";
        let jacks = parse_hda_codec_jacks(3, "Generic_1", codec_sample, &states);
        assert_eq!(jacks.len(), 2);
        assert_eq!(jacks[0].label, "HP Out (Green)");
        assert_eq!(jacks[0].plugged_in, Some(true));
        assert!(!jacks[0].phantom);
        assert_eq!(jacks[1].connector, "Optical (S/PDIF)");
        assert!(jacks[1].phantom);
    }

    #[test]
    fn test_pcie_speed_to_gen() {
        use crate::backend::ports::pcie_speed_to_gen;
        assert_eq!(pcie_speed_to_gen("16.0 GT/s PCIe").0, Some(4));
        assert_eq!(pcie_speed_to_gen("8.0 GT/s PCIe").0, Some(3));
        assert_eq!(pcie_speed_to_gen("32.0 GT/s PCIe").0, Some(5));
    }

    #[test]
    fn test_demo_snapshot_complete() {
        use crate::backend::demo::{demo_events, demo_snapshot};
        let snap = demo_snapshot();
        let summary = snap.summary();
        assert!(summary.usb_devices_connected > 0);
        assert!(summary.typec_ports > 0);
        assert!(summary.thunderbolt_devices > 0);
        assert!(summary.display_connected > 0 && summary.display_empty > 0);
        assert!(summary.network_total > 0);
        assert!(summary.audio_jacks_total > 0);
        assert!(summary.nvme_count >= 2);
        assert!(summary.sata_total > 0);
        assert!(!snap.diagnostics.is_empty());
        assert!(!demo_events().is_empty());
    }

    #[test]
    fn test_thunderbolt_pci_fallback() {
        use crate::backend::thunderbolt::scan_thunderbolt_devices_from;
        let base = std::env::temp_dir().join("pinout-test-tb-pci");
        let _ = std::fs::remove_dir_all(&base);
        let tb_root = base.join("tb");
        let pci_root = base.join("pci");
        let dev_dir = pci_root.join("0000:00:0d.2");
        std::fs::create_dir_all(&dev_dir).unwrap();
        std::fs::write(dev_dir.join("class"), "0x0c0340\n").unwrap();
        std::fs::write(dev_dir.join("vendor"), "0x8086\n").unwrap();
        std::fs::write(dev_dir.join("device"), "0x9a1f\n").unwrap();
    std::fs::write(dev_dir.join("power_state"), "D3cold\n").unwrap();

    let devices = scan_thunderbolt_devices_from(&tb_root, &pci_root);
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].sys_name, "0000:00:0d.2");
    assert_eq!(devices[0].generation, Some(4));
    assert!(devices[0].is_domain);
    let _ = std::fs::remove_dir_all(&base);
}
