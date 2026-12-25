use super::Persisted;
use serde::{Deserialize, Serialize};

/// A device the user marked as trusted. The fingerprint is its identity; the
/// address is only the last place it was seen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    pub fingerprint: String,
    pub alias: String,
    /// Keeps a user-chosen alias from being replaced by the device's own.
    pub custom_alias: bool,
    pub ip: String,
    pub port: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorites {
    pub devices: Vec<Favorite>,
}

impl Favorites {
    pub fn get(&self, fingerprint: &str) -> Option<&Favorite> {
        self.devices.iter().find(|d| d.fingerprint == fingerprint)
    }

    /// Adds a favorite, or replaces the one with the same fingerprint.
    pub fn upsert(&mut self, favorite: Favorite) {
        match self
            .devices
            .iter_mut()
            .find(|d| d.fingerprint == favorite.fingerprint)
        {
            Some(existing) => *existing = favorite,
            None => self.devices.push(favorite),
        }
    }

    pub fn remove(&mut self, fingerprint: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|d| d.fingerprint != fingerprint);
        self.devices.len() != before
    }
}

impl Persisted for Favorites {
    const FILE_NAME: &'static str = "favorites.json";
}
