//! Session report as a PDF: a summary, the circuit drawn from the best lap's
//! trace, and the table of laps with sectors. Written by hand (PDF 1.4, the
//! standard Helvetica fonts, no embedded font), so it runs in the browser
//! without any dependency: the phone and the pits' laptop make it locally.
//!
//! The session itself rides along as a JSON attachment
//! (`kneedown-session.json`), so the app can read its own report back
//! exactly: [`read_report`]. Reports made before that are read from the
//! lap table on the page.

use crate::trackday::StoredSession;
use crate::{Lap, fmt_lap, parse_time_ms};

/// Name of the attached session file inside the PDF.
pub const ATTACHMENT: &str = "kneedown-session.json";

/// Texts of the report, in the reader's language.
#[derive(Debug, Clone)]
pub struct ReportLabels {
    pub title: String,
    pub rider: String,
    pub circuit: String,
    pub date: String,
    pub laps: String,
    pub best: String,
    pub ideal: String,
    pub lap: String,
    pub time: String,
    pub top: String,
    pub pit: String,
    pub logbook: String,
    pub footer: String,
}

impl Default for ReportLabels {
    fn default() -> Self {
        let s = |x: &str| x.to_string();
        Self {
            title: s("Session report"),
            rider: s("Rider"),
            circuit: s("Circuit"),
            date: s("Date"),
            laps: s("Laps"),
            best: s("Best lap"),
            ideal: s("Ideal lap (best sectors)"),
            lap: s("Lap"),
            time: s("Time"),
            top: s("Top km/h"),
            pit: s("slow / pit"),
            logbook: s("Logbook"),
            footer: s("Kneedown"),
        }
    }
}

pub struct ReportInput<'a> {
    pub rider: &'a str,
    pub circuit: &'a str,
    pub date: Option<&'a str>,
    pub laps: &'a [Lap],
    /// Best lap trace `(lon, lat)`; empty draws no map.
    pub layout: &'a [(f64, f64)],
    /// The session logbook, already written out: `(label, value)` lines
    /// under the lap table. Empty prints nothing.
    pub logbook: &'a [(String, String)],
    /// The session, attached as JSON so the report can be imported again.
    pub session: Option<&'a StoredSession>,
}

const W: f64 = 595.0; // A4, points
const H: f64 = 842.0;
const M: f64 = 48.0;
const ROW: f64 = 16.0;

/// PDF strings: WinAnsi bytes (Latin-1 for accents), with ( ) \ escaped.
fn text(s: &str) -> String {
    let mut out = String::from("(");
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\u{2019}' => out.push('\''),
            '\u{2013}' | '\u{2014}' => out.push('-'),
            c if (c as u32) < 0x20 => out.push(' '),
            c if (c as u32) < 0x7f => out.push(c),
            c if (0xa0..=0xff).contains(&(c as u32)) => {
                out.push_str(&format!("\\{:03o}", c as u32))
            }
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

struct Page(String);

impl Page {
    fn text(&mut self, x: f64, y: f64, size: f64, bold: bool, s: &str) {
        let font = if bold { "F2" } else { "F1" };
        self.0.push_str(&format!(
            "BT /{font} {size} Tf {x:.1} {y:.1} Td {} Tj ET\n",
            text(s)
        ));
    }
    /// Right-aligned, from an estimate of Helvetica's width (digits 0.556 em).
    fn text_right(&mut self, x: f64, y: f64, size: f64, s: &str) {
        let w = s.chars().count() as f64 * 0.556 * size;
        self.text(x - w, y, size, false, s);
    }
    fn rgb(&mut self, r: f64, g: f64, b: f64, stroke: bool) {
        let op = if stroke { "RG" } else { "rg" };
        self.0.push_str(&format!("{r:.3} {g:.3} {b:.3} {op}\n"));
    }
    fn line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, w: f64) {
        self.0
            .push_str(&format!("{w} w {x0:.1} {y0:.1} m {x1:.1} {y1:.1} l S\n"));
    }
    fn rect_fill(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.0
            .push_str(&format!("{x:.1} {y:.1} {w:.1} {h:.1} re f\n"));
    }
}

fn ideal_ms(laps: &[Lap]) -> Option<u32> {
    let mut sum = 0;
    for k in 0..4 {
        sum += laps
            .iter()
            .filter(|l| !l.is_pit && !l.is_cancelled)
            .filter_map(|l| l.sectors_ms[k])
            .min()?;
    }
    Some(sum)
}

/// Draws the trace in the box (x, y, w, h), north up, keeping its shape.
fn draw_map(p: &mut Page, layout: &[(f64, f64)], x: f64, y: f64, w: f64, h: f64) {
    if layout.len() < 3 {
        return;
    }
    let k = layout[0].1.to_radians().cos();
    let pts: Vec<(f64, f64)> = layout.iter().map(|&(lon, lat)| (lon * k, lat)).collect();
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for &(a, b) in &pts {
        x0 = x0.min(a);
        x1 = x1.max(a);
        y0 = y0.min(b);
        y1 = y1.max(b);
    }
    let s = (w / (x1 - x0).max(1e-12)).min(h / (y1 - y0).max(1e-12));
    let (ox, oy) = (x + (w - (x1 - x0) * s) / 2.0, y + (h - (y1 - y0) * s) / 2.0);
    let to = |(a, b): (f64, f64)| (ox + (a - x0) * s, oy + (b - y0) * s);
    p.rgb(0.42, 0.25, 0.85, true);
    p.0.push_str("2.5 w 1 J 1 j\n");
    for (i, &q) in pts.iter().enumerate() {
        let (px, py) = to(q);
        p.0.push_str(&format!(
            "{px:.1} {py:.1} {}\n",
            if i == 0 { "m" } else { "l" }
        ));
    }
    p.0.push_str("h S\n");
    // finish line: a red dot at the first point
    let (fx, fy) = to(pts[0]);
    p.rgb(1.0, 0.16, 0.24, false);
    p.0.push_str(&format!(
        "{:.1} {:.1} m {:.1} {:.1} l {:.1} {:.1} l {:.1} {:.1} l h f\n",
        fx - 4.0,
        fy,
        fx,
        fy + 4.0,
        fx + 4.0,
        fy,
        fx,
        fy - 4.0
    ));
    p.rgb(0.0, 0.0, 0.0, true);
}

fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for para in s.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn secs(ms: Option<u32>) -> String {
    ms.map(|v| format!("{:.3}", v as f64 / 1000.0))
        .unwrap_or_else(|| "-".into())
}

/// Builds the PDF file.
pub fn session_pdf(input: &ReportInput, l: &ReportLabels) -> Vec<u8> {
    let laps: Vec<&Lap> = input.laps.iter().collect();
    let timed = || laps.iter().filter(|x| !x.is_pit && !x.is_cancelled);
    let best = timed().filter_map(|x| x.lap_time_ms).min();
    let mut sector_best = [None; 4];
    for (k, b) in sector_best.iter_mut().enumerate() {
        *b = timed().filter_map(|x| x.sectors_ms[k]).min();
    }

    let mut pages: Vec<Page> = Vec::new();
    let mut p = Page(String::new());
    // header band
    p.rgb(0.043, 0.024, 0.071, false);
    p.rect_fill(0.0, H - 70.0, W, 70.0);
    p.rgb(1.0, 1.0, 1.0, false);
    p.text(M, H - 42.0, 20.0, true, &l.title);
    p.rgb(1.0, 0.16, 0.24, false);
    p.rect_fill(M, H - 54.0, 40.0, 2.5);
    p.rgb(0.0, 0.0, 0.0, false);

    // summary (left) and map (right)
    let mut y = H - 105.0;
    let rows: Vec<(String, String)> = vec![
        (l.rider.clone(), input.rider.to_string()),
        (l.circuit.clone(), input.circuit.to_string()),
        (l.date.clone(), input.date.unwrap_or("-").to_string()),
        (l.laps.clone(), laps.len().to_string()),
        (l.best.clone(), fmt_lap(best)),
        (l.ideal.clone(), fmt_lap(ideal_ms(input.laps))),
    ];
    for (k, v) in &rows {
        let v = if v.trim().is_empty() { "-" } else { v.as_str() };
        p.rgb(0.45, 0.45, 0.5, false);
        p.text(M, y, 9.0, false, &k.to_uppercase());
        p.rgb(0.0, 0.0, 0.0, false);
        p.text(M, y - 14.0, 13.0, true, v);
        y -= 36.0;
    }
    draw_map(&mut p, input.layout, W / 2.0, H - 320.0, W / 2.0 - M, 230.0);

    // lap table
    let cols = [
        M,
        M + 50.0,
        M + 140.0,
        M + 210.0,
        M + 280.0,
        M + 350.0,
        M + 430.0,
    ];
    let header = |p: &mut Page, y: f64| {
        p.rgb(0.45, 0.45, 0.5, false);
        p.text(cols[0], y, 9.0, true, &l.lap.to_uppercase());
        p.text(cols[1], y, 9.0, true, &l.time.to_uppercase());
        for k in 0..4 {
            p.text(cols[2 + k], y, 9.0, true, &format!("S{}", k + 1));
        }
        p.text(cols[6], y, 9.0, true, &l.top.to_uppercase());
        p.rgb(0.0, 0.0, 0.0, true);
        p.line(M, y - 5.0, W - M, y - 5.0, 0.6);
        p.rgb(0.0, 0.0, 0.0, false);
    };
    let mut y = H - 350.0;
    header(&mut p, y);
    y -= ROW + 4.0;
    for lap in &laps {
        if y < M + 30.0 {
            pages.push(std::mem::replace(&mut p, Page(String::new())));
            y = H - M - 10.0;
            header(&mut p, y);
            y -= ROW + 4.0;
        }
        let is_best = lap.lap_time_ms.is_some() && lap.lap_time_ms == best && !lap.is_pit;
        if is_best {
            p.rgb(1.0, 0.93, 0.93, false);
            p.rect_fill(M - 4.0, y - 4.0, W - 2.0 * M + 8.0, ROW);
        }
        let grey = lap.is_pit || lap.is_cancelled;
        let shade = if grey { 0.55 } else { 0.0 };
        p.rgb(shade, shade, shade, false);
        p.text(cols[0], y, 10.0, false, &lap.lap_number.to_string());
        p.text(cols[1], y, 10.0, is_best, &fmt_lap(lap.lap_time_ms));
        for k in 0..4 {
            let v = lap.sectors_ms[k];
            let purple = !grey && v.is_some() && v == sector_best[k];
            if purple {
                p.rgb(0.42, 0.25, 0.85, false);
            }
            p.text(cols[2 + k], y, 10.0, purple, &secs(v));
            p.rgb(shade, shade, shade, false);
        }
        let top = lap
            .top_speed_kmh
            .map(|v| format!("{v:.0}"))
            .unwrap_or_else(|| "-".into());
        p.text(cols[6], y, 10.0, false, &top);
        if grey {
            p.text_right(W - M, y, 8.0, &l.pit);
        }
        p.rgb(0.0, 0.0, 0.0, false);
        y -= ROW;
    }

    // logbook, two columns of label and value
    if !input.logbook.is_empty() {
        y -= 18.0;
        if y < M + 60.0 {
            pages.push(std::mem::replace(&mut p, Page(String::new())));
            y = H - M - 10.0;
        }
        p.rgb(0.45, 0.45, 0.5, false);
        p.text(M, y, 9.0, true, &l.logbook.to_uppercase());
        p.rgb(0.0, 0.0, 0.0, true);
        p.line(M, y - 5.0, W - M, y - 5.0, 0.6);
        y -= ROW + 4.0;
        for (k, v) in input.logbook {
            // long notes wrap at about 80 characters
            let lines = wrap(v, 80);
            if y - ROW * (lines.len() as f64 - 1.0) < M + 30.0 {
                pages.push(std::mem::replace(&mut p, Page(String::new())));
                y = H - M - 10.0;
            }
            p.rgb(0.45, 0.45, 0.5, false);
            p.text(M, y, 9.0, false, k);
            p.rgb(0.0, 0.0, 0.0, false);
            for line in lines {
                p.text(M + 150.0, y, 10.0, false, &line);
                y -= ROW;
            }
        }
    }
    pages.push(p);

    // footer with page numbers
    let n = pages.len();
    for (i, page) in pages.iter_mut().enumerate() {
        page.rgb(0.45, 0.45, 0.5, false);
        page.text(M, 24.0, 8.0, false, &l.footer);
        page.text_right(W - M, 24.0, 8.0, &format!("{}/{}", i + 1, n));
    }
    let attachment = input.session.and_then(|s| serde_json::to_string(s).ok());
    write_pdf(&pages, attachment.as_deref())
}

/// Objects: 1 catalog, 2 pages, 3-4 fonts, then (page, content) pairs, then
/// the attached session (embedded file, file spec) when there is one.
fn write_pdf(pages: &[Page], attachment: Option<&str>) -> Vec<u8> {
    let mut objs: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 5 + 2 * i))
        .collect();
    let spec = 6 + 2 * pages.len();
    objs.push(match attachment {
        Some(_) => format!(
            "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [({ATTACHMENT}) {spec} 0 R] >> >> /PageMode /UseAttachments >>"
        ),
        None => "<< /Type /Catalog /Pages 2 0 R >>".into(),
    });
    objs.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        pages.len()
    ));
    objs.push(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    );
    objs.push(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .into(),
    );
    for (i, page) in pages.iter().enumerate() {
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
            6 + 2 * i
        ));
        objs.push(format!(
            "<< /Length {} >>\nstream\n{}endstream",
            page.0.len(),
            page.0
        ));
    }
    if let Some(json) = attachment {
        objs.push(format!(
            "<< /Type /EmbeddedFile /Subtype /application#2Fjson /Length {} >>\nstream\n{json}\nendstream",
            json.len()
        ));
        objs.push(format!(
            "<< /Type /Filespec /F ({ATTACHMENT}) /UF ({ATTACHMENT}) /EF << /F {} 0 R >> /Desc (Kneedown session, to import the report again) >>",
            spec - 1
        ));
    }
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

// ------------------------------------------------------------------ reading

/// What [`read_report`] found in a Kneedown PDF.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadReport {
    /// The attached session: everything, map and logbook included.
    Attached(StoredSession),
    /// An older report without attachment: rider, circuit, date and laps
    /// read from the page; no map. `id` is empty.
    Table(StoredSession),
}

/// Reads a report made by [`session_pdf`], given as text (a PDF read as
/// UTF-8, binary bytes replaced: the parts written here are plain text).
/// `None` when the file is not a Kneedown report or has no lap.
pub fn read_report(text: &str) -> Option<ReadReport> {
    if !text.starts_with("%PDF") {
        return None;
    }
    if let Some(i) = text.find("/Type /EmbeddedFile /Subtype /application#2Fjson") {
        // the JSON is plain UTF-8: its /Length in bytes still holds in the
        // text (only the binary comment line on top was replaced)
        let rest = &text[i..];
        let len: usize = between_words(rest, "/Length ", " ")?.parse().ok()?;
        let start = rest.find("stream\n")? + "stream\n".len();
        if let Some(json) = rest.get(start..start + len)
            && let Ok(s) = serde_json::from_str::<StoredSession>(json)
        {
            return Some(ReadReport::Attached(s));
        }
    }
    read_table(text).map(ReadReport::Table)
}

fn between_words<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let i = s.find(open)? + open.len();
    let j = s[i..].find(close)?;
    Some(&s[i..i + j])
}

/// One `BT /F1 10 Tf x y Td (text) Tj ET` of a page.
struct Run {
    size: f64,
    x: f64,
    y: f64,
    s: String,
}

/// Undoes [`text`]: `\(`, `\)`, `\\` and `\ddd` (WinAnsi, Latin-1 here).
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.peek() {
            Some(d) if d.is_digit(8) => {
                let mut v = 0u32;
                for _ in 0..3 {
                    match it.peek().and_then(|d| d.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            it.next();
                        }
                        None => break,
                    }
                }
                out.push(char::from_u32(v).unwrap_or('?'));
            }
            Some(_) => out.push(it.next().unwrap_or('?')),
            None => {}
        }
    }
    out
}

fn runs(page: &str) -> Vec<Run> {
    let mut out = Vec::new();
    for chunk in page.split("BT /").skip(1) {
        let Some(body) = chunk.split(" Tj ET").next() else {
            continue;
        };
        let Some((head, s)) = body.split_once(" (") else {
            continue;
        };
        let w: Vec<&str> = head.split_whitespace().collect();
        // F1 10 Tf 48.0 700.0 Td
        if w.len() != 6 || w[2] != "Tf" || w[5] != "Td" {
            continue;
        }
        let (Ok(size), Ok(x), Ok(y)) = (w[1].parse(), w[3].parse(), w[4].parse()) else {
            continue;
        };
        out.push(Run {
            size,
            x,
            y,
            s: unescape(s.strip_suffix(')').unwrap_or(s)),
        });
    }
    out
}

/// Reports without attachment: the summary values (13 pt, left column, in
/// order rider, circuit, date) and the lap table (10 pt, fixed columns).
fn read_table(text: &str) -> Option<StoredSession> {
    let pages: Vec<Vec<Run>> = text
        .split("endstream")
        .map(runs)
        .filter(|r| !r.is_empty())
        .collect();
    let near = |a: f64, b: f64| (a - b).abs() < 0.6;
    let value = |s: &str| (s.trim() != "-").then(|| s.trim().to_string());
    let summary: Vec<&Run> = pages
        .first()?
        .iter()
        .filter(|r| near(r.size, 13.0) && near(r.x, M))
        .collect();
    let rider = summary
        .first()
        .and_then(|r| value(&r.s))
        .unwrap_or_default();
    let circuit = summary.get(1).and_then(|r| value(&r.s)).unwrap_or_default();
    let date = summary.get(2).and_then(|r| value(&r.s));
    let cols = [M + 140.0, M + 210.0, M + 280.0, M + 350.0];
    let mut laps = Vec::new();
    for page in &pages {
        for first in page.iter().filter(|r| near(r.size, 10.0) && near(r.x, M)) {
            let Ok(n) = first.s.trim().parse::<u32>() else {
                continue;
            };
            let row: Vec<&Run> = page.iter().filter(|r| near(r.y, first.y)).collect();
            let at = |x: f64| {
                row.iter()
                    .find(|r| near(r.size, 10.0) && near(r.x, x))
                    .map(|r| r.s.trim())
            };
            let mut sectors = [None; 4];
            for (k, x) in cols.iter().enumerate() {
                sectors[k] = at(*x)
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|v| (v * 1000.0).round() as u32);
            }
            laps.push(Lap {
                rider_number: 1,
                rider_name: rider.clone(),
                lap_number: n,
                lap_time_ms: at(M + 50.0).and_then(parse_time_ms),
                sectors_ms: sectors,
                top_speed_kmh: at(M + 430.0).and_then(|v| v.parse().ok()),
                // the "slow / pit" note, 8 pt at the end of the row
                is_pit: row.iter().any(|r| near(r.size, 8.0)),
                ..Default::default()
            });
        }
    }
    if laps.is_empty() {
        return None;
    }
    Some(StoredSession {
        version: StoredSession::VERSION,
        id: String::new(),
        circuit,
        rider,
        date,
        source: "PDF".into(),
        laps,
        layout: Vec::new(),
        splits: None,
        finish: None,
        length_m: None,
        notes: String::new(),
        logbook: None,
        utc_hours: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laps(n: u32) -> Vec<Lap> {
        (1..=n)
            .map(|i| Lap {
                rider_number: 7,
                rider_name: "Zoé".into(),
                lap_number: i,
                lap_time_ms: Some(90_000 + i * 37 % 900),
                sectors_ms: [
                    Some(20_000 + i),
                    Some(25_000),
                    Some(22_000 - i),
                    Some(23_000),
                ],
                top_speed_kmh: Some(210.0),
                is_pit: i == n,
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn writes_a_valid_pdf_with_one_page_per_40_laps_or_so() {
        let layout: Vec<(f64, f64)> = (0..60)
            .map(|i| {
                let a = i as f64 / 60.0 * std::f64::consts::TAU;
                (5.0 + 0.003 * a.cos(), 45.0 + 0.002 * a.sin())
            })
            .collect();
        for (n, pages) in [(5, 1), (80, 3)] {
            let l = laps(n);
            let pdf = session_pdf(
                &ReportInput {
                    rider: "Zoé (test)",
                    circuit: "Étang",
                    date: Some("2026-12-14"),
                    laps: &l,
                    layout: &layout,
                    logbook: &[("Tyres".into(), "SC1 #2, 2.1 / 1.8 bar".into())],
                    session: None,
                },
                &ReportLabels::default(),
            );
            let s = String::from_utf8_lossy(&pdf);
            assert!(s.starts_with("%PDF-1.4") && s.trim_end().ends_with("%%EOF"));
            assert_eq!(s.matches("/Type /Page ").count(), pages, "{n} laps");
            // the xref offsets point at the objects
            let xref: usize = s
                .rsplit("startxref\n")
                .next()
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert!(pdf[xref..].starts_with(b"xref"));
            // accents in WinAnsi, parentheses escaped
            assert!(s.contains("Zo\\351 \\(test\\)"));
            assert!(s.contains("(LOGBOOK)") && s.contains("SC1 #2"));
        }
    }

    fn session(laps: Vec<Lap>) -> StoredSession {
        StoredSession {
            version: StoredSession::VERSION,
            id: "abc123".into(),
            circuit: "Étang (côté nord)".into(),
            rider: "Zoé".into(),
            date: Some("2026-12-14".into()),
            source: "GPX".into(),
            laps,
            layout: vec![(5.0, 45.0), (5.001, 45.0), (5.001, 45.001)],
            splits: None,
            finish: Some((5.0, 45.0)),
            length_m: Some(320.0),
            notes: "endstream (not really)".into(),
            logbook: None,
            utc_hours: Some((9.5, 10.25)),
        }
    }

    fn pdf_of(s: &StoredSession, attach: bool) -> String {
        let pdf = session_pdf(
            &ReportInput {
                rider: &s.rider,
                circuit: &s.circuit,
                date: s.date.as_deref(),
                laps: &s.laps,
                layout: &s.layout,
                logbook: &[],
                session: attach.then_some(s),
            },
            &ReportLabels::default(),
        );
        // as the browser reads a file as text
        String::from_utf8_lossy(&pdf).into_owned()
    }

    #[test]
    fn a_report_reads_back_its_attached_session() {
        let s = session(laps(60));
        let text = pdf_of(&s, true);
        assert!(text.contains("/EmbeddedFiles"));
        assert_eq!(read_report(&text), Some(ReadReport::Attached(s)));
    }

    #[test]
    fn an_older_report_reads_back_from_its_lap_table() {
        let s = session(laps(60)); // two pages
        let Some(ReadReport::Table(t)) = read_report(&pdf_of(&s, false)) else {
            panic!("not read");
        };
        assert_eq!(
            (t.rider.as_str(), t.circuit.as_str()),
            ("Zoé", "Étang (côté nord)")
        );
        assert_eq!(t.date.as_deref(), Some("2026-12-14"));
        assert_eq!(t.laps.len(), 60);
        for (a, b) in t.laps.iter().zip(&s.laps) {
            assert_eq!(a.lap_number, b.lap_number);
            assert_eq!(a.lap_time_ms, b.lap_time_ms);
            assert_eq!(a.sectors_ms, b.sectors_ms);
            assert_eq!(a.top_speed_kmh, b.top_speed_kmh);
            assert_eq!(a.is_pit, b.is_pit, "lap {}", a.lap_number);
        }
        assert!(t.layout.is_empty() && t.id.is_empty());
    }

    #[test]
    fn other_files_are_not_reports() {
        assert_eq!(read_report("Lap,Time\n1,1:53.4"), None);
        assert_eq!(read_report("%PDF-1.7\n1 0 obj << >> endobj"), None);
    }

    #[test]
    fn ideal_lap_sums_the_best_sectors_of_timed_laps() {
        let l = laps(4);
        // lap 4 is a pit lap: its sectors are left out
        assert_eq!(ideal_ms(&l), Some(20_001 + 25_000 + (22_000 - 3) + 23_000));
    }
}
