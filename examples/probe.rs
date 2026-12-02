//! Sonda de desenvolvimento: mostra as interfaces HID do teclado e testa qual
//! combinação de report id / TargetId responde ao protocolo de iluminação.
//!
//!     cargo run --example probe
//!
//! Serve para descobrir o caminho de cada conexão (cabo, receptor 2.4 GHz,
//! Bluetooth) sem mexer na iluminação: só faz leituras.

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
    fn HidD_GetInputReport(handle: *mut c_void, buffer: *mut c_void, length: u32) -> i32;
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

struct Iface {
    path: String,
    handle: *mut c_void,
    vid: u16,
    pid: u16,
    feature_len: u16,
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
        return out;
    }
    let mut index = 0u32;
    loop {
        let mut data = SpDeviceInterfaceData {
            cb_size: std::mem::size_of::<SpDeviceInterfaceData>() as u32,
            ..Default::default()
        };
        if unsafe {
            SetupDiEnumDeviceInterfaces(devices, ptr::null_mut(), &hid_guid, index, &mut data)
        } == 0
        {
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
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                0xC000_0000,
                0x0000_0003,
                ptr::null_mut(),
                3,
                0,
                ptr::null_mut(),
            )
        };
        if invalid(handle) {
            continue;
        }
        let mut attrs = HiddAttributes {
            size: std::mem::size_of::<HiddAttributes>() as u32,
            ..Default::default()
        };
        unsafe { HidD_GetAttributes(handle, &mut attrs) };
        let mut caps = HidpCaps::default();
        let mut pp: *mut c_void = ptr::null_mut();
        if unsafe { HidD_GetPreparsedData(handle, &mut pp) } != 0 {
            unsafe { HidP_GetCaps(pp, &mut caps) };
            unsafe { HidD_FreePreparsedData(pp) };
        }
        out.push(Iface {
            path,
            handle,
            vid: attrs.vendor_id,
            pid: attrs.product_id,
            feature_len: caps.feature_report_byte_length,
            usage_page: caps.usage_page,
            usage: caps.usage,
        });
    }
    unsafe { SetupDiDestroyDeviceInfoList(devices) };
    out
}

/// Envia um `GET effect zone 1` e devolve a resposta, se houver.
fn try_get(iface: &Iface, report_id: u8, target: u8) -> Option<Vec<u8>> {
    let mut send = [0u8; 65];
    send[0] = report_id;
    send[1] = target;
    send[2] = 1; // header size
    send[3] = 2; // CLASS_LIGHTING
    send[4] = 0x82; // LED_CMD_EFFECT | GET
    send[5] = 1; // profile
    send[7] = 1; // zone
    if unsafe { HidD_SetFeature(iface.handle, send.as_mut_ptr() as *mut c_void, 65) } == 0 {
        return None;
    }
    for _ in 0..15 {
        let mut recv = [0u8; 65];
        let ok = unsafe { HidD_GetFeature(iface.handle, recv.as_mut_ptr() as *mut c_void, 65) };
        if ok != 0 {
            let status = recv[1] & 0x0F;
            if status == 2 {
                return Some(recv.to_vec());
            }
        }
        sleep(Duration::from_millis(15));
    }
    None
}

/// Varre classes/comandos com GET e mostra qualquer resposta: serve para saber
/// se o receptor responde a alguma coisa (o 2.4 GHz só devolve leitura de status).
fn sweep(iface: &Iface, report_id: u8, target: u8) {
    println!(
        "  varrendo classes 0..=12 (report_id={report_id} target={target}) no PID 0x{:04X}",
        iface.pid
    );
    for class in 0u8..=12 {
        for sub in 0u8..=3 {
            let mut send = [0u8; 65];
            send[0] = report_id;
            send[1] = target;
            send[2] = 0;
            send[3] = class;
            send[4] = sub | 0x80;
            send[5] = 0;
            if unsafe { HidD_SetFeature(iface.handle, send.as_mut_ptr() as *mut c_void, 65) } == 0 {
                continue;
            }
            for _ in 0..6 {
                let mut recv = [0u8; 65];
                let ok =
                    unsafe { HidD_GetFeature(iface.handle, recv.as_mut_ptr() as *mut c_void, 65) };
                if ok != 0 && (recv[1] & 0x0F) == 2 {
                    println!("    classe {class} sub {sub} -> {:02X?}", &recv[1..12]);
                    break;
                }
                sleep(Duration::from_millis(8));
            }
        }
    }
}

/// Testa só os comandos de iluminação (classe 3) variando report id, TargetId,
/// profile e zona — para achar como o receptor aceita configuração.
fn probe_light(iface: &Iface) {
    println!("  iluminação no PID 0x{:04X}:", iface.pid);
    for report_id in [0u8, 7u8] {
        for target in [0u8, 1u8] {
            for profile in [0u8, 1u8] {
                for zone in [1u8, 4u8] {
                    let mut send = [0u8; 65];
                    send[0] = report_id;
                    send[1] = target;
                    send[2] = 1; // HDR_SIZE
                    send[3] = 3; // CLASS_LIGHTING
                    send[4] = 0x82; // LED_CMD_EFFECT | GET
                    send[5] = profile;
                    send[7] = zone;
                    if unsafe {
                        HidD_SetFeature(iface.handle, send.as_mut_ptr() as *mut c_void, 65)
                    } == 0
                    {
                        continue;
                    }
                    let mut got = None;
                    for _ in 0..10 {
                        let mut recv = [0u8; 65];
                        let ok = unsafe {
                            HidD_GetFeature(iface.handle, recv.as_mut_ptr() as *mut c_void, 65)
                        };
                        if ok != 0 && (recv[1] & 0x0F) == 2 {
                            got = Some(recv[1..9].to_vec());
                            break;
                        }
                        sleep(Duration::from_millis(10));
                    }
                    if let Some(reply) = got {
                        println!(
                            "    report={report_id} target={target} profile={profile} zona={zone} -> {:02X?}",
                            reply
                        );
                    }
                }
            }
        }
    }
}

/// Experimento: manda um SET de iluminação pelo receptor e diz se houve
/// SetFeature ok / resposta. Não confirma o efeito visual — isso é com o dono.
fn probe_write(iface: &Iface) {
    for report_id in [0u8, 7u8] {
        for target in [0u8, 1u8] {
            for (rotulo, effect, bright, colors) in [
                (
                    "estatico vermelho brilho 200",
                    1u8,
                    200u8,
                    &[255u8, 0, 0][..],
                ),
                ("onda brilho 150", 5u8, 150u8, &[][..]),
                ("ESTATICO VERDE brilho 255", 1u8, 255u8, &[0u8, 255, 0][..]),
            ] {
                let mut send = [0u8; 65];
                send[0] = report_id;
                send[1] = target;
                send[2] = (5 + colors.len()) as u8; // HDR_SIZE
                send[3] = 3; // CLASS_LIGHTING
                send[4] = 0x02; // LED_CMD_EFFECT | SET
                send[5] = 1; // profile
                send[7] = 1; // zone
                send[8] = effect;
                send[9] = 0; // flag
                send[10] = 2; // speed
                send[11] = (colors.len() / 3) as u8;
                for (i, c) in colors.iter().enumerate() {
                    send[12 + i] = *c;
                }
                let sent =
                    unsafe { HidD_SetFeature(iface.handle, send.as_mut_ptr() as *mut c_void, 65) };
                let mut reply = String::from("sem resposta");
                for _ in 0..6 {
                    let mut recv = [0u8; 65];
                    let ok = unsafe {
                        HidD_GetFeature(iface.handle, recv.as_mut_ptr() as *mut c_void, 65)
                    };
                    if ok != 0 && (recv[1] & 0x0F) == 2 {
                        reply = format!("{:02X?}", &recv[1..8]);
                        break;
                    }
                    sleep(Duration::from_millis(10));
                }

                // brightness
                let mut b = [0u8; 65];
                b[0] = report_id;
                b[1] = target;
                b[2] = 2;
                b[3] = 3;
                b[4] = 0x03;
                b[5] = 1;
                b[7] = 1;
                b[8] = bright;
                unsafe { HidD_SetFeature(iface.handle, b.as_mut_ptr() as *mut c_void, 65) };

                println!(
                    "  report={report_id} target={target} {rotulo}: SetFeature={} reply={reply}",
                    sent != 0
                );
            }
        }
    }
}

/// Varre TODOS os report ids (0..=12) x target (0..=3) mandando GET effect,
/// e tambem le o pipe de entrada depois de uma escrita — pode haver resposta
/// por interrupt IN em vez de feature report.
fn probe_deep(iface: &Iface) {
    println!("  varredura profunda no PID 0x{:04X}:", iface.pid);
    for report_id in 0u8..=12 {
        for target in 0u8..=3 {
            let mut send = [0u8; 65];
            send[0] = report_id;
            send[1] = target;
            send[2] = 1;
            send[3] = 3;
            send[4] = 0x82;
            send[5] = 1;
            send[7] = 1;
            if unsafe { HidD_SetFeature(iface.handle, send.as_mut_ptr() as *mut c_void, 65) } == 0 {
                continue;
            }
            let mut got = None;
            for _ in 0..5 {
                let mut recv = [0u8; 65];
                let ok =
                    unsafe { HidD_GetFeature(iface.handle, recv.as_mut_ptr() as *mut c_void, 65) };
                if ok != 0 && (recv[1] & 0x0F) == 2 {
                    got = Some(recv[1..9].to_vec());
                    break;
                }
                let mut inbuf = [0u8; 65];
                let ok_in = unsafe {
                    HidD_GetInputReport(iface.handle, inbuf.as_mut_ptr() as *mut c_void, 65)
                };
                if ok_in != 0 {
                    got = Some(inbuf[0..8].to_vec());
                    println!(
                        "    (input report!) report={report_id} target={target} -> {got:02X?}"
                    );
                    break;
                }
                sleep(Duration::from_millis(10));
            }
            if let Some(reply) = got {
                println!("    report={report_id} target={target} -> {reply:02X?}");
            }
        }
    }
}

fn main() {
    println!("interfaces HID do teclado (VID 260D):\n");
    let ifaces = enumerate();
    let mut usable = Vec::new();
    for iface in &ifaces {
        if iface.vid != 0x260D {
            continue;
        }
        let short = iface
            .path
            .rsplit("hid#")
            .next()
            .unwrap_or(&iface.path)
            .split('#')
            .next()
            .unwrap_or("?")
            .to_string();
        println!(
            "PID 0x{:04X}  feature_len={:<3} usage=0x{:04X}/0x{:04X}  {short}",
            iface.pid, iface.feature_len, iface.usage_page, iface.usage
        );
        if iface.feature_len >= 65 {
            usable.push(iface);
        }
    }

    if usable.is_empty() {
        println!("\nnenhuma interface com feature report de 65 bytes");
        return;
    }

    if std::env::args().any(|a| a == "--deep") {
        for iface in &usable {
            probe_deep(iface);
        }
        return;
    }

    if std::env::args().any(|a| a == "--write") {
        for iface in &usable {
            probe_write(iface);
        }
        return;
    }

    if std::env::args().any(|a| a == "--light") {
        for iface in &usable {
            probe_light(iface);
        }
        return;
    }

    if std::env::args().any(|a| a == "--sweep") {
        for iface in &usable {
            for report_id in [0u8, 7u8] {
                for target in [0u8, 1u8] {
                    sweep(iface, report_id, target);
                }
            }
        }
        return;
    }

    println!("\ntestando combinações report id / TargetId:");
    for iface in &usable {
        for report_id in [0u8, 7u8] {
            for target in [0u8, 1u8] {
                match try_get(iface, report_id, target) {
                    Some(reply) => {
                        println!(
                            "  PID 0x{:04X} report_id={report_id} target={target} -> RESPOSTA: {:02X?}",
                            iface.pid,
                            &reply[..14]
                        );
                    }
                    None => {
                        println!(
                            "  PID 0x{:04X} report_id={report_id} target={target} -> sem resposta",
                            iface.pid
                        );
                    }
                }
            }
        }
    }
}
