//! The rider's local profile and device key, and the backup file of the
//! whole logbook. No account: the profile lives in the browser, and the key
//! made on the device will later sign sessions, so a lap can be traced back
//! to the same rider without a password.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::trackday::StoredSession;

/// What the rider tells about themself, kept on the device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RiderProfile {
    /// Nickname shown on pit boards and reports.
    #[serde(default)]
    pub name: String,
    /// Bike, free text ("Yamaha R6 2019").
    #[serde(default)]
    pub bike: String,
    /// Race number, if the rider has one.
    #[serde(default)]
    pub number: Option<u32>,
    /// Device public key (Ed25519, hex).
    #[serde(default)]
    pub public_key: String,
    /// Day the profile was made, `YYYY-MM-DD`.
    #[serde(default)]
    pub created: Option<String>,
}

// ------------------------------------------------------------------ device key

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.trim();
    if s.len() != 2 * N || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (k, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * k..2 * k + 2], 16).ok()?;
    }
    Some(out)
}

/// The device key, made from 32 random bytes given by the platform.
#[derive(Clone)]
pub struct DeviceKey(SigningKey);

impl DeviceKey {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self(SigningKey::from_bytes(&seed))
    }

    /// Reads a seed saved with [`DeviceKey::seed_hex`].
    pub fn from_seed_hex(s: &str) -> Option<Self> {
        unhex::<32>(s).map(Self::from_seed)
    }

    /// The secret seed, to keep on the device and in the backup file.
    pub fn seed_hex(&self) -> String {
        hex(&self.0.to_bytes())
    }

    pub fn public_hex(&self) -> String {
        hex(self.0.verifying_key().as_bytes())
    }

    pub fn sign(&self, msg: &[u8]) -> String {
        hex(&self.0.sign(msg).to_bytes())
    }
}

/// Checks a signature made by [`DeviceKey::sign`].
pub fn verify(public_hex: &str, msg: &[u8], sig_hex: &str) -> bool {
    let (Some(pk), Some(sig)) = (unhex::<32>(public_hex), unhex::<64>(sig_hex)) else {
        return false;
    };
    let Ok(pk) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    pk.verify(msg, &Signature::from_bytes(&sig)).is_ok()
}

/// Short form of a public key for people to compare: `3F9A-07C2-B1E4`.
pub fn fingerprint(public_hex: &str) -> String {
    let h: String = public_hex
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(12)
        .collect::<String>()
        .to_uppercase();
    h.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

// ------------------------------------------------------------------ backup

/// The whole logbook in one file: profile, device key and sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Backup {
    /// Always `kneedown-backup`, to tell it from a session export.
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub exported_at: Option<String>,
    #[serde(default)]
    pub profile: Option<RiderProfile>,
    /// Device key seed (hex). Whoever holds the file can sign as the rider.
    #[serde(default)]
    pub key_seed: Option<String>,
    #[serde(default)]
    pub sessions: Vec<StoredSession>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BackupError {
    /// Not JSON, or JSON of another shape.
    NotABackup,
    /// Made by a newer Kneedown.
    TooNew(u32),
    /// The key does not match the profile's public key.
    KeyMismatch,
}

impl Backup {
    pub const FORMAT: &'static str = "kneedown-backup";
    pub const VERSION: u32 = 1;

    pub fn new(
        exported_at: Option<String>,
        profile: Option<RiderProfile>,
        key: Option<&DeviceKey>,
        sessions: Vec<StoredSession>,
    ) -> Self {
        Self {
            format: Self::FORMAT.into(),
            version: Self::VERSION,
            exported_at,
            profile,
            key_seed: key.map(DeviceKey::seed_hex),
            sessions,
        }
    }

    /// Reads a backup, or the session exports of earlier versions (one
    /// session, or a list), which carry no profile.
    pub fn parse(text: &str) -> Result<Self, BackupError> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|_| BackupError::NotABackup)?;
        if v.get("format").and_then(|f| f.as_str()) == Some(Self::FORMAT) {
            let b: Backup = serde_json::from_value(v).map_err(|_| BackupError::NotABackup)?;
            if b.version > Self::VERSION {
                return Err(BackupError::TooNew(b.version));
            }
            if let (Some(seed), Some(p)) = (&b.key_seed, &b.profile) {
                let key = DeviceKey::from_seed_hex(seed).ok_or(BackupError::KeyMismatch)?;
                if !p.public_key.is_empty() && key.public_hex() != p.public_key {
                    return Err(BackupError::KeyMismatch);
                }
            }
            return Ok(b);
        }
        let sessions = if v.is_array() {
            serde_json::from_value::<Vec<StoredSession>>(v)
        } else {
            serde_json::from_value::<StoredSession>(v).map(|s| vec![s])
        }
        .map_err(|_| BackupError::NotABackup)?;
        Ok(Self::new(None, None, None, sessions))
    }

    pub fn key(&self) -> Option<DeviceKey> {
        self.key_seed.as_deref().and_then(DeviceKey::from_seed_hex)
    }
}

/// Adds the sessions this device does not have yet (same id = same
/// session). Returns how many were added; the device's own copies win.
pub fn merge_sessions(mine: &mut Vec<StoredSession>, incoming: Vec<StoredSession>) -> usize {
    let mut added = 0;
    for s in incoming {
        if !mine.iter().any(|m| m.id == s.id) {
            mine.push(s);
            added += 1;
        }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str) -> StoredSession {
        StoredSession {
            version: StoredSession::VERSION,
            id: id.into(),
            circuit: "Étang".into(),
            rider: "Zoé".into(),
            date: Some("2026-12-14".into()),
            source: "GPX".into(),
            laps: vec![],
            layout: vec![],
            splits: None,
            finish: None,
            length_m: None,
            notes: String::new(),
            logbook: None,
            utc_hours: None,
        }
    }

    #[test]
    fn device_key_signs_and_round_trips() {
        let key = DeviceKey::from_seed([7; 32]);
        let again = DeviceKey::from_seed_hex(&key.seed_hex()).unwrap();
        assert_eq!(key.public_hex(), again.public_hex());
        let sig = key.sign(b"lap 1'45.120");
        assert!(verify(&key.public_hex(), b"lap 1'45.120", &sig));
        assert!(!verify(&key.public_hex(), b"lap 1'44.120", &sig));
        assert!(!verify(
            &DeviceKey::from_seed([8; 32]).public_hex(),
            b"lap 1'45.120",
            &sig
        ));
        assert!(!verify("zz", b"x", &sig));
        assert_eq!(fingerprint("3f9a07c2b1e4ffff"), "3F9A-07C2-B1E4");
    }

    #[test]
    fn backup_round_trips_and_reads_old_exports() {
        let key = DeviceKey::from_seed([1; 32]);
        let profile = RiderProfile {
            name: "Zoé".into(),
            bike: "R6".into(),
            number: Some(46),
            public_key: key.public_hex(),
            created: None,
        };
        let b = Backup::new(
            Some("2026-12-14".into()),
            Some(profile),
            Some(&key),
            vec![session("a")],
        );
        let back = Backup::parse(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(back, b);
        assert_eq!(back.key().unwrap().public_hex(), key.public_hex());

        // older exports: one session or a list
        let one = Backup::parse(&serde_json::to_string(&session("x")).unwrap()).unwrap();
        assert_eq!(one.sessions.len(), 1);
        assert!(one.profile.is_none() && one.key_seed.is_none());
        let list = serde_json::to_string(&vec![session("x"), session("y")]).unwrap();
        assert_eq!(Backup::parse(&list).unwrap().sessions.len(), 2);

        assert_eq!(Backup::parse("not json"), Err(BackupError::NotABackup));
        let mut newer = b.clone();
        newer.version = 99;
        assert_eq!(
            Backup::parse(&serde_json::to_string(&newer).unwrap()),
            Err(BackupError::TooNew(99))
        );
        let mut forged = b;
        forged.key_seed = Some(DeviceKey::from_seed([2; 32]).seed_hex());
        assert_eq!(
            Backup::parse(&serde_json::to_string(&forged).unwrap()),
            Err(BackupError::KeyMismatch)
        );
    }

    #[test]
    fn merge_keeps_the_device_copy_and_adds_the_rest() {
        let mut mine = vec![session("a")];
        mine[0].notes = "mine".into();
        let mut theirs = session("a");
        theirs.notes = "theirs".into();
        let added = merge_sessions(&mut mine, vec![theirs, session("b")]);
        assert_eq!(added, 1);
        assert_eq!(mine.len(), 2);
        assert_eq!(mine[0].notes, "mine");
    }
}
