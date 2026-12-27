#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions; each test file uses a different subset"
)]

use std::sync::Arc;

use hp_crypto::Key;
use hp_crypto::envelope::{DataKey, Envelope};
use hp_crypto::password::Effort;
use hp_domain::ProfileId;
use hp_domain::identity::{
    Geo, Geolocation, Identity, IdentitySeed, Machine, Os, OsFamily, WebRtc,
};
use hp_domain::profile::ProfileCard;
use hp_store::{Store, Unlocked, Written};
use serde_json::Value;

pub const WRITTEN: Written = Written {
    generation: 1,
    archive_bytes: 300,
    open_bytes: 200,
};

pub fn identity(time_zone: &str) -> Identity {
    Identity {
        seed: IdentitySeed::random(),
        data_version: "test".to_owned(),
        created_at: 1,
        os: Os {
            family: OsFamily::Windows,
            version: "11".to_owned(),
        },
        screen: None,
        geo: Some(Geo {
            languages: vec!["de-DE".to_owned()],
            time_zone: time_zone.to_owned(),
            geolocation: Geolocation::Blocked,
        }),
        has_own_place: false,
        webrtc: WebRtc::default(),
        machine: Machine::Camoucat {
            cores: 8,
            fonts: vec!["Arial".to_owned()],
        },
        device: None,
        user_agent: None,
        noise: false,
    }
}

/// One profile with a fingerprint from this time zone.
pub async fn create_one(store: &Store, new: Value, time_zone: &str) -> ProfileCard {
    let new = serde_json::from_value(new).unwrap();
    let version = "159.0".to_owned().try_into().unwrap();
    let profiles = store.profiles();
    let made = profiles.create(new, version, vec![identity(time_zone)]);
    made.await.unwrap().remove(0)
}

/// A key wrapped in a password, which is a key here too: making one of words takes a second.
pub fn new_key() -> (Envelope, Arc<Unlocked>, Arc<Key>) {
    let (key, password) = (DataKey::random().unwrap(), Arc::new(Key::random().unwrap()));
    let effort = Effort {
        memory_kib: 64,
        passes: 1,
        lanes: 1,
        salt: [7; 16],
    };
    let envelope = Envelope::new(effort, &password, &key).unwrap();
    let key = Unlocked::new(key, Some(Arc::clone(&password))).unwrap();
    (envelope, Arc::new(key), password)
}

pub async fn seal(store: &Store, id: ProfileId) -> Arc<Key> {
    let (envelope, key, password) = new_key();
    let sealed = store.seals().give_key(id, envelope, key, WRITTEN).await;
    sealed.unwrap();
    password
}
