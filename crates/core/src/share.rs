//! A session sent to a friend: as a file, or through a short link that the
//! server keeps for a few days. The sender's device key signs it, so the
//! friend can see that two sessions come from the same rider.
//!
//! The signature covers the session JSON text exactly as sent
//! (`session_json`), so a newer or older Kneedown that reads the session
//! differently still checks the same bytes.

use serde::{Deserialize, Serialize};

use crate::{
    profile::{DeviceKey, fingerprint, verify},
    trackday::StoredSession,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedSession {
    /// Always `kneedown-share`.
    pub format: String,
    pub version: u32,
    /// The rider's nickname and bike, as they set them.
    #[serde(default)]
    pub rider: String,
    #[serde(default)]
    pub bike: String,
    pub session_json: String,
    /// Device public key (hex) and signature of `session_json`.
    #[serde(default)]
    pub public_key: Option<String>,
    #[serde(default)]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareError {
    NotAShare,
    TooNew(u32),
    /// Signed, but the signature does not match: changed on the way.
    BadSignature,
}

impl SharedSession {
    pub const FORMAT: &'static str = "kneedown-share";
    pub const VERSION: u32 = 1;

    pub fn new(session: &StoredSession, rider: &str, bike: &str, key: Option<&DeviceKey>) -> Self {
        let session_json = serde_json::to_string(session).unwrap_or_default();
        Self {
            format: Self::FORMAT.into(),
            version: Self::VERSION,
            rider: rider.into(),
            bike: bike.into(),
            public_key: key.map(DeviceKey::public_hex),
            signature: key.map(|k| k.sign(session_json.as_bytes())),
            session_json,
        }
    }

    /// Reads a shared session and checks its signature, if it has one.
    pub fn parse(text: &str) -> Result<(Self, StoredSession), ShareError> {
        let s: Self = serde_json::from_str(text).map_err(|_| ShareError::NotAShare)?;
        if s.format != Self::FORMAT {
            return Err(ShareError::NotAShare);
        }
        if s.version > Self::VERSION {
            return Err(ShareError::TooNew(s.version));
        }
        if let (Some(pk), Some(sig)) = (&s.public_key, &s.signature)
            && !verify(pk, s.session_json.as_bytes(), sig)
        {
            return Err(ShareError::BadSignature);
        }
        let session = serde_json::from_str(&s.session_json).map_err(|_| ShareError::NotAShare)?;
        Ok((s, session))
    }

    /// `3F9A-07C2-B1E4` when signed: the same rider shows the same code.
    pub fn fingerprint(&self) -> Option<String> {
        self.signature.as_ref()?;
        self.public_key.as_deref().map(fingerprint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> StoredSession {
        serde_json::from_str(include_str!(
            "../../../examples/import/trackday/kneedown-session.json"
        ))
        .unwrap()
    }

    #[test]
    fn signed_share_round_trip_and_tamper() {
        let key = DeviceKey::from_seed([7; 32]);
        let text = serde_json::to_string(&SharedSession::new(&session(), "Zoé", "R6", Some(&key)))
            .unwrap();
        let (s, back) = SharedSession::parse(&text).unwrap();
        assert_eq!(back, session());
        assert_eq!(s.fingerprint().unwrap().len(), 14);
        // one lap time changed on the way
        let bad = text.replacen("lap_time_ms\\\":1", "lap_time_ms\\\":2", 1);
        assert_ne!(bad, text);
        assert_eq!(
            SharedSession::parse(&bad).unwrap_err(),
            ShareError::BadSignature
        );
        // unsigned is fine, with no fingerprint
        let plain =
            serde_json::to_string(&SharedSession::new(&session(), "Zoé", "", None)).unwrap();
        assert_eq!(SharedSession::parse(&plain).unwrap().0.fingerprint(), None);
        assert_eq!(
            SharedSession::parse("{}").unwrap_err(),
            ShareError::NotAShare
        );
    }
}
