//! Nomadic RGB — lighting control for the Dareu TK51G / Husky Nomadic keyboard.
//!
//! One binary: double-click for the window, or call it from a terminal for the CLI.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod device;
mod hid;
mod protocol;
mod store;
mod ui;

use std::process::ExitCode;

use hid::Keyboard;
use protocol::{effect_name, parse_effect, Rgb, ZoneState};
use store::Store;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.is_empty() {
        return match run_gui() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("falha ao abrir a janela: {error}");
                show_error_dialog(&format!(
                    "Não foi possível abrir a janela do Nomadic RGB.\n\n{error}\n\nDetalhes salvos em %APPDATA%\\nomadic-rgb\\error.log"
                ));
                ExitCode::FAILURE
            }
        };
    }

    attach_console();

    match args[0].as_str() {
        "--help" | "-h" | "help" => {
            help();
            ExitCode::SUCCESS
        }
        "--version" | "-V" => {
            println!("nomadic-rgb {VERSION}");
            ExitCode::SUCCESS
        }
        _ => run_cli(&args),
    }
}

/// A GUI-subsystem binary has no console, so Explorer swallows `eprintln!`.
/// On failure show a native dialog and save the details to a log file.
fn show_error_dialog(message: &str) {
    let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    let caption: Vec<u16> = "Nomadic RGB"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            box_type: u32,
        ) -> i32;
    }

    const MB_OK: u32 = 0x0;
    const MB_ICONERROR: u32 = 0x10;
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn log_gui_error(message: &str) {
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let dir = base.join("nomadic-rgb");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("error.log"), message);
}

/// A GUI-subsystem binary started from a terminal has no console of its own;
/// borrow the parent's so the CLI can print.
fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn run_gui() -> Result<(), String> {
    // DirectX 12 (wgpu) works on any Windows 10+ machine, even with the basic
    // software adapter. OpenGL (glow) stays as fallback for machines whose
    // driver has OpenGL but no working DX12 adapter.
    let attempts = [
        (eframe::Renderer::Wgpu, "DirectX 12 (wgpu)"),
        (eframe::Renderer::Glow, "OpenGL (glow)"),
    ];
    let mut failures = Vec::new();
    for (renderer, label) in attempts {
        match run_gui_with(renderer) {
            Ok(()) => return Ok(()),
            Err(error) => failures.push(format!("{label}: {error}")),
        }
    }
    let details = failures.join("\n");
    log_gui_error(&details);
    Err(details)
}

fn run_gui_with(renderer: eframe::Renderer) -> eframe::Result<()> {
    let icon = eframe::egui::IconData {
        rgba: include_bytes!("../icon-window.rgba").to_vec(),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 950.0])
            .with_min_inner_size([1040.0, 760.0])
            .with_title("Nomadic RGB")
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "Nomadic RGB",
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(cc)))),
    )
}

// ------------------------------------------------------------------ CLI
fn run_cli(args: &[String]) -> ExitCode {
    let mut store = Store::load();
    let command = args[0].as_str();

    if command == "presets" {
        for profile in &store.profiles {
            let marker = if profile.name == store.settings.active_profile {
                "*"
            } else {
                " "
            };
            println!("{marker} {}", profile.name);
        }
        return ExitCode::SUCCESS;
    }

    let Some(keyboard) = Keyboard::open() else {
        eprintln!("teclado não encontrado — conecte pelo cabo USB");
        return ExitCode::FAILURE;
    };

    match command {
        "info" => {
            println!(
                "conectado · PID 0x{:04X}{}",
                keyboard.pid,
                if keyboard.is_wireless() {
                    " (receptor 2.4 GHz — sem leitura e sem confirmação; o RGB só é configurável pelo cabo USB)"
                } else {
                    ""
                }
            );
            for zone in keyboard.zones() {
                let state = keyboard.read_zone(zone.id).unwrap_or_default();
                println!(
                    "zona {} ({}): {}×{} · {} efeitos [{}] · efeito {} \"{}\" · brilho {} · velocidade {} · cores [{}]",
                    zone.id,
                    zone.label(),
                    zone.rows,
                    zone.cols,
                    zone.effects.len(),
                    zone.source,
                    state.effect,
                    effect_name(state.effect),
                    state.brightness,
                    state.speed,
                    state
                        .colors
                        .iter()
                        .map(|c| c.hex())
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
            ExitCode::SUCCESS
        }
        "set" => {
            if args.len() < 3 {
                eprintln!(
                    "uso: set <zona> <efeito|nome> [--color RRGGBB[,RRGGBB]] [--speed 1-3] [--flag 0|1] [--brightness 0-255]"
                );
                return ExitCode::FAILURE;
            }
            let Ok(zone) = args[1].parse::<u8>() else {
                eprintln!("zona inválida: {}", args[1]);
                return ExitCode::FAILURE;
            };
            let Some(effect) = parse_effect(&args[2]) else {
                eprintln!("efeito desconhecido: {}", args[2]);
                return ExitCode::FAILURE;
            };
            let mut state = keyboard.read_zone(zone).unwrap_or_default();
            state.effect = effect;
            let mut index = 3;
            while index < args.len() {
                match args[index].as_str() {
                    "--color" => {
                        if let Some(value) = args.get(index + 1) {
                            state.colors =
                                value.split(',').filter_map(Rgb::parse).take(5).collect();
                        }
                        index += 2;
                    }
                    "--speed" => {
                        if let Some(value) = args.get(index + 1).and_then(|v| v.parse().ok()) {
                            state.speed = value;
                        }
                        index += 2;
                    }
                    "--flag" => {
                        if let Some(value) = args.get(index + 1).and_then(|v| v.parse().ok()) {
                            state.flag = value;
                        }
                        index += 2;
                    }
                    "--brightness" => {
                        if let Some(value) = args.get(index + 1).and_then(|v| v.parse().ok()) {
                            state.brightness = value;
                        }
                        index += 2;
                    }
                    other => {
                        eprintln!("opção desconhecida: {other}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            write_and_report(&keyboard, zone, &state)
        }
        "bright" => {
            if args.len() < 3 {
                eprintln!("uso: bright <zona> <0-255>");
                return ExitCode::FAILURE;
            }
            let (Ok(zone), Ok(level)) = (args[1].parse::<u8>(), args[2].parse::<u8>()) else {
                eprintln!("argumentos inválidos");
                return ExitCode::FAILURE;
            };
            let mut state = keyboard.read_zone(zone).unwrap_or_default();
            state.brightness = level;
            write_and_report(&keyboard, zone, &state)
        }
        "off" => {
            let Ok(zone) = args.get(1).and_then(|v| v.parse().ok()).ok_or(()) else {
                eprintln!("uso: off <zona>");
                return ExitCode::FAILURE;
            };
            let state = ZoneState {
                effect: 0,
                brightness: 0,
                ..keyboard.read_zone(zone).unwrap_or_default()
            };
            write_and_report(&keyboard, zone, &state)
        }
        "save" => {
            let Some(name) = args.get(1) else {
                eprintln!("uso: save <nome>");
                return ExitCode::FAILURE;
            };
            let mut profile = store::Profile {
                name: name.clone(),
                zones: Default::default(),
            };
            for zone in keyboard.zones() {
                if let Some(state) = keyboard.read_zone(zone.id) {
                    profile.zones.insert(zone.id.to_string(), state);
                }
            }
            store.upsert(profile);
            store.settings.active_profile = name.clone();
            store.save_profiles();
            store.save_settings();
            println!("perfil \"{name}\" salvo em {}", store.data_dir().display());
            ExitCode::SUCCESS
        }
        "apply" => {
            let name = args
                .get(1)
                .cloned()
                .unwrap_or_else(|| store.settings.active_profile.clone());
            let Some(profile) = store.find(&name).cloned() else {
                eprintln!("perfil inexistente: {name}");
                return ExitCode::FAILURE;
            };
            let zones: Vec<u8> = keyboard.zones().iter().map(|z| z.id).collect();
            let mut ok = true;
            for (key, state) in &profile.zones {
                let Ok(zone) = key.parse::<u8>() else {
                    continue;
                };
                if !zones.contains(&zone) {
                    continue;
                }
                ok &= keyboard.write_zone(zone, state);
            }
            store.settings.active_profile = profile.name.clone();
            store.save_settings();
            println!(
                "{} perfil \"{}\"",
                if ok { "aplicado" } else { "falhou ao aplicar" },
                profile.name
            );
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        other => {
            eprintln!("comando desconhecido: {other}\n");
            help();
            ExitCode::FAILURE
        }
    }
}

fn write_and_report(keyboard: &Keyboard, zone: u8, state: &ZoneState) -> ExitCode {
    let requested = state.normalized();
    if keyboard.is_wireless() {
        // Este link nao devolve leitura: nao ha como confirmar nada, entao o CLI
        // nao finge sucesso nem falha. Diz o que fez e o que nao sabe.
        let sent = keyboard.write_zone_blind(zone, &requested);
        if !sent {
            eprintln!("o receptor recusou o pacote");
            return ExitCode::FAILURE;
        }
        eprintln!(
            "pacote enviado para a zona {zone} (\"{}\", brilho {}), mas este link não confirma: o app não sabe se o teclado mudou — pelo cabo USB a escrita é verificada.",
            effect_name(requested.effect),
            requested.brightness
        );
        return ExitCode::SUCCESS;
    }
    let ok = keyboard.write_zone(zone, &requested);
    match keyboard.read_zone(zone) {
        Some(read_back) => {
            println!(
                "{} zona {} → \"{}\" · brilho {} · velocidade {} · flag {} · cores [{}]",
                if ok { "ok" } else { "FALHOU" },
                zone,
                effect_name(read_back.effect),
                read_back.brightness,
                read_back.speed,
                read_back.flag,
                read_back
                    .colors
                    .iter()
                    .map(|c| c.hex())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            if read_back.effect != requested.effect {
                eprintln!(
                    "aviso: o teclado manteve \"{}\"",
                    effect_name(read_back.effect)
                );
            }
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        None => {
            eprintln!("sem resposta do teclado");
            ExitCode::FAILURE
        }
    }
}

fn help() {
    println!(
        "nomadic-rgb {VERSION} — controle de iluminação para Dareu TK51G / Husky Nomadic\n\
         \n\
         uso: nomadic-rgb                    abre a janela do app\n\
         \x20     nomadic-rgb info           lê o estado real de cada zona\n\
         \x20     nomadic-rgb set <zona> <efeito> [--color RRGGBB] [--speed 1-3] [--flag 0|1] [--brightness 0-255]\n\
         \x20     nomadic-rgb bright <zona> <0-255>\n\
         \x20     nomadic-rgb off <zona>\n\
         \x20     nomadic-rgb presets        lista os perfis\n\
         \x20     nomadic-rgb save <nome>    salva o estado atual como perfil\n\
         \x20     nomadic-rgb apply [nome]   aplica um perfil\n\
         \n\
         efeitos aceitam id (5) ou nome (onda, arco-iris, estatico…)"
    );
}
