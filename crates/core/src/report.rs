//! Session report as a PDF: a summary, the circuit drawn from the best lap's
//! trace, and the table of laps with sectors. Written by hand (PDF 1.4, the
//! standard Helvetica fonts, no embedded font), so it runs in the browser
//! without any dependency: the phone and the pits' laptop make it locally.

use crate::{Lap, fmt_lap};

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
    write_pdf(&pages)
}

/// Objects: 1 catalog, 2 pages, 3-4 fonts, then (page, content) pairs.
fn write_pdf(pages: &[Page]) -> Vec<u8> {
    let mut objs: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 5 + 2 * i))
        .collect();
    objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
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

    #[test]
    fn ideal_lap_sums_the_best_sectors_of_timed_laps() {
        let l = laps(4);
        // lap 4 is a pit lap: its sectors are left out
        assert_eq!(ideal_ms(&l), Some(20_001 + 25_000 + (22_000 - 3) + 23_000));
    }
}
