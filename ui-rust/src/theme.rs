use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        ThemeMode::System
    }
}

impl ThemeMode {
    pub fn wire(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "system" => Some(ThemeMode::System),
            "light" => Some(ThemeMode::Light),
            "dark" => Some(ThemeMode::Dark),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceEffect {
    Off,
    Translucent,
}

impl Default for SurfaceEffect {
    fn default() -> Self {
        SurfaceEffect::Off
    }
}

impl SurfaceEffect {
    pub fn wire(self) -> &'static str {
        match self {
            SurfaceEffect::Off => "opaque",
            SurfaceEffect::Translucent => "translucent",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" | "opaque" => Some(SurfaceEffect::Off),
            "translucent" => Some(SurfaceEffect::Translucent),
            _ => None,
        }
    }
}
