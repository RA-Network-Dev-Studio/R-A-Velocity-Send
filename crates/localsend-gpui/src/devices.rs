//! The list of possible recipients: devices seen now, and favorites not seen.

use crate::i18n::{Lang, tr};
use localsend_core::engine::{Device, Snapshot};
use localsend_core::model::discovery::DeviceType;
use localsend_core::storage::Favorite;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub fingerprint: String,
    pub alias: String,
    pub device_type: Option<DeviceType>,
    pub device_model: Option<String>,
    pub host: String,
    pub port: u16,
    pub online: bool,
    pub favorite: bool,
}

impl Recipient {
    pub fn badge(&self, lang: Lang) -> &'static str {
        let key = match self.device_type {
            Some(DeviceType::Desktop) => "app.badge.desktop",
            Some(DeviceType::Mobile) => "app.badge.mobile",
            Some(DeviceType::Web) => "app.badge.web",
            Some(DeviceType::Headless) => "app.badge.headless",
            Some(DeviceType::Server) => "app.badge.server",
            None => "general.unknown",
        };
        tr(lang, key)
    }

    /// What to store when this one is marked as a favorite.
    pub fn to_favorite(&self) -> Favorite {
        Favorite {
            fingerprint: self.fingerprint.clone(),
            alias: self.alias.clone(),
            custom_alias: false,
            ip: self.host.clone(),
            port: self.port,
        }
    }
}

/// Favorites first, then the ones online, then by name.
pub fn recipients(snapshot: &Snapshot) -> Vec<Recipient> {
    merge(&snapshot.devices, &snapshot.favorites.devices)
}

fn merge(devices: &[Device], favorites: &[Favorite]) -> Vec<Recipient> {
    let seen = devices.iter().map(|d| {
        let favorite = favorites.iter().find(|f| f.fingerprint == d.fingerprint);
        Recipient {
            fingerprint: d.fingerprint.clone(),
            alias: favorite
                .filter(|f| f.custom_alias)
                .map_or(&d.alias, |f| &f.alias)
                .clone(),
            device_type: d.device_type.clone(),
            device_model: d.device_model.clone(),
            host: d.host.clone(),
            port: d.port,
            online: true,
            favorite: favorite.is_some(),
        }
    });
    let unseen = favorites
        .iter()
        .filter(|f| devices.iter().all(|d| d.fingerprint != f.fingerprint))
        .map(|f| Recipient {
            fingerprint: f.fingerprint.clone(),
            alias: f.alias.clone(),
            device_type: None,
            device_model: None,
            host: f.ip.clone(),
            port: f.port,
            online: false,
            favorite: true,
        });
    let mut all: Vec<_> = seen.chain(unseen).collect();
    all.sort_by_cached_key(|r| {
        (
            !r.favorite,
            !r.online,
            r.alias.to_lowercase(),
            r.fingerprint.clone(),
        )
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use localsend_core::model::discovery::ProtocolType;

    #[test]
    fn favorites_come_first_and_stay_listed_when_offline() {
        let device = |id: &str, alias: &str| Device {
            fingerprint: id.into(),
            alias: alias.into(),
            version: "2.1".into(),
            device_model: None,
            device_type: Some(DeviceType::Mobile),
            host: "10.0.0.1".into(),
            port: 1,
            protocol: ProtocolType::Https,
            favorite: false,
        };
        let favorite = |id: &str, alias: &str| Favorite {
            fingerprint: id.into(),
            alias: alias.into(),
            custom_alias: false,
            ip: "10.0.0.9".into(),
            port: 2,
        };
        let list = merge(
            &[device("a", "alpha"), device("z", "Zulu")],
            &[favorite("z", "old"), favorite("o", "Offline")],
        );
        let names: Vec<_> = list.iter().map(|r| (r.alias.as_str(), r.online)).collect();
        assert_eq!(names, [("Zulu", true), ("Offline", false), ("alpha", true)]);
    }
}
