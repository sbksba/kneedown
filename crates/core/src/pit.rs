//! Sharing a live track-day session with friends in the pits. The rider's
//! phone sends a [`PitUpdate`] about once a second to a short-lived room on
//! the server; friends with the link follow it. Nothing is stored.

use serde::{Deserialize, Serialize};

use crate::{Lap, trackday::StoredSession, trackday_live::LiveStatus};

/// How long a room lives without updates, and at most.
pub const PIT_IDLE_S: u64 = 30 * 60;
pub const PIT_MAX_AGE_S: u64 = 12 * 60 * 60;
/// How long an ended room stays readable, so the pits can save the session.
pub const PIT_ENDED_KEEP_S: u64 = 30 * 60;

/// One update from the rider's phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PitUpdate {
    pub rider: String,
    pub circuit: String,
    pub status: LiveStatus,
    /// Laps completed so far.
    #[serde(default)]
    pub laps: Vec<Lap>,
    /// Circuit drawn from the reference lap `(lon, lat)`. Sent when it
    /// changes; the server keeps the last one for viewers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Vec<(f64, f64)>>,
    /// Server time (ms since epoch) when the update arrived.
    #[serde(default)]
    pub received_ms: u64,
    /// The rider stopped sharing.
    #[serde(default)]
    pub ended: bool,
    /// With the last update, when the rider saved: the whole session, so
    /// the pits can keep it on their own device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<StoredSession>,
}

/// Answer to opening a room: viewers need `room`, the rider also `key`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PitRoom {
    pub room: String,
    pub key: String,
    pub idle_s: u64,
    pub max_age_s: u64,
}

/// A pit board: a screen in the pits (or at a track-day centre) that riders
/// join by scanning its QR code. Each rider shares into their own room.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub board: String,
    pub name: String,
    pub riders: Vec<BoardRider>,
}

/// One rider on a board, with the room their phone shares into.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardRider {
    pub room: String,
    pub name: String,
    #[serde(default)]
    pub number: Option<u32>,
}

/// Answer to opening a board: the screen keeps `key` to manage riders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardOpened {
    pub board: String,
    pub key: String,
}

/// A phone joining a board: the room it shares into, proven by its key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardJoin {
    pub room: String,
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub number: Option<u32>,
}
