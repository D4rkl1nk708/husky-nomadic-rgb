//! Profiles and settings, stored under `%APPDATA%\nomadic-rgb`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::protocol::{Rgb, ZoneState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// Keyed by zone id as text so the JSON stays readable (`"1"`, `"4"`).
    pub zones: BTreeMap<String, ZoneState>,
}

impl Profile {
    pub fn factory_default() -> Self {
        let mut zones = BTreeMap::new();
        zones.insert(
            "1".to_string(),
            ZoneState {
                effect: 5, // Onda
                flag: 0,
                speed: 2, // never 0: 0 freezes the animation
                brightness: 120,
                colors: Vec::new(),
            },
        );
        zones.insert(
            "4".to_string(),
            ZoneState {
                effect: 2, // Respiração
                flag: 0,
                speed: 2,
                brightness: 70,
                colors: vec![Rgb::new(255, 255, 255)],
            },
        );
        Self {
            name: "Padrão".to_string(),
            zones,
        }
    }

    #[cfg(test)]
    pub fn zone(&self, zone: u8) -> Option<&ZoneState> {
        self.zones.get(&zone.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleRule {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 0 = Sunday … 6 = Saturday.
    #[serde(default = "all_days")]
    pub days: Vec<u8>,
    pub start: String,
    pub end: String,
    pub profile: String,
}

fn default_true() -> bool {
    true
}

fn all_days() -> Vec<u8> {
    (0..=6).collect()
}

impl ScheduleRule {
    pub fn minutes_start(&self) -> Option<u16> {
        parse_clock(&self.start)
    }

    pub fn minutes_end(&self) -> Option<u16> {
        parse_clock(&self.end)
    }

    /// True when `now` (local time) falls inside this rule's window.
    pub fn matches(&self, now: chrono_like::LocalTime) -> bool {
        if !self.enabled || !self.days.contains(&now.weekday) {
            return false;
        }
        let (Some(start), Some(end)) = (self.minutes_start(), self.minutes_end()) else {
            return false;
        };
        let minutes = now.minutes_from_midnight;
        if start <= end {
            minutes >= start && minutes < end
        } else {
            // window that wraps past midnight
            minutes >= start || minutes < end
        }
    }
}

fn parse_clock(text: &str) -> Option<u16> {
    let (h, m) = text.trim().split_once(':')?;
    let hours: u16 = h.parse().ok()?;
    let minutes: u16 = m.parse().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(hours * 60 + minutes)
}

/// Minimal local-time helper (avoids pulling a date crate for one use).
pub mod chrono_like {
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Debug, Clone, Copy)]
    pub struct LocalTime {
        /// 0 = Sunday … 6 = Saturday
        pub weekday: u8,
        pub minutes_from_midnight: u16,
    }

    #[repr(C)]
    struct SystemTimeFields {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    extern "system" {
        fn GetLocalTime(out: *mut SystemTimeFields);
    }

    pub fn now() -> LocalTime {
        let mut t = SystemTimeFields {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut t) };
        LocalTime {
            weekday: (t.day_of_week % 7) as u8,
            minutes_from_midnight: t.hour * 60 + t.minute,
        }
    }

    #[allow(dead_code)]
    pub fn unix_seconds() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_profile_name")]
    pub active_profile: String,
    #[serde(default = "default_true")]
    pub apply_on_connect: bool,
    #[serde(default)]
    pub schedule: Vec<ScheduleRule>,
}

fn default_profile_name() -> String {
    "Padrão".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active_profile: default_profile_name(),
            apply_on_connect: true,
            schedule: Vec::new(),
        }
    }
}

pub struct Store {
    pub profiles: Vec<Profile>,
    pub settings: Settings,
    dir: PathBuf,
}

impl Store {
    pub fn load() -> Self {
        let dir = data_dir();
        let _ = fs::create_dir_all(&dir);

        let mut profiles: Vec<Profile> = read_json(&dir.join("profiles.json")).unwrap_or_default();
        if profiles.is_empty() {
            profiles.push(Profile::factory_default());
        }
        let settings: Settings = read_json(&dir.join("settings.json")).unwrap_or_default();
        let settings = if profiles.iter().any(|p| p.name == settings.active_profile) {
            settings
        } else {
            Settings {
                active_profile: profiles[0].name.clone(),
                ..settings
            }
        };

        Self {
            profiles,
            settings,
            dir,
        }
    }

    pub fn data_dir(&self) -> &PathBuf {
        &self.dir
    }

    /// Caminho para exibir na interface: nunca o perfil do usuário.
    pub fn data_dir_display(&self) -> String {
        "%APPDATA%\nomadic-rgb".to_string()
    }

    pub fn profile_names(&self) -> Vec<String> {
        self.profiles.iter().map(|p| p.name.clone()).collect()
    }

    pub fn find(&self, name: &str) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn upsert(&mut self, profile: Profile) {
        match self.profiles.iter_mut().find(|p| p.name == profile.name) {
            Some(existing) => *existing = profile,
            None => self.profiles.push(profile),
        }
    }

    pub fn delete(&mut self, name: &str) -> bool {
        if self.profiles.len() <= 1 {
            return false;
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| !p.name.eq_ignore_ascii_case(name));
        let removed = self.profiles.len() != before;
        if removed && self.settings.active_profile.eq_ignore_ascii_case(name) {
            self.settings.active_profile = self.profiles[0].name.clone();
        }
        removed
    }

    pub fn save_profiles(&self) {
        let _ = write_json(&self.dir.join("profiles.json"), &self.profiles);
    }

    pub fn save_settings(&self) {
        let _ = write_json(&self.dir.join("settings.json"), &self.settings);
    }

    /// First enabled rule whose window contains `now`, if any.
    pub fn rule_for_now(&self) -> Option<&ScheduleRule> {
        let now = chrono_like::now();
        self.settings.schedule.iter().find(|rule| rule.matches(now))
    }
}

fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("nomadic-rgb")
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &PathBuf) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json<T: Serialize>(path: &PathBuf, value: &T) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
    fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Rgb;

    #[test]
    fn factory_profile_uses_a_valid_speed() {
        let profile = Profile::factory_default();
        assert_eq!(profile.zone(1).unwrap().speed, 2);
        assert_ne!(profile.zone(1).unwrap().brightness, 0);
        assert_eq!(
            profile.zone(4).unwrap().colors,
            vec![Rgb::new(255, 255, 255)]
        );
    }

    #[test]
    fn schedule_windows_wrap_midnight() {
        let rule = ScheduleRule {
            name: "Noite".into(),
            enabled: true,
            days: vec![1],
            start: "22:00".into(),
            end: "06:00".into(),
            profile: "Padrão".into(),
        };
        let late = chrono_like::LocalTime {
            weekday: 1,
            minutes_from_midnight: 23 * 60,
        };
        let early = chrono_like::LocalTime {
            weekday: 1,
            minutes_from_midnight: 5 * 60,
        };
        let noon = chrono_like::LocalTime {
            weekday: 1,
            minutes_from_midnight: 12 * 60,
        };
        assert!(rule.matches(late));
        assert!(rule.matches(early));
        assert!(!rule.matches(noon));
    }

    #[test]
    fn clock_parsing_rejects_garbage() {
        assert_eq!(parse_clock("08:30"), Some(510));
        assert_eq!(parse_clock("24:00"), None);
        assert_eq!(parse_clock("abacaxi"), None);
    }
}
