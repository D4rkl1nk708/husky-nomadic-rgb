//! Dareu TK51G / Husky Nomadic lighting protocol (`USB VID_260D&PID_0101`).
//!
//! Wire format, zone numbering and effect ids come from the reverse-engineered
//! protocol documented by `open-ek75` (see README); every value here was also
//! replayed against real hardware.

use serde::{Deserialize, Serialize};

/// A single 8-bit-per-channel colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parses `RRGGBB` (with or without `#`).
    pub fn parse(text: &str) -> Option<Self> {
        let s = text.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Self::new(
            ((v >> 16) & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            (v & 0xFF) as u8,
        ))
    }

    pub fn hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// `(r, g, b)` as floats in 0..=1, for the UI.
    pub fn to_f32(self) -> [f32; 3] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
        ]
    }

    pub fn from_f32(rgb: [f32; 3]) -> Self {
        Self::new(
            (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    }
}

/// Zig-zag hue ramp mirroring the vendor's own table, used by the preview.
pub fn hue_ramp(t: f32) -> Rgb {
    let h = (t.rem_euclid(1.0)) * 6.0;
    let s = 1.0;
    let v = 1.0;
    let i = h.floor() as i32;
    let f = h - h.floor();
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t2 = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i.rem_euclid(6) {
        0 => (v, t2, p),
        1 => (q, v, p),
        2 => (p, v, t2),
        3 => (p, q, v),
        4 => (t2, p, v),
        _ => (v, p, q),
    };
    Rgb::new((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

/// Effect ids from `TG_LIGHT_EFFECT_INDEX`, with the labels the official pt-BR
/// software shows (effect 10 is "Rotate" on the wire but "Difusão" to users).
pub const EFFECT_NAMES: &[(u8, &str)] = &[
    (0, "Desligado"),
    (1, "Estático"),
    (2, "Respiração"),
    (3, "RGB Néon"),
    (4, "Reativo"),
    (5, "Onda"),
    (6, "Gota de chuva"),
    (7, "Juntar"),
    (8, "Ondulação"),
    (9, "RunningLight"),
    (10, "Difusão"),
    (11, "Estrelado"),
    (12, "Aquecimento"),
    (13, "Moldura 1"),
    (14, "Moldura 2"),
    (15, "Moldura 3"),
    (16, "Moldura 4"),
    (17, "Moldura 5"),
    (18, "Streaming"),
    (19, "Volta"),
    (20, "Arco-íris"),
    (21, "Onda de Luz"),
    (22, "Fluxo Estável"),
    (23, "Inicialização"),
    (24, "Reativo por área"),
    (25, "Reativo em linha"),
    (26, "Cachoeira"),
    (27, "Varredura"),
    (28, "Batida"),
    (29, "Fluxo"),
    (30, "Respiração de coração"),
    (31, "Respiração lunar"),
    (32, "Respiração estelar"),
];

pub fn effect_name(id: u8) -> String {
    EFFECT_NAMES
        .iter()
        .find(|(e, _)| *e == id)
        .map(|(_, n)| n.to_string())
        .unwrap_or_else(|| format!("Efeito {id}"))
}

/// Folds accents and case so `estatico` matches `Estático`.
fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other.to_ascii_lowercase(),
        })
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Accepts an id or a name (`onda`, `Arco-íris`, `20`).
pub fn parse_effect(text: &str) -> Option<u8> {
    if let Ok(id) = text.trim().parse::<u8>() {
        return Some(id);
    }
    let want = fold(text);
    EFFECT_NAMES
        .iter()
        .find(|(_, name)| fold(name) == want)
        .map(|(id, _)| *id)
}

/// `Off` has no colour by construction; `RGB Néon` makes the firmware drop the list.
pub fn ignores_color(effect: u8) -> bool {
    effect == 0 || effect == 3
}

/// Effects where the speed byte means something (the vendor's 1-3 slider).
pub fn has_speed(effect: u8) -> bool {
    effect != 0 && effect != 1
}

/// The vendor app never sends 0: it rewrites a stored 0 to 2 before transmitting.
/// Sending 0 freezes the animation on its first frame, which reads as "the effect
/// did nothing" while the colour still changes.
pub fn normalize_speed(effect: u8, speed: u8) -> u8 {
    if !has_speed(effect) {
        0
    } else if !(1..=3).contains(&speed) {
        2
    } else {
        speed
    }
}

/// Live (or stored) lighting state of one zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneState {
    pub effect: u8,
    #[serde(default)]
    pub flag: u8,
    #[serde(default)]
    pub speed: u8,
    #[serde(default = "default_brightness")]
    pub brightness: u8,
    #[serde(default)]
    pub colors: Vec<Rgb>,
}

fn default_brightness() -> u8 {
    128
}

impl Default for ZoneState {
    fn default() -> Self {
        Self {
            effect: 1,
            flag: 0,
            speed: 2,
            brightness: 120,
            colors: Vec::new(),
        }
    }
}

impl ZoneState {
    /// Fixes the fields the firmware would silently reinterpret before a write.
    pub fn normalized(&self) -> Self {
        let mut out = self.clone();
        out.speed = normalize_speed(out.effect, out.speed);
        if ignores_color(out.effect) {
            out.colors.clear();
        }
        out.colors.truncate(5); // vendor app refuses more than five
        out
    }
}

/// What the keyboard reports about a zone (`LED_CMD_ATTRIBUTE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneInfo {
    pub id: u8,
    pub kind: u8,
    pub fps: u8,
    pub rows: u8,
    pub cols: u8,
    pub effects_raw: Vec<u8>,
    /// `effects_raw` without the per-frame effects the vendor UI hides.
    pub effects: Vec<u8>,
    /// How the zone list was obtained: `fw` (device answered) or `sweep`.
    pub source: &'static str,
}

impl ZoneInfo {
    pub fn leds(&self) -> usize {
        (self.rows as usize) * (self.cols as usize)
    }

    /// Portuguese label used across the UI.
    pub fn label(&self) -> String {
        match self.id {
            1 => "Matriz de teclas".to_string(),
            4 => "Barra lateral".to_string(),
            other => format!("Zona {other}"),
        }
    }

    /// True when this zone's colour list is ignored for the given effect.
    pub fn ignores_colors_for(&self, effect: u8) -> bool {
        ignores_color(effect) || (self.id == 4 && effect == 1)
    }
}

/// The 16 colours the vendor app hardcodes for the side light under `Static`.
pub const SIDE_LIGHT_PATTERN: [Rgb; 16] = [
    Rgb::new(0x00, 0x00, 0xFF),
    Rgb::new(0x00, 0xFF, 0x00),
    Rgb::new(0xFF, 0x00, 0x00),
    Rgb::new(0xFF, 0xC8, 0x10),
    Rgb::new(0xFF, 0x00, 0xFF),
    Rgb::new(0xFF, 0x80, 0xFF),
    Rgb::new(0x00, 0x00, 0xFF),
    Rgb::new(0x00, 0xFF, 0x00),
    Rgb::new(0x00, 0xFF, 0x00),
    Rgb::new(0x00, 0x00, 0xFF),
    Rgb::new(0xFF, 0x00, 0xFF),
    Rgb::new(0xFF, 0x80, 0xFF),
    Rgb::new(0xFF, 0xC8, 0x10),
    Rgb::new(0xFF, 0x00, 0x00),
    Rgb::new(0x00, 0xFF, 0x00),
    Rgb::new(0x00, 0x00, 0xFF),
];

// ---------------------------------------------------------------- packets
pub const CLASS_LIGHTING: u8 = 3;
pub const LED_CMD_ID_LIST: u8 = 0;
pub const LED_CMD_ATTRIBUTE: u8 = 1;
pub const LED_CMD_EFFECT: u8 = 2;
pub const LED_CMD_BRIGHTNESS: u8 = 3;
pub const GET: u8 = 0x80;
pub const PROFILE_DEFAULT: u8 = 1;

/// Builds the 64-byte feature report body (report id is added by the transport).
pub fn packet(class: u8, command: u8, profile: u8, payload: &[u8]) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[0] = 0; // target id: 0 = wired
    buf[1] = payload.len() as u8;
    buf[2] = class;
    buf[3] = command;
    buf[4] = profile;
    buf[5] = 0;
    for (i, byte) in payload.iter().take(58).enumerate() {
        buf[6 + i] = *byte;
    }
    buf
}

pub fn get_effect(zone: u8) -> [u8; 64] {
    packet(
        CLASS_LIGHTING,
        LED_CMD_EFFECT | GET,
        PROFILE_DEFAULT,
        &[zone],
    )
}

pub fn get_brightness(zone: u8) -> [u8; 64] {
    packet(
        CLASS_LIGHTING,
        LED_CMD_BRIGHTNESS | GET,
        PROFILE_DEFAULT,
        &[zone, 0],
    )
}

/// `LED_CMD_ATTRIBUTE` leaves the profile byte at 0, unlike every other lighting command.
pub fn get_attribute(zone: u8) -> [u8; 64] {
    packet(CLASS_LIGHTING, LED_CMD_ATTRIBUTE | GET, 0, &[zone])
}

pub fn get_zone_id_probe() -> [u8; 64] {
    packet(CLASS_LIGHTING, LED_CMD_ID_LIST | GET, PROFILE_DEFAULT, &[])
}

pub fn get_zone_id_chunk(total: u8, offset: u8) -> [u8; 64] {
    packet(
        CLASS_LIGHTING,
        LED_CMD_ID_LIST | GET,
        PROFILE_DEFAULT,
        &[total, offset],
    )
}

/// `SetLightingEffect`: zone, effect, direction flag, speed, colour count, RGB×N.
pub fn set_effect(zone: u8, state: &ZoneState) -> [u8; 64] {
    let state = state.normalized();
    let mut payload = Vec::with_capacity(5 + state.colors.len() * 3);
    payload.push(zone);
    payload.push(state.effect);
    payload.push(state.flag);
    payload.push(state.speed);
    payload.push(state.colors.len() as u8);
    for c in &state.colors {
        payload.push(c.r);
        payload.push(c.g);
        payload.push(c.b);
    }
    packet(CLASS_LIGHTING, LED_CMD_EFFECT, PROFILE_DEFAULT, &payload)
}

pub fn set_brightness(zone: u8, brightness: u8) -> [u8; 64] {
    packet(
        CLASS_LIGHTING,
        LED_CMD_BRIGHTNESS,
        PROFILE_DEFAULT,
        &[zone, brightness],
    )
}

// ---------------------------------------------------------------- replies
pub fn parse_effect_reply(reply: &[u8]) -> Option<ZoneState> {
    if reply.len() < 11 {
        return None;
    }
    let count = (reply[10] as usize).min(5);
    let mut colors = Vec::with_capacity(count);
    for i in 0..count {
        let base = 11 + i * 3;
        if base + 2 >= reply.len() {
            break;
        }
        colors.push(Rgb::new(reply[base], reply[base + 1], reply[base + 2]));
    }
    Some(ZoneState {
        effect: reply[7],
        flag: reply[8],
        speed: reply[9],
        brightness: 0, // filled by the brightness read
        colors,
    })
}

pub fn parse_brightness_reply(reply: &[u8]) -> Option<u8> {
    reply.get(7).copied()
}

pub fn parse_attribute_reply(reply: &[u8], zone: u8) -> Option<ZoneInfo> {
    if reply.len() < 12 || reply[6] != zone {
        return None;
    }
    let count = (reply[11] as usize).min(40);
    let mut effects_raw = Vec::with_capacity(count);
    for i in 0..count {
        match reply.get(12 + i) {
            Some(e) => effects_raw.push(*e),
            None => break,
        }
    }
    // the vendor app hides the per-frame effects it cannot drive with a colour list
    let effects = effects_raw
        .iter()
        .copied()
        .filter(|e| *e != 18 && !(13..=17).contains(e))
        .collect();
    Some(ZoneInfo {
        id: zone,
        kind: reply[7],
        fps: reply[8],
        rows: reply[9].max(1),
        cols: reply[10].max(1),
        effects_raw,
        effects,
        source: "fw",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(Rgb::parse("#00ff00"), Some(Rgb::new(0, 255, 0)));
        assert_eq!(Rgb::parse("00FF00"), Some(Rgb::new(0, 255, 0)));
        assert_eq!(Rgb::parse("nope"), None);
        assert_eq!(Rgb::new(46, 125, 255).hex(), "2E7DFF");
    }

    #[test]
    fn resolves_effect_names_with_accents() {
        assert_eq!(parse_effect("estatico"), Some(1));
        assert_eq!(parse_effect("Estático"), Some(1));
        assert_eq!(parse_effect("arco-iris"), Some(20));
        assert_eq!(parse_effect("Arco-íris"), Some(20));
        assert_eq!(parse_effect("5"), Some(5));
        assert_eq!(parse_effect("nao existe"), None);
    }

    #[test]
    fn never_sends_speed_zero_on_animated_effects() {
        // regression: speed 0 freezes the animation, so the effect looks static
        assert_eq!(normalize_speed(5, 0), 2);
        assert_eq!(normalize_speed(2, 0), 2);
        assert_eq!(normalize_speed(5, 3), 3);
        assert_eq!(normalize_speed(1, 0), 0); // Static has no speed
        assert_eq!(normalize_speed(0, 0), 0); // Off has none either
    }

    #[test]
    fn packet_header_is_well_formed() {
        let p = get_effect(1);
        assert_eq!(p[0], 0);
        assert_eq!(p[1], 1);
        assert_eq!(p[2], CLASS_LIGHTING);
        assert_eq!(p[3], LED_CMD_EFFECT | GET);
        assert_eq!(p[4], PROFILE_DEFAULT);
        assert_eq!(p[5], 0);
        assert_eq!(p[6], 1);
    }

    #[test]
    fn attribute_reads_profile_zero() {
        let p = get_attribute(4);
        assert_eq!(p[4], 0, "LED_CMD_ATTRIBUTE must not carry a profile id");
    }

    #[test]
    fn set_effect_encodes_colors_and_count() {
        let st = ZoneState {
            effect: 1,
            flag: 0,
            speed: 0,
            brightness: 200,
            colors: vec![Rgb::new(255, 0, 0), Rgb::new(0, 0, 255)],
        };
        let p = set_effect(1, &st);
        assert_eq!(p[1], 5 + 6);
        assert_eq!(p[7], 1); // effect
        assert_eq!(p[10], 2); // colour count
        assert_eq!(&p[11..14], &[255, 0, 0]);
        assert_eq!(&p[14..17], &[0, 0, 255]);
    }

    #[test]
    fn colors_are_dropped_for_effects_that_ignore_them() {
        let st = ZoneState {
            effect: 3, // Neon
            colors: vec![Rgb::new(1, 2, 3)],
            ..ZoneState::default()
        };
        assert_eq!(st.normalized().colors.len(), 0);
    }
}
