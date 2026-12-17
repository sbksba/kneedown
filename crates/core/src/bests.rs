//! Personal bests per circuit, across every session kept on the device:
//! the record lap, the best sectors, the ideal lap (sum of the best
//! sectors) and medals for the three fastest laps and sectors ever ridden
//! there, like segment medals in cycling apps, but on a closed track.

use crate::trackday::StoredSession;

/// One timed lap or sector, and where it was ridden.
#[derive(Debug, Clone, PartialEq)]
pub struct Effort {
    pub session_id: String,
    pub date: Option<String>,
    pub lap_number: u32,
    pub ms: u32,
}

/// The rider's bests on one circuit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CircuitBests {
    /// Sessions ridden on this circuit, the given one included.
    pub sessions: usize,
    /// Timed laps on this circuit.
    pub laps: usize,
    /// The three fastest laps, fastest first.
    pub podium: Vec<Effort>,
    /// The three fastest times of each sector.
    pub sectors: [Vec<Effort>; 4],
}

/// Medal of a lap or sector: 1 (record), 2 or 3.
pub type Medal = u8;

impl CircuitBests {
    pub fn record(&self) -> Option<&Effort> {
        self.podium.first()
    }

    /// Sum of the best sector times ever ridden here, when all four exist.
    pub fn ideal_ms(&self) -> Option<u32> {
        self.sectors
            .iter()
            .map(|v| v.first().map(|e| e.ms))
            .sum::<Option<u32>>()
    }

    pub fn lap_medal(&self, session_id: &str, lap_number: u32) -> Option<Medal> {
        medal(&self.podium, session_id, lap_number)
    }

    pub fn sector_medal(&self, session_id: &str, lap_number: u32, k: usize) -> Option<Medal> {
        medal(self.sectors.get(k)?, session_id, lap_number)
    }

    /// Medals won in a session, laps and sectors together: how many
    /// golds, silvers and bronzes.
    pub fn medals_in(&self, session_id: &str) -> [usize; 3] {
        let mut n = [0; 3];
        for v in std::iter::once(&self.podium).chain(self.sectors.iter()) {
            for (p, e) in v.iter().enumerate() {
                if e.session_id == session_id {
                    n[p] += 1;
                }
            }
        }
        n
    }
}

fn medal(v: &[Effort], session_id: &str, lap_number: u32) -> Option<Medal> {
    v.iter()
        .position(|e| e.session_id == session_id && e.lap_number == lap_number)
        .map(|p| p as Medal + 1)
}

/// Keeps the three fastest, earliest first on equal times.
fn top3(mut v: Vec<Effort>) -> Vec<Effort> {
    v.sort_by(|a, b| a.ms.cmp(&b.ms).then_with(|| a.date.cmp(&b.date)));
    v.truncate(3);
    v
}

/// Lower-case letters and digits only, accents folded: "Circuit d'Alès" and
/// "circuit dales" are the same name.
fn name_key(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            c => c,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Same circuit: by finish line and lap length when both sessions have
/// GPS, else by name.
pub fn same_circuit(a: &StoredSession, b: &StoredSession) -> bool {
    if a.id == b.id {
        return true;
    }
    let gps = |s: &StoredSession| s.finish.is_some() && s.length_m.is_some();
    if gps(a) && gps(b) {
        return a.same_circuit(b);
    }
    let (ka, kb) = (name_key(&a.circuit), name_key(&b.circuit));
    !ka.is_empty() && ka == kb
}

/// The bests of `rider` on the circuit of `of`, over `sessions` (`of` is
/// counted even if it is not in the list). Slow, pit and cancelled laps
/// do not count.
pub fn circuit_bests(sessions: &[StoredSession], of: &StoredSession, rider: u32) -> CircuitBests {
    let mut on: Vec<&StoredSession> = sessions.iter().filter(|s| same_circuit(s, of)).collect();
    if !on.iter().any(|s| s.id == of.id) {
        on.push(of);
    }
    let mut laps = Vec::new();
    let mut sectors: [Vec<Effort>; 4] = Default::default();
    for s in &on {
        for l in s
            .laps
            .iter()
            .filter(|l| l.rider_number == rider && !l.is_pit && !l.is_cancelled)
        {
            let effort = |ms| Effort {
                session_id: s.id.clone(),
                date: s.date.clone(),
                lap_number: l.lap_number,
                ms,
            };
            if let Some(ms) = l.lap_time_ms {
                laps.push(effort(ms));
            }
            for (k, v) in l.sectors_ms.iter().enumerate() {
                if let Some(ms) = v {
                    sectors[k].push(effort(*ms));
                }
            }
        }
    }
    CircuitBests {
        sessions: on.len(),
        laps: laps.len(),
        podium: top3(laps),
        sectors: sectors.map(top3),
    }
}

/// One session on the progress chart of a circuit.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressPoint {
    pub session_id: String,
    pub date: Option<String>,
    pub best_ms: u32,
    /// Standard deviation of the laps within 107 % of the best: lower is
    /// more regular. `None` under 3 such laps.
    pub spread_ms: Option<u32>,
}

/// Best lap and regularity of `rider` per session on the circuit of `of`,
/// oldest first (sessions without a date first). Sessions without a timed
/// lap are left out.
pub fn circuit_progress(
    sessions: &[StoredSession],
    of: &StoredSession,
    rider: u32,
) -> Vec<ProgressPoint> {
    let mut v: Vec<ProgressPoint> = sessions
        .iter()
        .filter(|s| same_circuit(s, of))
        .filter_map(|s| {
            let t: Vec<f64> = s
                .laps
                .iter()
                .filter(|l| l.rider_number == rider && !l.is_pit && !l.is_cancelled)
                .filter_map(|l| l.lap_time_ms.map(f64::from))
                .collect();
            let best = t.iter().copied().reduce(f64::min)?;
            let clean: Vec<f64> = t.into_iter().filter(|x| *x <= best * 1.07).collect();
            let n = clean.len() as f64;
            let mean = clean.iter().sum::<f64>() / n;
            let var = clean.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
            Some(ProgressPoint {
                session_id: s.id.clone(),
                date: s.date.clone(),
                best_ms: best as u32,
                spread_ms: (clean.len() >= 3).then(|| var.sqrt().round() as u32),
            })
        })
        .collect();
    v.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    v
}

/// My session against a friend's, on the same circuit.
#[derive(Debug, Clone, PartialEq)]
pub struct Compare {
    /// Best laps `(mine, theirs)`.
    pub best: (u32, u32),
    /// Sectors of those two best laps, when both sessions cut the lap at
    /// the same places.
    pub sectors: Option<[(u32, u32); 4]>,
    /// Ideal laps (sum of each session's best sectors).
    pub ideal: (Option<u32>, Option<u32>),
    /// Timed laps side by side, 1st with 1st, 2nd with 2nd...
    pub laps: Vec<(Option<u32>, Option<u32>)>,
}

/// Laps of the session's first rider (or `rider`): not slow, pit or cancelled.
fn clean_laps(s: &StoredSession, rider: Option<u32>) -> Vec<&crate::Lap> {
    let r = rider.or_else(|| s.laps.first().map(|l| l.rider_number));
    s.laps
        .iter()
        .filter(|l| {
            Some(l.rider_number) == r && !l.is_pit && !l.is_cancelled && l.lap_time_ms.is_some()
        })
        .collect()
}

fn ideal(laps: &[&crate::Lap]) -> Option<u32> {
    (0..4)
        .map(|k| laps.iter().filter_map(|l| l.sectors_ms[k]).min())
        .sum()
}

/// `rider` in `mine` against the rider of `theirs`. `None` when one has no
/// timed lap.
pub fn compare(mine: &StoredSession, theirs: &StoredSession, rider: u32) -> Option<Compare> {
    let (a, b) = (clean_laps(mine, Some(rider)), clean_laps(theirs, None));
    let ba = *a.iter().min_by_key(|l| l.lap_time_ms)?;
    let bb = *b.iter().min_by_key(|l| l.lap_time_ms)?;
    let splits_match = match (mine.splits, theirs.splits) {
        (Some(x), Some(y)) => x.iter().zip(y).all(|(p, q)| (p - q).abs() < 0.02),
        (None, None) => true,
        _ => false,
    };
    let sectors = (0..4)
        .map(|k| Some((ba.sectors_ms[k]?, bb.sectors_ms[k]?)))
        .collect::<Option<Vec<_>>>()
        .filter(|_| splits_match)
        .map(|v| [v[0], v[1], v[2], v[3]]);
    let n = a.len().max(b.len());
    Some(Compare {
        best: (ba.lap_time_ms?, bb.lap_time_ms?),
        sectors,
        ideal: if splits_match {
            (ideal(&a), ideal(&b))
        } else {
            (None, None)
        },
        laps: (0..n)
            .map(|k| {
                (
                    a.get(k).and_then(|l| l.lap_time_ms),
                    b.get(k).and_then(|l| l.lap_time_ms),
                )
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lap;

    fn session(id: &str, circuit: &str, date: &str, times: &[(u32, [u32; 4])]) -> StoredSession {
        StoredSession {
            version: StoredSession::VERSION,
            id: id.into(),
            circuit: circuit.into(),
            rider: "Zoé".into(),
            date: Some(date.into()),
            source: "test".into(),
            laps: times
                .iter()
                .enumerate()
                .map(|(k, (t, s))| Lap {
                    rider_number: 1,
                    lap_number: k as u32 + 1,
                    lap_time_ms: Some(*t),
                    sectors_ms: s.map(Some),
                    ..Default::default()
                })
                .collect(),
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
    fn medals_rank_laps_and_sectors_across_sessions() {
        let a = session(
            "a",
            "Circuit d'Alès",
            "2026-05-01",
            &[
                (100_000, [25_000, 25_000, 25_000, 25_000]),
                (98_000, [24_000, 25_000, 24_500, 24_500]),
            ],
        );
        let b = session(
            "b",
            "circuit dales",
            "2026-06-01",
            &[
                (97_000, [24_500, 24_000, 24_000, 24_500]),
                (99_000, [24_800, 24_700, 24_700, 24_800]),
            ],
        );
        let other = session("c", "Lédenon", "2026-06-02", &[(90_000, [1; 4])]);
        let all = vec![a.clone(), b.clone(), other];
        let bests = circuit_bests(&all, &b, 1);
        assert_eq!(bests.sessions, 2);
        assert_eq!(bests.laps, 4);
        assert_eq!(bests.record().unwrap().session_id, "b");
        assert_eq!(bests.lap_medal("b", 1), Some(1));
        assert_eq!(bests.lap_medal("a", 2), Some(2));
        assert_eq!(bests.lap_medal("b", 2), Some(3));
        assert_eq!(bests.lap_medal("a", 1), None);
        assert_eq!(bests.sector_medal("a", 2, 0), Some(1));
        assert_eq!(bests.sector_medal("b", 1, 1), Some(1));
        // 24_000 + 24_000 + 24_000 + 24_500
        assert_eq!(bests.ideal_ms(), Some(96_500));
        let m = bests.medals_in("b");
        // lap record, S2 and S3; the S4 tie goes to the earlier session
        assert_eq!(m[0], 3);
        assert_eq!(bests.sector_medal("a", 2, 3), Some(1));
    }

    #[test]
    fn pit_laps_and_other_riders_do_not_count() {
        let mut s = session(
            "a",
            "X",
            "2026-01-01",
            &[(50_000, [1; 4]), (90_000, [2; 4])],
        );
        s.laps[0].is_pit = true;
        let mut friend = s.laps[1].clone();
        friend.rider_number = 2;
        friend.lap_time_ms = Some(10_000);
        s.laps.push(friend);
        let b = circuit_bests(&[], &s, 1);
        assert_eq!(b.sessions, 1);
        assert_eq!(b.record().unwrap().ms, 90_000);
    }

    #[test]
    fn gps_sessions_match_by_finish_line_not_name() {
        let mut a = session("a", "Track A", "2026-01-01", &[]);
        let mut b = session("b", "my local track", "2026-01-02", &[]);
        a.finish = Some((4.0, 44.0));
        b.finish = Some((4.0005, 44.0002));
        a.length_m = Some(2_000.0);
        b.length_m = Some(2_020.0);
        assert!(same_circuit(&a, &b));
        b.length_m = Some(3_000.0);
        assert!(!same_circuit(&a, &b));
    }

    #[test]
    fn progress_is_per_session_oldest_first() {
        let z = [25_000; 4];
        let late = session(
            "b",
            "Alès",
            "2026-06-01",
            &[(99_000, z), (100_000, z), (101_000, z)],
        );
        // 120 s is a slow lap (over 107 %): not in the spread
        let early = session(
            "a",
            "Alès",
            "2026-05-01",
            &[(102_000, z), (102_000, z), (102_000, z), (120_000, z)],
        );
        let other = session("c", "Ledenon", "2026-05-15", &[(90_000, z)]);
        let p = circuit_progress(&[late.clone(), other, early], &late, 1);
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].session_id.as_str(), p[0].best_ms, p[0].spread_ms),
            ("a", 102_000, Some(0))
        );
        assert_eq!((p[1].best_ms, p[1].spread_ms), (99_000, Some(816)));
    }

    #[test]
    fn compare_best_laps_sectors_and_lap_by_lap() {
        let mine = session(
            "a",
            "Alès",
            "2026-05-01",
            &[
                (100_000, [25_000, 25_000, 25_000, 25_000]),
                (98_000, [24_000, 25_000, 24_500, 24_500]),
            ],
        );
        let theirs = session(
            "b",
            "Alès",
            "2026-05-02",
            &[
                (99_000, [24_500, 24_500, 25_000, 25_000]),
                (101_000, [25_000; 4]),
                (100_500, [25_000; 4]),
            ],
        );
        let c = compare(&mine, &theirs, 1).unwrap();
        assert_eq!(c.best, (98_000, 99_000));
        assert_eq!(c.sectors.unwrap()[0], (24_000, 24_500));
        assert_eq!(c.ideal, (Some(98_000), Some(99_000)));
        assert_eq!(c.laps[2], (None, Some(100_500)));
        // sectors cut at other places: only lap times compare
        let mut moved = theirs.clone();
        moved.splits = Some([0.3, 0.5, 0.75]);
        let c = compare(&mine, &moved, 1).unwrap();
        assert_eq!((c.sectors, c.ideal), (None, (None, None)));
    }
}
