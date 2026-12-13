//! Parser for Dorna's "Analysis" PDF (one per session: every lap of every
//! rider, the 4 sectors, top speed and the front/rear tyres of each run).
//!
//! The PDF is laid out in two columns. `pdftotext -bbox-layout` (poppler)
//! gives every word with its coordinates; we rebuild text lines per column,
//! then run a small state machine over them.
//!
//! The line formats follow the pdfplumber parser of pymotogp (MIT), which
//! documents the layout variants per season.

use std::{path::Path, process::Command, sync::LazyLock};

use anyhow::{Context, bail};
use motogp_core::parse_time_ms;
use regex::Regex;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct PdfLap {
    pub lap_number: u32,
    pub lap_time_ms: u32,
    pub sectors_ms: [Option<u32>; 4],
    pub top_speed_kmh: Option<f32>,
    pub is_cancelled: bool,
    pub is_pit: bool,
    pub tyres: Tyres,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Tyres {
    pub run_number: Option<u32>,
    pub front: Option<String>,
    pub rear: Option<String>,
    pub front_age: Option<u32>,
    pub rear_age: Option<u32>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct PdfRider {
    pub name: String,
    pub motorcycle: String,
    pub nation: String,
    pub number: Option<u32>,
    pub position: Option<u32>,
    pub team: String,
    pub laps: Vec<PdfLap>,
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(
    NOISE,
    concat!(
        r"(?i)Run\s*#|New\s+Tyre|Laps\s+at\s+start|^\d+Laps|",
        r"Lap\s+Lap\s+Time|Fastest\s+Lap|These\s+data|now\s+known|",
        r"the\s+public\s+\d|©|Official\s+MotoGP|www\.|",
        r"Page\s+\d+\s+of|CHRONOLOGICAL|GRAND\s+PRIX|m\.$|",
        r"QUALIFYING\s+NR|Circuit|^\*\s+Lap|P\s+Crossing|",
        r"\*\*Tyre|Slick|unfinished|^\s*s\b|^\s*fl\b|^\s*i[123]\b|",
        r"MotoGP™|Austin,|Qualifying\s+Nr\.|T[1-4]\s*Time"
    )
);
re!(HDR_B, r"^(\d+)(?:st|nd|rd|th)\s+(\d{1,3})$");
re!(LAP_START, r"^(\d+)\s+(\d{1,2}'\d{2}\.\d{3})");
re!(RUNS, r"Runs=\d+");
const COMPOUND: &str = r"(?:Slick|Wet|Rain)-(?:Soft|Medium|Hard)|Intermediate";
static RUN_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^(?:Run\s*#\s*)?(\d+)?\s*Front\s+Tyre\s*({COMPOUND})?\s*Rear\s+Tyre\s*({COMPOUND})?"
    ))
    .unwrap()
});
re!(STRAY_RUN, r"(?i)^Run\s*#\s*\d*$");
re!(TYRE_AGE_TOKEN, r"(?i)New\s+Tyre|\d*\s*Laps?\s+at\s+start");
re!(TRAILING_TIMES, r"(\b[A-Z]{3})\s+\d+\s+\d+'.*$");
re!(NAT, r"^[A-Z]{3}$");
re!(MOTO, r"^[A-Z]{2,}$");
re!(NAME_START, r"^[A-ZÀ-Ÿa-zà-ÿ]");
re!(NAME_SURNAME, r"\b[A-ZÁÉÍÓÚÑÀÈÌÒÙÄËÏÖÜÇŒÆ]{2,}\b");
re!(CANCELLED, r"\d'\d{2}\.\d{3}\s+\*\s+");
re!(PIT, r"\d'\d{2}\.\d{3}\s+P\b");
re!(LONE_P, r"\bP\b");
re!(NUMBER, r"\*?(\d+\.\d+)\*?");

fn is_noise(line: &str) -> bool {
    let s = line.trim();
    s.is_empty() || NOISE.is_match(s)
}

fn compound(m: Option<regex::Match>) -> Option<String> {
    m.map(|m| {
        m.as_str()
            .split('-')
            .map(|p| {
                let mut c = p.chars();
                c.next()
                    .map(|f| {
                        f.to_uppercase()
                            .chain(c.flat_map(|x| x.to_lowercase()))
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect::<Vec<String>>()
            .join("-")
    })
}

fn parse_run_header(line: &str) -> Option<Tyres> {
    let c = RUN_HEADER.captures(line.trim())?;
    Some(Tyres {
        run_number: c.get(1).and_then(|m| m.as_str().parse().ok()),
        front: compound(c.get(2)),
        rear: compound(c.get(3)),
        ..Default::default()
    })
}

fn tyre_age(token: &str) -> Option<u32> {
    if token.to_lowercase().contains("new") {
        return Some(0);
    }
    let digits: String = token.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn parse_tyre_age(line: &str) -> Option<(Option<u32>, Option<u32>)> {
    let tokens: Vec<&str> = TYRE_AGE_TOKEN
        .find_iter(line.trim())
        .map(|m| m.as_str())
        .collect();
    if tokens.is_empty() {
        return None;
    }
    Some((tyre_age(tokens[0]), tokens.get(1).and_then(|t| tyre_age(t))))
}

/// Rider header: `FirstName SURNAME  MOTORCYCLE  NAT`.
fn parse_header_a(line: &str) -> Option<(String, String, String)> {
    let clean = TRAILING_TIMES.replace(line, "$1");
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.len() < 3 {
        return None;
    }
    let nat = words[words.len() - 1];
    let moto = words[words.len() - 2];
    if !NAT.is_match(nat) || !MOTO.is_match(moto) {
        return None;
    }
    let name = words[..words.len() - 2].join(" ");
    if name.is_empty() || !NAME_START.is_match(&name) || !NAME_SURNAME.is_match(&name) {
        return None;
    }
    Some((name, moto.to_string(), nat.to_string()))
}

fn is_rider_header(line: &str) -> bool {
    parse_header_a(line.trim()).is_some()
}

/// Lap row: `LapNum  M'SS.mmm  [*]  [P]  T1 T2 T3 T4  Speed`.
fn parse_lap(line: &str) -> Option<PdfLap> {
    let line = line.trim();
    let c = LAP_START.captures(line)?;
    let lap_number: u32 = c[1].parse().ok()?;
    let lap_time_ms = parse_time_ms(&c[2])?;
    let is_cancelled = CANCELLED.is_match(line);
    let is_pit = PIT.is_match(line);

    let rest = &line[c.get(0).unwrap().end()..];
    let rest = LONE_P.replace_all(rest, " ");
    // Drop a '*' that is not glued to a digit on either side.
    let chars: Vec<char> = rest.chars().collect();
    let rest: String = chars
        .iter()
        .enumerate()
        .map(|(i, &ch)| {
            let prev_digit = i > 0 && chars[i - 1].is_ascii_digit();
            let next_digit = chars.get(i + 1).is_some_and(|c| c.is_ascii_digit());
            if ch == '*' && !prev_digit && !next_digit {
                ' '
            } else {
                ch
            }
        })
        .collect();

    let mut nums: Vec<&str> = NUMBER
        .captures_iter(&rest)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    let mut top_speed_kmh = None;
    if let Some(last) = nums.last().and_then(|s| s.parse::<f32>().ok())
        && last > 200.0
    {
        top_speed_kmh = Some(last);
        nums.pop();
    }
    let mut sectors_ms = [None; 4];
    for (slot, s) in sectors_ms.iter_mut().zip(nums) {
        *slot = parse_time_ms(s);
    }
    Some(PdfLap {
        lap_number,
        lap_time_ms,
        sectors_ms,
        top_speed_kmh,
        is_cancelled,
        is_pit,
        tyres: Tyres::default(),
    })
}

/// State machine over the lines of one column.
pub fn parse_column(lines: &[String]) -> Vec<PdfRider> {
    let mut riders = Vec::new();
    let n = lines.len();
    let mut i = 0;
    let skip_noise = |i: &mut usize| {
        while *i < n && is_noise(&lines[*i]) {
            *i += 1;
        }
    };

    while i < n {
        skip_noise(&mut i);
        if i >= n {
            break;
        }
        let Some((name, motorcycle, nation)) = parse_header_a(lines[i].trim()) else {
            i += 1;
            continue;
        };
        i += 1;

        skip_noise(&mut i);
        let (mut position, mut number) = (None, None);
        if i < n
            && let Some(c) = HDR_B.captures(lines[i].trim())
        {
            position = c[1].parse().ok();
            number = c[2].parse().ok();
            i += 1;
        }

        skip_noise(&mut i);
        let mut team = String::new();
        if i < n {
            let cand = lines[i].trim();
            if !RUNS.is_match(cand) && !HDR_B.is_match(cand) && !is_rider_header(cand) {
                team = cand.to_string();
                i += 1;
            }
        }

        while i < n && is_noise(&lines[i]) && parse_run_header(&lines[i]).is_none() {
            i += 1;
        }
        if i < n && RUNS.is_match(&lines[i]) {
            i += 1;
        }

        let mut rider = PdfRider {
            name,
            motorcycle,
            nation,
            number,
            position,
            team,
            laps: vec![],
        };
        let mut tyres = Tyres::default();
        while i < n {
            let line = lines[i].trim();
            if let Some(run) = parse_run_header(line) {
                tyres = run;
                i += 1;
                // The age line follows, sometimes after a stray 'Run #'.
                for _ in 0..2 {
                    if i >= n {
                        break;
                    }
                    let next = lines[i].trim();
                    if let Some((f, r)) = parse_tyre_age(next) {
                        tyres.front_age = f;
                        tyres.rear_age = r;
                        i += 1;
                        break;
                    }
                    if STRAY_RUN.is_match(next) {
                        i += 1;
                        continue;
                    }
                    break;
                }
                continue;
            }
            if is_noise(line) {
                i += 1;
                continue;
            }
            if is_rider_header(line) {
                break;
            }
            if let Some(mut lap) = parse_lap(line) {
                lap.tyres = tyres.clone();
                rider.laps.push(lap);
            }
            i += 1;
        }
        riders.push(rider);
    }
    riders
}

/// Words with coordinates, from `pdftotext -bbox-layout`.
struct Word {
    x_min: f64,
    y_min: f64,
    text: String,
}

re!(PAGE, r#"<page width="([\d.]+)" height="([\d.]+)">"#);
re!(
    WORD,
    r#"<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="[\d.]+" yMax="[\d.]+">([^<]*)</word>"#
);

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

/// Splits each page at mid-width and rebuilds text lines per column. Words
/// whose tops are within 2.5 pt of the row's first word share the row: fixed
/// buckets cut rows that straddle a bucket edge in two, losing laps.
pub fn columns_from_bbox_html(html: &str) -> Vec<Vec<String>> {
    let mut columns = Vec::new();
    for page in html.split("</page>") {
        let Some(p) = PAGE.captures(page) else {
            continue;
        };
        let mid = p[1].parse::<f64>().unwrap_or(595.0) * 0.5;
        let words: Vec<Word> = WORD
            .captures_iter(page)
            .map(|c| Word {
                x_min: c[1].parse().unwrap_or(0.0),
                y_min: c[2].parse().unwrap_or(0.0),
                text: unescape(&c[3]),
            })
            .collect();
        for side in [true, false] {
            let mut col: Vec<&Word> = words.iter().filter(|w| (w.x_min < mid) == side).collect();
            col.sort_by(|a, b| a.y_min.total_cmp(&b.y_min));
            let mut rows: Vec<Vec<&Word>> = Vec::new();
            for w in col {
                match rows.last_mut() {
                    Some(row) if w.y_min - row[0].y_min <= 2.5 => row.push(w),
                    _ => rows.push(vec![w]),
                }
            }
            let lines: Vec<String> = rows
                .into_iter()
                .map(|mut row| {
                    row.sort_by(|a, b| a.x_min.total_cmp(&b.x_min));
                    row.iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|l| !l.trim().is_empty())
                .collect();
            columns.push(lines);
        }
    }
    columns
}

/// Parses an Analysis PDF on disk. Needs `pdftotext` (poppler-utils) on PATH.
pub fn parse_analysis_pdf(path: &Path) -> anyhow::Result<Vec<PdfRider>> {
    let out = Command::new("pdftotext")
        .arg("-bbox-layout")
        .arg(path)
        .arg("-")
        .output()
        .context("running pdftotext (install poppler-utils)")?;
    if !out.status.success() {
        bail!("pdftotext failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    let html = String::from_utf8_lossy(&out.stdout);
    Ok(parse_columns(&columns_from_bbox_html(&html)))
}

/// Reads the columns as one stream, in reading order (left then right, page
/// after page): a rider's laps often run on at the top of the next column or
/// page, without a header. Parsing each column alone dropped those laps.
/// A rider whose header is printed again is merged by race number.
pub fn parse_columns(columns: &[Vec<String>]) -> Vec<PdfRider> {
    let all: Vec<String> = columns.iter().flatten().cloned().collect();
    let mut riders: Vec<PdfRider> = Vec::new();
    for r in parse_column(&all) {
        let Some(n) = r.number else { continue };
        match riders.iter_mut().find(|x| x.number == Some(n)) {
            Some(known) => {
                // a repeated header without its run line keeps the last tyres
                let last = known.laps.last().map(|l| l.tyres.clone());
                for mut lap in r.laps {
                    if lap.tyres.front.is_none()
                        && lap.tyres.rear.is_none()
                        && let Some(t) = &last
                    {
                        lap.tyres = t.clone();
                    }
                    if !known.laps.iter().any(|l| l.lap_number == lap.lap_number) {
                        known.laps.push(lap);
                    }
                }
                known.laps.sort_by_key(|l| l.lap_number);
            }
            None => riders.push(r),
        }
    }
    riders
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    // Hand-written in the layout pymotogp documents; not copied from a real PDF.
    const COLUMN: &str = "
        Francesco BAGNAIA DUCATI ITA
        1st 63
        Ducati Lenovo Team
        Runs=1
        Run # 1 Front Tyre Slick-Hard Rear Tyre Slick-Medium
        New Tyre New Tyre
        1 1'57.120 30.1 29.0 31.0 27.0 301.2
        2 1'53.800 29.1 28.2 29.6 26.9 341.5
        3 1'53.950 * 29.2 28.3 29.5 26.95 342.0
        4 1'54.010 P 29.2 28.4 29.4 27.01 340.8
        Marc MARQUEZ DUCATI SPA
        2nd 93
        Gresini Racing MotoGP
        Run # 1 Front Tyre Slick-Medium Rear Tyre Slick-Soft
        3Laps at start New Tyre
        1 1'57.500 30.2 29.1 31.1 27.1 300.0
    ";

    #[test]
    fn parses_riders_runs_and_flags() {
        let r = parse_column(&lines(COLUMN));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].name, "Francesco BAGNAIA");
        assert_eq!((r[0].number, r[0].position), (Some(63), Some(1)));
        assert_eq!(r[0].team, "Ducati Lenovo Team");
        assert_eq!(r[0].laps.len(), 4);
        let l2 = &r[0].laps[1];
        assert_eq!(l2.lap_time_ms, 113_800);
        assert_eq!(
            l2.sectors_ms,
            [Some(29_100), Some(28_200), Some(29_600), Some(26_900)]
        );
        assert_eq!(l2.top_speed_kmh, Some(341.5));
        assert_eq!(l2.tyres.front.as_deref(), Some("Slick-Hard"));
        assert_eq!(l2.tyres.rear.as_deref(), Some("Slick-Medium"));
        assert!(r[0].laps[2].is_cancelled);
        assert!(r[0].laps[3].is_pit && !r[0].laps[3].is_cancelled);
        assert_eq!(r[1].laps[0].tyres.front_age, Some(3));
        assert_eq!(r[1].laps[0].tyres.rear_age, Some(0));
    }

    #[test]
    fn laps_continue_in_the_next_column() {
        let left = lines(
            "
            Marc MARQUEZ DUCATI SPA
            2nd 93
            Gresini Racing MotoGP
            Run # 1 Front Tyre Slick-Medium Rear Tyre Slick-Soft
            New Tyre New Tyre
            1 1'35.500 30.2 29.1 31.1 27.1 300.0
            2 1'31.200 29.2 28.1 30.1 26.1 330.0
        ",
        );
        // the next column starts with the rest of his laps, then a repeated
        // header with one more lap, then the next rider
        let right = lines(
            "
            3 1'31.100 29.1 28.1 30.1 26.0 331.0
            4 1'31.000 29.0 28.1 30.1 26.0 332.0
            Marc MARQUEZ DUCATI SPA
            2nd 93
            Gresini Racing MotoGP
            5 1'31.300 29.1 28.2 30.1 26.1 331.0
            Raul FERNANDEZ APRILIA SPA
            1st 25
            Trackhouse MotoGP Team
            1 1'35.000 30.0 29.0 31.0 27.0 301.0
        ",
        );
        let r = parse_columns(&[left, right]);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].number, Some(93));
        let laps: Vec<u32> = r[0].laps.iter().map(|l| l.lap_number).collect();
        assert_eq!(laps, [1, 2, 3, 4, 5]);
        assert_eq!(r[0].laps[3].tyres.rear.as_deref(), Some("Slick-Soft"));
        assert_eq!(r[0].laps[4].tyres.rear.as_deref(), Some("Slick-Soft"));
        assert_eq!((r[1].number, r[1].laps.len()), (Some(25), 1));
    }

    #[test]
    fn glued_2018_2024_run_headers() {
        let t = parse_run_header("1 Front TyreSlick-Hard Rear TyreSlick-Medium").unwrap();
        assert_eq!(
            (t.front.as_deref(), t.rear.as_deref()),
            (Some("Slick-Hard"), Some("Slick-Medium"))
        );
        let t = parse_run_header("1 Front Tyre Slick-MediumRear TyreSlick-Medium").unwrap();
        assert_eq!(t.rear.as_deref(), Some("Slick-Medium"));
    }

    #[test]
    fn a_row_across_a_3_pt_boundary_stays_one_line() {
        // 100.4 and 100.6 fell into different 3-pt buckets: the lap was cut
        // in two lines and lost (Valencia 2026 race, real PDF).
        let html = r#"<page width="600" height="800">
            <word xMin="10" yMin="100.4" xMax="40" yMax="110">2</word>
            <word xMin="45" yMin="100.6" xMax="90" yMax="110">1&apos;29.641</word>
            <word xMin="100" yMin="100.6" xMax="130" yMax="110">21.009</word>
            <word xMin="10" yMin="112.0" xMax="40" yMax="120">3</word>
        </page>"#;
        let cols = columns_from_bbox_html(html);
        assert_eq!(
            cols[0],
            vec!["2 1'29.641 21.009".to_string(), "3".to_string()]
        );
    }

    #[test]
    fn bbox_columns() {
        let html = r#"<page width="600" height="800">
            <word xMin="10" yMin="100.2" xMax="40" yMax="110">1</word>
            <word xMin="45" yMin="100.4" xMax="90" yMax="110">1&apos;53.800</word>
            <word xMin="310" yMin="100.4" xMax="340" yMax="110">2</word>
        </page>"#;
        let cols = columns_from_bbox_html(html);
        assert_eq!(
            cols,
            vec![vec!["1 1'53.800".to_string()], vec!["2".to_string()]]
        );
    }
}
