//! Circuit geometry: a closed polyline in metres, walked by distance.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub name: String,
    /// Planar points in metres (x east, y north), starting at the finish line
    /// (approximately: the open layout files don't mark it).
    pub points: Vec<(f64, f64)>,
    /// Cumulative distance at each point, same length as `points`.
    pub cumulative: Vec<f64>,
    pub length_m: f64,
    /// Projection origin `(lon, lat)` in degrees, to place GPS fixes.
    #[serde(default)]
    pub origin: (f64, f64),
}

impl Track {
    /// Inverse of [`Track::to_xy`].
    pub fn to_lon_lat(&self, p: (f64, f64)) -> (f64, f64) {
        const R: f64 = 6_371_000.0;
        let k = self.origin.1.to_radians().cos();
        (
            self.origin.0 + (p.0 / (R * k)).to_degrees(),
            self.origin.1 + (p.1 / R).to_degrees(),
        )
    }

    /// Projects WGS84 `(lon, lat)` points around their centroid
    /// (equirectangular: plenty accurate over a few kilometres).
    pub fn from_lon_lat(id: &str, name: &str, lon_lat: &[(f64, f64)]) -> Self {
        let n = lon_lat.len().max(1) as f64;
        let lat0 = lon_lat.iter().map(|p| p.1).sum::<f64>() / n;
        let lon0 = lon_lat.iter().map(|p| p.0).sum::<f64>() / n;
        const R: f64 = 6_371_000.0;
        let k = lat0.to_radians().cos();
        let origin = (lon0, lat0);
        let mut points: Vec<(f64, f64)> = lon_lat
            .iter()
            .map(|(lon, lat)| {
                (
                    (lon - lon0).to_radians() * R * k,
                    (lat - lat0).to_radians() * R,
                )
            })
            .collect();
        // Close the loop if the file doesn't.
        if let (Some(&a), Some(&b)) = (points.first(), points.last())
            && a != b
        {
            points.push(a);
        }
        let mut cumulative = Vec::with_capacity(points.len());
        let mut d = 0.0;
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                let q = points[i - 1];
                d += ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
            }
            cumulative.push(d);
        }
        Self {
            id: id.into(),
            name: name.into(),
            points,
            cumulative,
            length_m: d,
            origin,
        }
    }

    /// Planar metres for a WGS84 point, in the same frame as `points`.
    pub fn to_xy(&self, lon: f64, lat: f64) -> (f64, f64) {
        const R: f64 = 6_371_000.0;
        let k = self.origin.1.to_radians().cos();
        (
            (lon - self.origin.0).to_radians() * R * k,
            (lat - self.origin.1).to_radians() * R,
        )
    }

    /// Lap fraction of the closest point on the line, and the distance to it
    /// in metres (to reject fixes far from the track, e.g. in the paddock).
    pub fn project(&self, p: (f64, f64)) -> (f64, f64) {
        let mut best = (0.0, f64::MAX);
        for i in 1..self.points.len() {
            let (a, b) = (self.points[i - 1], self.points[i]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = (a.0 + dx * t, a.1 + dy * t);
            let d = ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
            if d < best.1 {
                let along = self.cumulative[i - 1] + t * len2.sqrt();
                best = ((along / self.length_m).rem_euclid(1.0), d);
            }
        }
        best
    }

    /// Point at `fraction` of a lap (0 = finish line, wraps around).
    pub fn point_at(&self, fraction: f64) -> (f64, f64) {
        if self.points.len() < 2 || self.length_m <= 0.0 {
            return self.points.first().copied().unwrap_or((0.0, 0.0));
        }
        let target = fraction.rem_euclid(1.0) * self.length_m;
        let i = self
            .cumulative
            .partition_point(|&c| c <= target)
            .clamp(1, self.points.len() - 1);
        let (c0, c1) = (self.cumulative[i - 1], self.cumulative[i]);
        let t = if c1 > c0 {
            (target - c0) / (c1 - c0)
        } else {
            0.0
        };
        let (a, b) = (self.points[i - 1], self.points[i]);
        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
    }

    /// Points between two lap fractions, for drawing one sector.
    pub fn slice(&self, from: f64, to: f64) -> Vec<(f64, f64)> {
        let (a, b) = (from * self.length_m, to * self.length_m);
        let mut out = vec![self.point_at(from)];
        out.extend(
            self.points
                .iter()
                .zip(&self.cumulative)
                .filter(|(_, c)| **c > a && **c < b)
                .map(|(p, _)| *p),
        );
        out.push(self.point_at(to));
        out
    }

    /// (min_x, min_y, max_x, max_y)
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        self.points
            .iter()
            .fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| {
                (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Track {
        // ~111 m sides near the equator
        Track::from_lon_lat(
            "sq",
            "Square",
            &[(0.0, 0.0), (0.001, 0.0), (0.001, 0.001), (0.0, 0.001)],
        )
    }

    #[test]
    fn closes_loop_and_measures() {
        let t = square();
        assert_eq!(t.points.len(), 5);
        assert!((t.length_m - 4.0 * 111.19).abs() < 1.0, "{}", t.length_m);
    }

    #[test]
    fn gps_fix_projects_onto_the_line() {
        let t = square();
        // a point 3 m off the middle of the second side
        let p = t.to_xy(0.001 + 0.000027, 0.0005);
        let (f, d) = t.project(p);
        assert!((f - 0.375).abs() < 0.002, "{f}");
        assert!((d - 3.0).abs() < 0.2, "{d}");
    }

    #[test]
    fn point_at_walks_by_distance() {
        let t = square();
        let p0 = t.point_at(0.0);
        let half = t.point_at(0.5);
        assert!((half.0 - (p0.0 + 111.19)).abs() < 0.5 && (half.1 - (p0.1 + 111.19)).abs() < 0.5);
        assert_eq!(t.point_at(1.0), t.point_at(0.0));
        assert_eq!(t.slice(0.0, 0.2).len(), 2);
        assert_eq!(t.slice(0.1, 0.6).len(), 4);
    }
}
