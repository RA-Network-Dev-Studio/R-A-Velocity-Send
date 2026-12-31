//! User settings. Names and defaults follow the Flutter app.

use crate::model::discovery::DeviceType;
use crate::storage::Persisted;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

pub const DEFAULT_PORT: u16 = 53317;
pub const DEFAULT_MULTICAST_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
pub const DEFAULT_DISCOVERY_TIMEOUT_MS: u64 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickSave {
    Off,
    On,
    /// Accept automatically from favorites only.
    #[default]
    Favorites,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendMode {
    #[default]
    Single,
    Multiple,
    /// Receivers download from a link served by this device.
    Link,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    System,
    LocalSend,
    Oled,
    Yaru,
    /// Uses `Settings::custom_color`.
    Custom,
}

/// What this device says it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    #[default]
    Desktop,
    Laptop,
    Server,
    Headless,
}

impl DeviceKind {
    /// The protocol's device type. It has no laptop, so that is a desktop.
    pub fn wire(self) -> DeviceType {
        match self {
            Self::Desktop | Self::Laptop => DeviceType::Desktop,
            Self::Server => DeviceType::Server,
            Self::Headless => DeviceType::Headless,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("the device name must not be empty")]
    EmptyAlias,
    #[error("the port must not be 0")]
    ZeroPort,
    #[error("{0} is not a multicast address")]
    NotMulticast(Ipv4Addr),
    #[error("the discovery timeout must not be 0")]
    ZeroTimeout,
    #[error("the custom color must be 0xRRGGBB")]
    InvalidColor,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub alias: String,
    pub device_model: Option<String>,
    #[serde(default)]
    pub device_type: DeviceKind,
    pub port: u16,
    pub https: bool,
    pub multicast_group: Ipv4Addr,
    /// Optional IPv6 discovery group (a LocalSend extension).
    pub multicast_group_v6: Option<Ipv6Addr>,
    pub network_whitelist: Option<Vec<String>>,
    pub network_blacklist: Option<Vec<String>>,
    pub discovery_timeout_ms: u64,

    /// `None` means the system download directory.
    pub destination: Option<PathBuf>,
    pub save_to_history: bool,
    pub mask_ip_addresses: bool,
    pub reduce_motion: Option<bool>,
    pub last_new_year: Option<i16>,
    pub quick_save: QuickSave,
    pub receive_pin: Option<String>,
    pub auto_finish: bool,
    pub send_mode: SendMode,
    pub create_checksums: bool,
    pub verify_checksums: bool,
    pub share_via_link_auto_accept: bool,
    pub receive_via_link_auto_accept: bool,

    pub theme: ThemeMode,
    pub color_mode: ColorMode,
    pub custom_color: u32,
    pub locale: Option<String>,
    pub enable_animations: bool,
    pub minimize_to_tray: bool,
    pub always_on_top: bool,
    pub save_window_placement: bool,
    pub window: Option<WindowPlacement>,
    pub advanced_settings: bool,
    /// Windows: the "Send with…" entry in Explorer's right-click menu.
    #[serde(default = "default_true")]
    pub explorer_context_menu: bool,
    /// Received files take the sender's modification and access times.
    /// Off by default, so that they carry their arrival time.
    #[serde(default)]
    pub preserve_timestamps: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            alias: random_alias(),
            device_model: Some(os_name().to_string()),
            device_type: DeviceKind::default(),
            port: DEFAULT_PORT,
            https: true,
            multicast_group: DEFAULT_MULTICAST_GROUP,
            multicast_group_v6: None,
            network_whitelist: None,
            network_blacklist: None,
            discovery_timeout_ms: DEFAULT_DISCOVERY_TIMEOUT_MS,
            destination: None,
            save_to_history: true,
            mask_ip_addresses: true,
            reduce_motion: None,
            last_new_year: None,
            quick_save: QuickSave::default(),
            receive_pin: None,
            auto_finish: false,
            send_mode: SendMode::default(),
            create_checksums: false,
            verify_checksums: true,
            share_via_link_auto_accept: false,
            receive_via_link_auto_accept: false,
            theme: ThemeMode::default(),
            color_mode: ColorMode::default(),
            custom_color: 0x009688,
            locale: None,
            enable_animations: true,
            minimize_to_tray: false,
            always_on_top: false,
            save_window_placement: true,
            window: None,
            advanced_settings: false,
            explorer_context_menu: true,
            preserve_timestamps: false,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.alias.trim().is_empty() {
            return Err(SettingsError::EmptyAlias);
        }
        if self.port == 0 {
            return Err(SettingsError::ZeroPort);
        }
        if !self.multicast_group.is_multicast() {
            return Err(SettingsError::NotMulticast(self.multicast_group));
        }
        if self.discovery_timeout_ms == 0 {
            return Err(SettingsError::ZeroTimeout);
        }
        if self.custom_color > 0xFF_FFFF {
            return Err(SettingsError::InvalidColor);
        }
        Ok(())
    }
}

impl Persisted for Settings {
    const FILE_NAME: &'static str = "settings.json";
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    }
}

const ADJECTIVES: &[&str] = &[
    "Adorable",
    "Beautiful",
    "Big",
    "Bright",
    "Clean",
    "Clever",
    "Cool",
    "Cute",
    "Cunning",
    "Determined",
    "Energetic",
    "Efficient",
    "Fantastic",
    "Fast",
    "Fine",
    "Fresh",
    "Good",
    "Gorgeous",
    "Great",
    "Handsome",
    "Hot",
    "Kind",
    "Lovely",
    "Mystic",
    "Neat",
    "Nice",
    "Patient",
    "Pretty",
    "Powerful",
    "Rich",
    "Secret",
    "Smart",
    "Solid",
    "Special",
    "Strategic",
    "Strong",
    "Tidy",
    "Wise",
];

const FRUITS: &[&str] = &[
    "Apple",
    "Avocado",
    "Banana",
    "Blackberry",
    "Blueberry",
    "Broccoli",
    "Carrot",
    "Cherry",
    "Coconut",
    "Grape",
    "Lemon",
    "Lettuce",
    "Mango",
    "Melon",
    "Mushroom",
    "Onion",
    "Orange",
    "Papaya",
    "Peach",
    "Pear",
    "Pineapple",
    "Potato",
    "Pumpkin",
    "Raspberry",
    "Strawberry",
    "Tomato",
];

/// An "Adjective Fruit" device name, as the Flutter app generates it.
pub fn random_alias() -> String {
    let [a, b, ..] = *uuid::Uuid::new_v4().as_bytes();
    format!(
        "{} {}",
        ADJECTIVES[usize::from(a) % ADJECTIVES.len()],
        FRUITS[usize::from(b) % FRUITS.len()]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert_eq!(Settings::default().validate(), Ok(()));
    }

    #[test]
    fn missing_fields_take_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"alias":"A"}"#).unwrap();
        assert_eq!(settings.alias, "A");
        assert_eq!(settings.port, DEFAULT_PORT);
        assert_eq!(settings.quick_save, QuickSave::Favorites);
        assert!(settings.explorer_context_menu);
    }

    #[test]
    fn device_kind_loads_and_maps_to_the_protocol() {
        let old: Settings = serde_json::from_str(r#"{"alias":"A"}"#).unwrap();
        assert_eq!(old.device_type, DeviceKind::Desktop);
        let new: Settings = serde_json::from_str(r#"{"device_type":"laptop"}"#).unwrap();
        assert_eq!(new.device_type, DeviceKind::Laptop);
        assert_eq!(new.device_type.wire(), DeviceType::Desktop);
        assert_eq!(DeviceKind::Server.wire(), DeviceType::Server);
        assert_eq!(DeviceKind::Headless.wire(), DeviceType::Headless);
    }

    #[test]
    fn unicast_group_is_rejected() {
        let settings = Settings {
            multicast_group: Ipv4Addr::new(192, 168, 1, 1),
            ..Settings::default()
        };
        assert!(matches!(
            settings.validate(),
            Err(SettingsError::NotMulticast(_))
        ));
    }
}

#[test]
fn privacy_migration() {
    assert!(Settings::default().mask_ip_addresses);
    let mut old: Settings =
        serde_json::from_str(r#"{"alias":"Work","save_to_history":false}"#).unwrap();
    assert!(old.mask_ip_addresses && !old.save_to_history);
    old.mask_ip_addresses = false;
    let restored: Settings = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
    assert!(!restored.mask_ip_addresses && !restored.save_to_history);
    assert_eq!(restored.alias, "Work");
}
