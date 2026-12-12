//! Client for the results API behind motogp.com (PulseLive). Not an official
//! public API: endpoints and fields may change without notice.

use anyhow::{Context, anyhow};
use serde_json::Value;

const BASE_URL: &str = "https://api.motogp.pulselive.com/motogp/v1";

pub struct Client {
    http: reqwest::blocking::Client,
}

impl Client {
    pub fn new() -> anyhow::Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .user_agent(concat!("motogp-stints/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self { http })
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> anyhow::Result<Value> {
        let url = format!("{BASE_URL}/{path}");
        self.http
            .get(&url)
            .query(query)
            .send()
            .and_then(|r| r.error_for_status())
            .with_context(|| format!("GET {url}"))?
            .json()
            .with_context(|| format!("decoding {url}"))
    }

    pub fn season(&self, year: u32) -> anyhow::Result<Value> {
        let seasons = self.get("results/seasons", &[])?;
        seasons
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|s| s["year"].as_u64() == Some(year as u64))
                    .cloned()
            })
            .ok_or_else(|| anyhow!("season {year} not found"))
    }

    /// `motogp` -> the category named `MotoGP™`.
    pub fn category(&self, season_id: &str, name: &str) -> anyhow::Result<Value> {
        let wanted = match name.to_lowercase().as_str() {
            "motogp" => "MotoGP™",
            "moto2" => "Moto2™",
            "moto3" => "Moto3™",
            "motoe" => "MotoE™",
            other => return Err(anyhow!("unknown category {other}")),
        };
        let cats = self.get("results/categories", &[("seasonUuid", season_id)])?;
        cats.as_array()
            .and_then(|a| a.iter().find(|c| c["name"] == wanted).cloned())
            .ok_or_else(|| anyhow!("category {name} not found"))
    }

    pub fn finished_events(&self, season_id: &str) -> anyhow::Result<Vec<Value>> {
        let ev = self.get(
            "results/events",
            &[("seasonUuid", season_id), ("isFinished", "true")],
        )?;
        Ok(ev.as_array().cloned().unwrap_or_default())
    }

    pub fn sessions(&self, event_id: &str, category_id: &str) -> anyhow::Result<Vec<Value>> {
        let s = self.get(
            "results/sessions",
            &[("eventUuid", event_id), ("categoryUuid", category_id)],
        )?;
        Ok(s.as_array().cloned().unwrap_or_default())
    }

    /// Rider number -> team name, from the session classification.
    pub fn teams(
        &self,
        session_id: &str,
    ) -> anyhow::Result<std::collections::HashMap<u32, String>> {
        let c = self.get(
            &format!("results/session/{session_id}/classification"),
            &[("test", "false")],
        )?;
        Ok(c["classification"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let n = row["rider"]["number"].as_u64()? as u32;
                Some((
                    n,
                    row["team"]["name"].as_str().unwrap_or_default().to_string(),
                ))
            })
            .collect())
    }

    pub fn download(&self, url: &str, dest: &std::path::Path) -> anyhow::Result<()> {
        let bytes = self.http.get(url).send()?.error_for_status()?.bytes()?;
        anyhow::ensure!(bytes.starts_with(b"%PDF"), "{url} is not a PDF");
        std::fs::write(dest, &bytes)?;
        Ok(())
    }
}

/// `RAC`, `SPR`, `Q2`, `FP1`... from a session object.
pub fn session_kind(s: &Value) -> String {
    let t = s["type"].as_str().unwrap_or("?");
    match s["number"].as_u64() {
        Some(n) if n > 0 => format!("{t}{n}"),
        _ => t.to_string(),
    }
}

pub fn analysis_url(s: &Value) -> Option<String> {
    s["session_files"]["analysis"]["url"]
        .as_str()
        .map(String::from)
}
