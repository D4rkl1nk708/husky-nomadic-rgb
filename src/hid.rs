//! Windows HID transport for the keyboard's vendor feature-report interface.
//!
//! The protocol lives on whichever HID interface reports a 65-byte feature report
//! (report id + 64-byte payload). Usage page is *not* a reliable selector: on this
//! keyboard the real interface advertises Consumer (0x000C) while two decoy
//! collections claim Vendor-Defined (0xFF00) and have zero feature length.

use std::ffi::c_void;
use std::ptr;
use std::thread::sleep;
use std::time::Duration;

use crate::protocol::{self, ZoneInfo, ZoneState};

const VENDOR_ID: u16 = 0x260D;
const PID_KEYBOARD: u16 = 0x0101;
const PID_DONGLE: u16 = 0x0042;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_EXISTING: u32 = 3;
const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Default)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
#[derive(Default)]
struct HiddAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version_number: u16,
}

#[repr(C)]
#[derive(Default)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    input_report_byte_length: u16,
    output_report_byte_length: u16,
    feature_report_byte_length: u16,
    reserved: [u16; 17],
    number_link_collection_nodes: u16,
    number_input_button_caps: u16,
    number_input_value_caps: u16,
    number_input_data_indices: u16,
    number_output_button_caps: u16,
    number_output_value_caps: u16,
    number_output_data_indices: u16,
    number_feature_button_caps: u16,
    number_feature_value_caps: u16,
    number_feature_data_indices: u16,
}

#[link(name = "hid")]
extern "system" {
    fn HidD_GetHidGuid(guid: *mut Guid);
    fn HidD_GetAttributes(handle: *mut c_void, attributes: *mut HiddAttributes) -> i32;
    fn HidD_GetPreparsedData(handle: *mut c_void, preparsed: *mut *mut c_void) -> i32;
    fn HidD_FreePreparsedData(preparsed: *mut c_void) -> i32;
    fn HidP_GetCaps(preparsed: *mut c_void, caps: *mut HidpCaps) -> i32;
    fn HidD_GetFeature(handle: *mut c_void, buffer: *mut c_void, length: u32) -> i32;
    fn HidD_SetFeature(handle: *mut c_void, buffer: *mut c_void, length: u32) -> i32;
}

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(
        class_guid: *const Guid,
        enumerator: *const u16,
        parent: *mut c_void,
        flags: u32,
    ) -> *mut c_void;
    fn SetupDiEnumDeviceInterfaces(
        devices: *mut c_void,
        dev_info: *mut c_void,
        guid: *const Guid,
        index: u32,
        data: *mut SpDeviceInterfaceData,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        devices: *mut c_void,
        data: *mut SpDeviceInterfaceData,
        detail: *mut c_void,
        detail_size: u32,
        required: *mut u32,
        dev_info: *mut c_void,
    ) -> i32;
    fn SetupDiDestroyDeviceInfoList(devices: *mut c_void) -> i32;
}

extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

fn invalid(handle: *mut c_void) -> bool {
    handle.is_null() || handle as isize == -1
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An open vendor interface of the keyboard.
pub struct Keyboard {
    handle: *mut c_void,
    pub pid: u16,
    /// Feature report id used by this link: 0 over USB cable, 7 over the 2.4 GHz
    /// receiver / Bluetooth (the vendor driver switches on the same condition).
    pub report_id: u8,
    /// `HDR_STATUS` byte: 0 on a wired link, 1 when talking through a receiver.
    pub target: u8,
}

impl Keyboard {
    /// Walks every HID interface of `260D:*` and keeps the one that exposes a
    /// 65-byte feature report.
    pub fn open() -> Option<Self> {
        let mut hid_guid = Guid::default();
        unsafe { HidD_GetHidGuid(&mut hid_guid) };

        let devices = unsafe {
            SetupDiGetClassDevsW(
                &hid_guid,
                ptr::null(),
                ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if invalid(devices) {
            return None;
        }

        let mut index = 0u32;
        loop {
            let mut data = SpDeviceInterfaceData {
                cb_size: std::mem::size_of::<SpDeviceInterfaceData>() as u32,
                ..Default::default()
            };
            let ok = unsafe {
                SetupDiEnumDeviceInterfaces(devices, ptr::null_mut(), &hid_guid, index, &mut data)
            };
            if ok == 0 {
                break;
            }
            index += 1;

            let mut required = 0u32;
            unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    devices,
                    &mut data,
                    ptr::null_mut(),
                    0,
                    &mut required,
                    ptr::null_mut(),
                );
            }
            if required == 0 {
                continue;
            }

            // SP_DEVICE_INTERFACE_DETAIL_DATA_W: cbSize (4 bytes) then the path as UTF-16
            let mut buf = vec![0u8; required as usize];
            let cb_size: u32 = if cfg!(target_pointer_width = "64") {
                8
            } else {
                6
            };
            buf[..4].copy_from_slice(&cb_size.to_ne_bytes());
            let ok = unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    devices,
                    &mut data,
                    buf.as_mut_ptr() as *mut c_void,
                    required,
                    &mut required,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                continue;
            }
            let path_units: Vec<u16> = buf[4..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_ne_bytes(*c))
                .take_while(|u| *u != 0)
                .collect();
            let path = String::from_utf16_lossy(&path_units);

            if let Some(keyboard) = Self::try_interface(&path) {
                unsafe { SetupDiDestroyDeviceInfoList(devices) };
                return Some(keyboard);
            }
        }

        unsafe { SetupDiDestroyDeviceInfoList(devices) };
        None
    }

    fn try_interface(path: &str) -> Option<Self> {
        let path_w = wide(path);
        let handle = unsafe {
            CreateFileW(
                path_w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null_mut(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            )
        };
        if invalid(handle) {
            return None;
        }

        let mut attributes = HiddAttributes {
            size: std::mem::size_of::<HiddAttributes>() as u32,
            ..Default::default()
        };
        let has_attributes = unsafe { HidD_GetAttributes(handle, &mut attributes) } != 0;
        let matches = has_attributes
            && attributes.vendor_id == VENDOR_ID
            && (attributes.product_id == PID_KEYBOARD || attributes.product_id == PID_DONGLE);

        let mut feature_length = 0u16;
        if matches {
            let mut preparsed: *mut c_void = ptr::null_mut();
            if unsafe { HidD_GetPreparsedData(handle, &mut preparsed) } != 0 {
                let mut caps = HidpCaps::default();
                if unsafe { HidP_GetCaps(preparsed, &mut caps) } != 0 {
                    feature_length = caps.feature_report_byte_length;
                }
                unsafe { HidD_FreePreparsedData(preparsed) };
            }
        }

        if feature_length != 65 {
            unsafe { CloseHandle(handle) };
            return None;
        }

        let (report_id, target) = match Self::handshake(handle) {
            Some(pair) => pair,
            None => {
                // interface de 65 bytes que nao responde ao protocolo (ex.: dongle
                // em modo somente leitura): segue com o padrao do cabo
                (
                    if attributes.product_id == PID_DONGLE {
                        7
                    } else {
                        0
                    },
                    0,
                )
            }
        };

        Some(Self {
            handle,
            pid: attributes.product_id,
            report_id,
            target,
        })
    }

    /// True when opened over the 2.4 GHz receiver.
    pub fn is_wireless(&self) -> bool {
        self.pid == PID_DONGLE
    }

    /// Probes the link to find which feature report id / TargetId pair answers a
    /// harmless `GET effect`. The cable answers (0, 0); the vendor driver uses
    /// report id 7 whenever it detects a wireless link, so both are tried.
    fn handshake(handle: *mut c_void) -> Option<(u8, u8)> {
        for (report_id, target) in [(0u8, 0u8), (7, 1), (7, 0), (0, 1)] {
            let mut send = [0u8; 65];
            send[0] = report_id;
            send[1] = target;
            send[2] = 1;
            send[3] = protocol::CLASS_LIGHTING;
            send[4] = protocol::LED_CMD_EFFECT | protocol::GET;
            send[5] = protocol::PROFILE_DEFAULT;
            send[7] = 1;
            if unsafe { HidD_SetFeature(handle, send.as_mut_ptr() as *mut c_void, 65) } == 0 {
                continue;
            }
            for _ in 0..8 {
                let mut recv = [0u8; 65];
                let ok = unsafe { HidD_GetFeature(handle, recv.as_mut_ptr() as *mut c_void, 65) };
                if ok != 0 && (recv[1] & 0x0F) == 2 {
                    return Some((report_id, target));
                }
                sleep(Duration::from_millis(8));
            }
        }
        None
    }

    /// Sends one feature report and polls for the "ready" reply.
    fn command(&self, packet: &[u8; 64]) -> Option<[u8; 64]> {
        let mut send = [0u8; 65];
        send[0] = self.report_id;
        send[1..].copy_from_slice(packet);
        send[1] = self.target;
        if unsafe { HidD_SetFeature(self.handle, send.as_mut_ptr() as *mut c_void, 65) } == 0 {
            return None;
        }
        for _ in 0..20 {
            let mut recv = [0u8; 65];
            let ok = unsafe { HidD_GetFeature(self.handle, recv.as_mut_ptr() as *mut c_void, 65) };
            if ok != 0 && (recv[1] & 0x0F) == 2 {
                let mut out = [0u8; 64];
                out.copy_from_slice(&recv[1..]);
                return Some(out);
            }
            sleep(Duration::from_millis(10));
        }
        None
    }

    pub fn read_zone(&self, zone: u8) -> Option<ZoneState> {
        let reply = self.command(&protocol::get_effect(zone))?;
        let mut state = protocol::parse_effect_reply(&reply)?;
        state.brightness = self
            .command(&protocol::get_brightness(zone))
            .and_then(|r| protocol::parse_brightness_reply(&r))
            .unwrap_or(state.brightness);
        Some(state)
    }

    pub fn read_zone_info(&self, zone: u8) -> Option<ZoneInfo> {
        let reply = self.command(&protocol::get_attribute(zone))?;
        protocol::parse_attribute_reply(&reply, zone)
    }

    /// `LED_CMD_ID_LIST` is a multi-packet read: probe, then 48-byte chunks.
    pub fn zone_ids(&self) -> Option<Vec<u8>> {
        let probe = self.command(&protocol::get_zone_id_probe())?;
        let total = probe[6] as usize;
        if total == 0 || total > 64 {
            return None;
        }
        let mut data = Vec::with_capacity(total);
        let mut offset = 0usize;
        while offset < total {
            let chunk = self.command(&protocol::get_zone_id_chunk(total as u8, offset as u8))?;
            for i in 0..48 {
                if data.len() >= total {
                    break;
                }
                data.push(*chunk.get(8 + i)?);
            }
            offset += 48;
        }
        // the vendor driver collapses ids 0 and 1 into whichever comes first
        let mut ids: Vec<u8> = Vec::new();
        let mut saw_low = false;
        for id in data {
            if id <= 1 {
                if !saw_low {
                    ids.push(id);
                    saw_low = true;
                }
            } else if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Some(ids)
    }

    /// Enumerates the zones the firmware reports, falling back to a sweep of 0..=7.
    pub fn zones(&self) -> Vec<ZoneInfo> {
        let mut out = Vec::new();
        if let Some(ids) = self.zone_ids() {
            for id in ids {
                if let Some(mut info) = self.read_zone_info(id) {
                    info.source = "fw";
                    out.push(info);
                }
            }
        }
        if out.is_empty() {
            for id in 0u8..=7 {
                if self.read_zone(id).is_some() {
                    if let Some(mut info) = self.read_zone_info(id) {
                        info.source = "sweep";
                        out.push(info);
                    }
                }
            }
        }
        out
    }

    /// Sends effect + brightness without waiting for an acknowledgement.
    ///
    /// The 2.4 GHz receiver accepts the feature reports (`HidD_SetFeature` returns
    /// success) but never answers a read, so there is nothing to wait for. Returns
    /// whether the transport accepted both reports — not whether the firmware
    /// applied them.
    pub fn write_zone_blind(&self, zone: u8, state: &ZoneState) -> bool {
        let normalized = state.normalized();
        self.send_packet(&protocol::set_effect(zone, &normalized))
            && self.send_packet(&protocol::set_brightness(zone, normalized.brightness))
    }

    fn send_packet(&self, packet: &[u8; 64]) -> bool {
        let mut send = [0u8; 65];
        send[0] = self.report_id;
        send[1..].copy_from_slice(packet);
        send[1] = self.target;
        (unsafe { HidD_SetFeature(self.handle, send.as_mut_ptr() as *mut c_void, 65) }) != 0
    }

    /// Writes effect + brightness and reports whether the firmware acknowledged both.
    pub fn write_zone(&self, zone: u8, state: &ZoneState) -> bool {
        let normalized = state.normalized();
        let effect_ok = self
            .command(&protocol::set_effect(zone, &normalized))
            .is_some();
        let brightness_ok = self
            .command(&protocol::set_brightness(zone, normalized.brightness))
            .is_some();
        effect_ok && brightness_ok
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        if !invalid(self.handle) {
            unsafe { CloseHandle(self.handle) };
        }
    }
}
