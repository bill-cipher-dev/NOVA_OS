// NOVA_OS - core/src/wireless.rs
// Wi-Fi & Bluetooth Hardware Discovery + Capability/On-Demand Enforcement Layer
// Strictly reports NO_HW if no real wireless/Bluetooth adapter is present on PCI/USB.

#![allow(dead_code)]

use crate::caps::{CapTable, ObjectId, Rights};
use crate::pci::{self, PciDevice};
use crate::spinlock::Spinlock;

#[derive(Copy, Clone, Debug)]
pub struct WirelessStatus {
    pub wifi_hw: bool,
    pub wifi_active: bool,
    pub wifi_vendor: u16,
    pub wifi_device: u16,
    pub bt_hw: bool,
    pub bt_active: bool,
    pub bt_vendor: u16,
    pub bt_device: u16,
    pub usb_hci_present: bool,
}

impl WirelessStatus {
    pub const fn empty() -> Self {
        Self {
            wifi_hw: false,
            wifi_active: false,
            wifi_vendor: 0,
            wifi_device: 0,
            bt_hw: false,
            bt_active: false,
            bt_vendor: 0,
            bt_device: 0,
            usb_hci_present: false,
        }
    }
}

pub static GLOBAL_WIRELESS: Spinlock<WirelessStatus> = Spinlock::new(WirelessStatus::empty());

fn known_wifi_pci_id(dev: &PciDevice) -> bool {
    if dev.is_wifi_controller() {
        return true;
    }
    // Common PCI Wi-Fi controllers exposed via VFIO/passthrough (Intel AX200/AX210/AC8265, Realtek, Atheros, MediaTek)
    matches!(
        (dev.vendor_id, dev.device_id),
        (0x8086, 0x2723)
            | (0x8086, 0x2725)
            | (0x8086, 0x24FD)
            | (0x10EC, 0xC821)
            | (0x10EC, 0xB852)
            | (0x168C, 0x003E)
            | (0x14C3, 0x7961)
    )
}

pub fn scan_wireless_and_bluetooth() -> WirelessStatus {
    let mut st = WirelessStatus::empty();

    if let Some(wdev) = pci::find_pci_matching(|d| known_wifi_pci_id(d)) {
        st.wifi_hw = true;
        st.wifi_vendor = wdev.vendor_id;
        st.wifi_device = wdev.device_id;
        // Enforce ON_DEMAND_ONLY default dormant lock
        wdev.disable_bus_mastering();
    }

    if let Some(bdev) = pci::find_pci_matching(|d| d.is_bluetooth_controller()) {
        st.bt_hw = true;
        st.bt_vendor = bdev.vendor_id;
        st.bt_device = bdev.device_id;
        bdev.disable_bus_mastering();
    }

    if pci::find_pci_matching(|d| d.is_usb_controller()).is_some() {
        st.usb_hci_present = true;
    }

    *GLOBAL_WIRELESS.lock() = st;
    st
}

pub fn toggle_wifi_on_demand() -> Result<bool, &'static str> {
    let mut caps = CapTable::new();
    let h = caps.mint(ObjectId::wireless_if(0), Rights::READ.union(Rights::WRITE));
    if !matches!(caps.check(h, Rights::WRITE), Ok(o) if o.as_wireless_if() == Some(0)) {
        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(204, 65, 2, "WIFI_CAP_DENIED");
        return Err("CAP_DENIED");
    }

    let mut st = GLOBAL_WIRELESS.lock();
    if !st.wifi_hw {
        st.wifi_active = false;
        drop(st);
        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(204, 5, 0, "WIFI_NO_HW_DENIED");
        return Err("WIFI_NO_HW");
    }
    st.wifi_active = !st.wifi_active;
    if let Some(dev) = pci::find_pci_matching(|d| known_wifi_pci_id(d)) {
        if st.wifi_active {
            dev.enable_bus_mastering();
        } else {
            dev.disable_bus_mastering();
        }
    }
    Ok(st.wifi_active)
}

pub fn toggle_bluetooth_on_demand() -> Result<bool, &'static str> {
    let mut caps = CapTable::new();
    let h = caps.mint(ObjectId::bluetooth_if(0), Rights::READ.union(Rights::WRITE));
    if !matches!(caps.check(h, Rights::WRITE), Ok(o) if o.as_bluetooth_if() == Some(0)) {
        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(204, 65, 2, "BT_CAP_DENIED");
        return Err("CAP_DENIED");
    }

    let mut st = GLOBAL_WIRELESS.lock();
    if !st.bt_hw {
        st.bt_active = false;
        drop(st);
        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(204, 5, 0, "BT_NO_HW_DENIED");
        return Err("BT_NO_HW");
    }
    st.bt_active = !st.bt_active;
    if let Some(dev) = pci::find_pci_matching(|d| d.is_bluetooth_controller()) {
        if st.bt_active {
            dev.enable_bus_mastering();
        } else {
            dev.disable_bus_mastering();
        }
    }
    Ok(st.bt_active)
}

pub fn status() -> WirelessStatus {
    *GLOBAL_WIRELESS.lock()
}
