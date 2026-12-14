//! The session logbook: what riders write on a scrap of paper between two
//! sessions. Tyres and pressures, suspension and gearing, how it felt. Kept
//! with the session, so a lap time can be read next to what produced it.

use serde::{Deserialize, Serialize};

use crate::trackday::StoredSession;

/// Tyres for the session. Pressures in bar.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TyreLog {
    /// Name of the tyre set, as the rider calls it ("SC1 #2"). Sessions with
    /// the same name count as the same set.
    pub set: String,
    pub front_cold_bar: Option<f32>,
    pub front_hot_bar: Option<f32>,
    pub rear_cold_bar: Option<f32>,
    pub rear_hot_bar: Option<f32>,
    /// Tyre warmers used, and their temperature.
    pub warmers: bool,
    pub warmer_c: Option<f32>,
    /// Sessions the rider expects from the set; a warning shows past it.
    pub life_sessions: Option<u32>,
}

/// Bike setup: clicks are counted out from fully closed, as most manuals do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub fork_preload: Option<f32>,
    pub fork_compression: Option<i32>,
    pub fork_rebound: Option<i32>,
    /// Fork tubes above the top clamp, mm.
    pub fork_height_mm: Option<f32>,
    pub shock_preload: Option<f32>,
    pub shock_compression: Option<i32>,
    pub shock_rebound: Option<i32>,
    /// Gearing, free text ("16/42").
    pub final_drive: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Logbook {
    pub tyres: TyreLog,
    pub setup: Setup,
    /// How it felt, 1 (bad) to 5 (great).
    pub feeling: Option<u8>,
    pub notes: String,
    /// Weather of the session, fetched for the circuit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<crate::weather::Weather>,
}

impl Logbook {
    pub fn is_empty(&self) -> bool {
        *self == Logbook::default()
    }
}

/// Case, spaces and punctuation ignored: "SC1 #2" = "sc1-2".
fn set_key(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Order of sessions in time: by date, then by their place in the list.
fn when(s: &StoredSession, k: usize) -> (String, usize) {
    (s.date.clone().unwrap_or_default(), k)
}

/// How many sessions the tyre set of `of` has done, `of` included, counting
/// the sessions up to it. `None` without a set name.
pub fn sessions_on_set(sessions: &[StoredSession], of: &StoredSession) -> Option<u32> {
    let key = set_key(&of.logbook.as_ref()?.tyres.set);
    if key.is_empty() {
        return None;
    }
    let pos = sessions
        .iter()
        .position(|s| s.id == of.id)
        .unwrap_or(sessions.len());
    let until = when(of, pos);
    let n = sessions
        .iter()
        .enumerate()
        .filter(|(k, s)| s.id != of.id && when(s, *k) < until)
        .filter(|(_, s)| {
            s.logbook
                .as_ref()
                .is_some_and(|l| set_key(&l.tyres.set) == key)
        })
        .count();
    Some(n as u32 + 1)
}

/// The logbook to start from for `of`: the latest earlier session with a
/// logbook, on the same circuit if there is one ("copy last time").
/// Pressures read hot are left out: they are measured again.
pub fn last_logbook(sessions: &[StoredSession], of: &StoredSession) -> Option<Logbook> {
    let pos = sessions
        .iter()
        .position(|s| s.id == of.id)
        .unwrap_or(sessions.len());
    let until = when(of, pos);
    let earlier: Vec<(usize, &StoredSession)> = sessions
        .iter()
        .enumerate()
        .filter(|(k, s)| {
            s.id != of.id
                && when(s, *k) < until
                && s.logbook.as_ref().is_some_and(|l| !l.is_empty())
        })
        .collect();
    let latest = |v: &[(usize, &StoredSession)]| {
        v.iter()
            .max_by_key(|(k, s)| when(s, *k))
            .and_then(|(_, s)| s.logbook.clone())
    };
    let same: Vec<_> = earlier
        .iter()
        .copied()
        .filter(|(_, s)| crate::bests::same_circuit(s, of))
        .collect();
    let mut l = latest(&same).or_else(|| latest(&earlier))?;
    l.tyres.front_hot_bar = None;
    l.tyres.rear_hot_bar = None;
    l.feeling = None;
    l.notes.clear();
    l.weather = None;
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, circuit: &str, date: &str, set: Option<&str>) -> StoredSession {
        StoredSession {
            version: StoredSession::VERSION,
            id: id.into(),
            circuit: circuit.into(),
            rider: "Zoé".into(),
            date: Some(date.into()),
            source: "test".into(),
            laps: vec![],
            layout: vec![],
            splits: None,
            finish: None,
            length_m: None,
            notes: String::new(),
            utc_hours: None,
            logbook: set.map(|s| Logbook {
                tyres: TyreLog {
                    set: s.into(),
                    front_cold_bar: Some(2.1),
                    front_hot_bar: Some(2.4),
                    ..Default::default()
                },
                notes: format!("{id} notes"),
                feeling: Some(4),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn counts_sessions_on_a_tyre_set_up_to_this_one() {
        let v = vec![
            session("a", "X", "2026-05-01", Some("SC1 #2")),
            session("b", "Y", "2026-05-02", Some("sc1-2")),
            session("c", "X", "2026-05-03", Some("SC0")),
            session("d", "X", "2026-05-04", Some("SC1 #2")),
            session("e", "X", "2026-05-05", None),
        ];
        assert_eq!(sessions_on_set(&v, &v[0]), Some(1));
        assert_eq!(sessions_on_set(&v, &v[3]), Some(3));
        assert_eq!(sessions_on_set(&v, &v[2]), Some(1));
        assert_eq!(sessions_on_set(&v, &v[4]), None);
    }

    #[test]
    fn copies_the_last_logbook_of_the_same_circuit_without_hot_pressures() {
        let v = vec![
            session("a", "Alès", "2026-05-01", Some("A")),
            session("b", "Lédenon", "2026-05-02", Some("B")),
            session("c", "Ales", "2026-05-03", None),
        ];
        let l = last_logbook(&v, &v[2]).unwrap();
        assert_eq!(l.tyres.set, "A");
        assert_eq!(l.tyres.front_cold_bar, Some(2.1));
        assert_eq!(l.tyres.front_hot_bar, None);
        assert!(l.notes.is_empty() && l.feeling.is_none());
        // another circuit: the latest of all
        let other = session("d", "Magny", "2026-05-04", None);
        assert_eq!(last_logbook(&v, &other).unwrap().tyres.set, "B");
        // nothing earlier
        assert!(last_logbook(&v, &v[0]).is_none());
    }

    #[test]
    fn old_sessions_without_logbook_still_read() {
        let s = session("a", "X", "2026-05-01", None);
        let mut j: serde_json::Value = serde_json::to_value(&s).unwrap();
        j.as_object_mut().unwrap().remove("logbook");
        let back: StoredSession = serde_json::from_value(j).unwrap();
        assert_eq!(back.logbook, None);
        let partial: Logbook = serde_json::from_str(r#"{"tyres":{"set":"X"}}"#).unwrap();
        assert_eq!(partial.tyres.set, "X");
    }
}
