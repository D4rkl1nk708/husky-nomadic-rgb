//! Sonda de escrita: tenta **todos** os transportes HID possíveis no receptor
//! 2.4 GHz (feature report, output report e WriteFile cru) e pisca vermelho em
//! cada combinação, para o usuário poder dizer qual (se alguma) acendeu o LED.
//!
//!     cargo run --example wireless

use std::ffi::c_void;
use std::ptr;
use std::thread::sleep;
use std::time::Duration;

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
    fn HidD_SetFeature(handle: *mut c_void, buffer: *mut c_void, length: u32) -> i32;
    fn HidD_SetOutputReport(handle: *mut c_void, buffer: *mut c_void, length: u32) -> i32;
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
    fn WriteFile(
        handle: *mut c_void,
        buffer: *const c_void,
        to_write: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
}

fn invalid(handle: *mut c_void) -> bool {
    handle.is_null() || handle as isize == -1
}

struct Iface {
    path: String,
    handle: *mut c_void,
    pid: u16,
    feature_len: u16,
    output_len: u16,
    usage_page: u16,
    usage: u16,
}

impl Drop for Iface {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

fn enumerate() -> Vec<Iface> {
    let mut out = Vec::new();
    let mut hid_guid = Guid::default();
    unsafe { HidD_GetHidGuid(&mut hid_guid) };
    let devices = unsafe { SetupDiGetClassDevsW(&hid_guid, ptr::null(), ptr::null_mut(), 0x12) };
    if invalid(devices) {
        println!("  SetupDiGetClassDevs falhou");
        return out;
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
            )
        };
        if required == 0 {
            continue;
        }
        let mut buf = vec![0u8; required as usize];
        let cb: u32 = if cfg!(target_pointer_width = "64") {
            8
        } else {
            6
        };
        buf[..4].copy_from_slice(&cb.to_ne_bytes());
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
        let units: Vec<u16> = buf[4..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_ne_bytes(*c))
            .take_while(|u| *u != 0)
            .collect();
        let path = String::from_utf16_lossy(&units);
        let wide_path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();

        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                0x8000_0000 | 0x4000_0000,
                3,
                ptr::null_mut(),
                3,
                0,
                ptr::null_mut(),
            )
        };
        if invalid(handle) {
            let err = std::io::Error::last_os_error();
            println!(
                "  open falhou ({err}): {}",
                path.rsplit(char::from(92)).next().unwrap_or("")
            );
            continue;
        }
        let mut attrs = HiddAttributes {
            size: std::mem::size_of::<HiddAttributes>() as u32,
            ..Default::default()
        };
        unsafe { HidD_GetAttributes(handle, &mut attrs) };
        if attrs.vendor_id != 0x260D {
            unsafe { CloseHandle(handle) };
            continue;
        }
        println!(
            "  achou VID 0x{:04X} PID 0x{:04X}",
            attrs.vendor_id, attrs.product_id
        );
        let mut caps = HidpCaps::default();
        let mut preparsed = ptr::null_mut();
        if unsafe { HidD_GetPreparsedData(handle, &mut preparsed) } != 0 {
            unsafe { HidP_GetCaps(preparsed, &mut caps) };
            unsafe { HidD_FreePreparsedData(preparsed) };
        }
        out.push(Iface {
            path,
            handle,
            pid: attrs.product_id,
            feature_len: caps.feature_report_byte_length,
            output_len: caps.output_report_byte_length,
            usage_page: caps.usage_page,
            usage: caps.usage,
        });
    }
    unsafe { SetupDiDestroyDeviceInfoList(devices) };
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Transport {
    Feature,
    OutputReport,
    WriteFile,
}

impl Transport {
    fn name(self) -> &'static str {
        match self {
            Transport::Feature => "SetFeature",
            Transport::OutputReport => "SetOutputReport",
            Transport::WriteFile => "WriteFile",
        }
    }
}

fn packet_effect(zone: u8, effect: u8, colors: &[[u8; 3]]) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[1] = (5 + colors.len() * 3) as u8;
    buf[2] = 3; // CLASS_LIGHTING
    buf[3] = 2; // LED_CMD_EFFECT
    buf[4] = 0; // profile
    buf[6] = zone;
    buf[7] = effect;
    buf[8] = 0; // flag
    buf[9] = 1; // speed
    buf[10] = colors.len() as u8;
    for (i, c) in colors.iter().enumerate() {
        buf[11 + i * 3] = c[0];
        buf[12 + i * 3] = c[1];
        buf[13 + i * 3] = c[2];
    }
    buf
}

fn packet_brightness(zone: u8, value: u8) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[1] = 2;
    buf[2] = 3; // CLASS_LIGHTING
    buf[3] = 3; // LED_CMD_BRIGHTNESS
    buf[4] = 0;
    buf[6] = zone;
    buf[7] = value;
    buf
}

fn send(iface: &Iface, transport: Transport, report_id: u8, target: u8, packet: &[u8; 64]) -> bool {
    let mut frame = [0u8; 65];
    frame[0] = report_id;
    frame[1..].copy_from_slice(packet);
    frame[1] = target;
    unsafe {
        match transport {
            Transport::Feature => {
                HidD_SetFeature(iface.handle, frame.as_mut_ptr() as *mut c_void, 65) != 0
            }
            Transport::OutputReport => {
                HidD_SetOutputReport(iface.handle, frame.as_mut_ptr() as *mut c_void, 65) != 0
            }
            Transport::WriteFile => {
                let mut written = 0u32;
                let mut raw = [0u8; 64];
                raw.copy_from_slice(&frame[1..]);
                WriteFile(
                    iface.handle,
                    raw.as_ptr() as *const c_void,
                    64,
                    &mut written,
                    ptr::null_mut(),
                ) != 0
            }
        }
    }
}

fn main() {
    let all = enumerate();
    println!("interfaces do teclado:");
    for iface in &all {
        println!(
            "  PID 0x{:04X}  feat={}  out={}  usage=0x{:04X}/0x{:04X}  {}",
            iface.pid,
            iface.feature_len,
            iface.output_len,
            iface.usage_page,
            iface.usage,
            iface.path.rsplit('\\').next().unwrap_or("")
        );
    }

    let candidates: Vec<&Iface> = all
        .iter()
        .filter(|i| i.feature_len > 0 || i.output_len > 0 || i.usage_page == 0xFF00)
        .collect();
    if candidates.is_empty() {
        println!("nenhuma interface utilizável");
        return;
    }

    let pairs = [(0u8, 0u8), (7, 1)];
    let transports = [
        Transport::Feature,
        Transport::OutputReport,
        Transport::WriteFile,
    ];
    let red = [[0xFFu8, 0x00, 0x00]];
    let mut step = 0;

    for iface in candidates {
        for transport in transports {
            for (report_id, target) in pairs {
                step += 1;
                println!(
                    "TESTE {step:02} -> {} feat={}  uso=0x{:04X}/0x{:04X}  report={report_id} target={target}",
                    transport.name(),
                    iface.feature_len,
                    iface.usage_page,
                    iface.usage
                );
                let ok1 = send(
                    iface,
                    transport,
                    report_id,
                    target,
                    &packet_effect(1, 1, &red),
                );
                let ok2 = send(
                    iface,
                    transport,
                    report_id,
                    target,
                    &packet_brightness(1, 255),
                );
                println!("           api: effect={ok1} bright={ok2}");
                sleep(Duration::from_millis(900));
                // devolve ao estado desligado para o próximo teste ficar visível
                send(
                    iface,
                    transport,
                    report_id,
                    target,
                    &packet_effect(1, 0, &[]),
                );
                sleep(Duration::from_millis(400));
            }
        }
    }
    println!("fim: {step} tentativas");
}
