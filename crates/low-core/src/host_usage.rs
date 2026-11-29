//! The host's usage history (`usage.*` in the protocol, the Usage screen): the store and
//! the price book behind [`Host::usage_summary`], [`Host::usage_records`],
//! [`Host::usage_export`], [`Host::usage_prices`] and [`Host::update_prices`].
//!
//! Titles from the session index and project names from the project list are joined
//! here, since the ledger never holds a title. Each call reads files, so it runs off the
//! async threads. Nothing here runs on its own: no timer, no polling, and the one network
//! request ([`fetch_prices`]) is made only when "Check for latest prices" asks for it.

use crate::config::Paths;
use crate::host::{Host, HostError};
use crate::pricing::{FETCH_LIMIT, PRICES_URL, PriceBook, PriceTable, UpdatePricesError};
use low_types::{
    PriceList, PriceOrigin, PricesUpdated, Project, UsageExportParams, UsageExported, UsageGroup,
    UsagePage, UsageQuery, UsageRecordsQuery, UsageRow, UsageSummary,
};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How long "Check for latest prices" waits for LOW's price table.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

impl Host {
    /// The price book as config.toml and a fetched table make it now, with the problems
    /// of the user's rows.
    pub fn price_book(&self) -> (Arc<PriceBook>, Vec<String>) {
        PriceBook::load(&self.config(), self.paths())
    }

    /// `usage.summary`, with project names on project rows and titles on session rows.
    pub async fn usage_summary(&self, q: UsageQuery) -> Result<UsageSummary, HostError> {
        let (store, (book, _)) = (self.usage_store(), self.price_book());
        let today = crate::usage::today();
        let (group, by) = (q.group, q.series_by);
        let mut s = blocking(move || store.summary(&q, &book, &today))
            .await
            .map_err(|e| match e {
                // As the bridge words a bad request: the method, then what is wrong.
                HostError::Invalid(m) => HostError::Invalid(format!("usage.summary: {m}")),
                e => e,
            })?;
        if by == Some(low_types::SeriesBy::Project) {
            let projects = self.projects();
            for g in &mut s.series_groups {
                if let Some(p) = project_at(&projects, &g.key) {
                    g.label = p.name.clone();
                }
            }
        }
        match group {
            UsageGroup::Project => {
                let projects = self.projects();
                for r in &mut s.rows {
                    if let Some(p) = project_at(&projects, &r.key) {
                        r.label = p.name.clone();
                    }
                }
            }
            UsageGroup::Session => {
                let mut join = Join::new(self);
                for r in &mut s.rows {
                    join.session(r);
                }
            }
            _ => {}
        }
        Ok(s)
    }

    /// `usage.records`, with the session's title, project and log on its row.
    pub async fn usage_records(&self, q: UsageRecordsQuery) -> Result<UsagePage, HostError> {
        let store = self.usage_store();
        let mut page = blocking(move || store.records(&q)).await?;
        if let Some(row) = page.session.as_mut() {
            Join::new(self).session(row);
        }
        Ok(page)
    }

    /// `usage.export`: write the rows or records of `p.query` to `p.path`.
    pub async fn usage_export(&self, p: UsageExportParams) -> Result<UsageExported, HostError> {
        let (store, (book, _)) = (self.usage_store(), self.price_book());
        let today = crate::usage::today();
        blocking(move || {
            let cannot = |e: std::io::Error| {
                std::io::Error::new(e.kind(), format!("cannot write {}: {e}", p.path))
            };
            // Written beside the target and renamed at the end, so a bad query or a failed
            // write leaves no file behind and never cuts an existing one.
            let part = format!("{}.part", p.path);
            let write = || -> std::io::Result<(u64, u64)> {
                let file = std::fs::File::create(&part).map_err(cannot)?;
                let mut out = std::io::BufWriter::new(file);
                let rows = store.export(&p.query, p.what, p.format, &mut out, &book, &today);
                let rows = rows.map_err(|e| match e.kind() {
                    std::io::ErrorKind::InvalidInput => e,
                    _ => cannot(e),
                })?;
                let file = out.into_inner().map_err(|e| cannot(e.into_error()))?;
                let bytes = file.metadata()?.len();
                drop(file);
                std::fs::rename(&part, &p.path).map_err(cannot)?;
                Ok((rows, bytes))
            };
            let (rows, bytes) = write().inspect_err(|_| {
                let _ = std::fs::remove_file(&part);
            })?;
            Ok(UsageExported {
                path: p.path,
                rows,
                bytes,
            })
        })
        .await
    }

    /// `usage.prices`: every row of the book and the problems of the user's.
    pub fn usage_prices(&self) -> PriceList {
        let (book, problems) = self.price_book();
        let mut list = book.list(problems);
        list.can_update = self.prices_address().is_some();
        list
    }

    /// Where "Check for latest prices" asks; `None` while this build has no address.
    pub fn prices_address(&self) -> Option<String> {
        self.prices_url().or(PRICES_URL.map(str::to_string))
    }

    /// `usage.update_prices`: one GET of the prices address, only when the user asks; the
    /// answer is checked like the shipped table and saved as the fetched layer
    /// ([`crate::pricing::save_fetched`]). Without an address it is `NotConfigured`, as it
    /// stays while [`PRICES_URL`] is `None`. Past costs never change.
    pub async fn update_prices(&self) -> Result<PricesUpdated, UpdatePricesError> {
        let url = self
            .prices_address()
            .ok_or(UpdatePricesError::NotConfigured)?;
        let (book, _) = self.price_book();
        fetch_prices(self.paths(), &url, book.table()).await
    }
}

/// The project LOW lists at `path`.
fn project_at<'a>(projects: &'a [Project], path: &str) -> Option<&'a Project> {
    let path = Path::new(path);
    projects.iter().find(|p| p.path == path)
}

/// Titles, project ids and logs for session rows, reading each project's sessions once.
struct Join<'a> {
    host: &'a Host,
    projects: Vec<Project>,
    /// Project id → its sessions (archived ones too): id → title.
    titles: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
}

impl<'a> Join<'a> {
    fn new(host: &'a Host) -> Join<'a> {
        Join {
            host,
            projects: host.projects(),
            titles: Default::default(),
        }
    }

    fn session(&mut self, row: &mut UsageRow) {
        if row.key.is_empty() {
            return;
        }
        let folder = row.project.clone().unwrap_or_default();
        let log = self
            .host
            .paths()
            .sessions_dir()
            .join(crate::engine::project_key(Path::new(&folder)))
            .join(format!("{}.jsonl", row.key));
        row.has_log = Some(!folder.is_empty() && log.is_file());
        let Some(p) = project_at(&self.projects, &folder) else {
            return;
        };
        row.project_id = Some(p.id.0.clone());
        let host = self.host;
        let titles = self.titles.entry(p.id.0.clone()).or_insert_with(|| {
            host.sessions(&p.id)
                .into_iter()
                .chain(host.sessions_archived(&p.id))
                .map(|m| (m.id.0, m.title))
                .collect()
        });
        if let Some(t) = titles.get(&row.key).filter(|t| !t.trim().is_empty()) {
            row.label = t.clone();
        }
    }
}

/// Ask `url` for LOW's price table: one GET with `User-Agent: low` and nothing else of
/// this computer, no redirect, at most [`FETCH_TIMEOUT`] and [`FETCH_LIMIT`] bytes. The
/// answer must pass the shipped table's checks and be no older than it; it is then saved
/// as the fetched layer, and what it changes against `in_use` (the table in use for
/// LOW's own rows) is returned. Nothing is changed when it fails. `low usage prices
/// --update` and [`Host::update_prices`] share it.
pub async fn fetch_prices(
    paths: &Paths,
    url: &str,
    in_use: &PriceTable,
) -> Result<PricesUpdated, UpdatePricesError> {
    use UpdatePricesError::{Invalid, Offline};
    low_providers::http::install_crypto();
    let client = reqwest::Client::builder()
        .user_agent(crate::update::USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(FETCH_TIMEOUT)
        .build()
        .map_err(|e| Offline(e.to_string()))?;
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| Offline(reason(&e)))?;
    let status = resp.status();
    if status.is_redirection() {
        return Err(Offline("the prices page sent LOW somewhere else".into()));
    }
    if !status.is_success() {
        return Err(Offline(format!(
            "the prices page answered {}",
            status.as_u16()
        )));
    }
    let too_big = || Invalid(format!("the table is over {} KB", FETCH_LIMIT / 1024));
    if resp
        .content_length()
        .is_some_and(|n| n > FETCH_LIMIT as u64)
    {
        return Err(too_big());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| Offline(reason(&e)))? {
        body.extend_from_slice(&chunk);
        if body.len() > FETCH_LIMIT {
            return Err(too_big());
        }
    }
    let text = String::from_utf8(body).map_err(|_| Invalid("the table is not text".into()))?;
    let shipped = &PriceBook::shipped().table().version;
    let parsed = PriceTable::parse(&text).map_err(Invalid)?;
    if parsed.version < *shipped {
        return Err(Invalid(format!(
            "its version {} is older than the prices LOW has ({shipped})",
            parsed.version
        )));
    }
    let table = crate::pricing::save_fetched(paths, &text).map_err(Invalid)?;
    Ok(in_use.diff(&table))
}

/// A request's failure in a few words, without the address.
fn reason(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "operation timed out".into()
    } else if e.is_connect() {
        "could not connect".into()
    } else {
        let mut s = e.to_string();
        if let Some(u) = e.url() {
            s = s.replace(&format!(" for url ({u})"), "");
        }
        s
    }
}

/// `low usage prices --format toml`: every row in lookup order as `[[prices]]` rows that
/// config.toml accepts, under a comment naming where each came from.
pub fn prices_toml(book: &PriceBook) -> String {
    #[derive(serde::Serialize)]
    struct Rows {
        prices: Vec<crate::config::PriceEntry>,
    }
    let info = book.info();
    let mut out = format!(
        "# LOW's prices, per million tokens in {}. Version {}{}.\n",
        info.currency,
        info.version,
        info.updated
            .map(|u| format!(", updated {u}"))
            .unwrap_or_default()
    );
    let rows = book.rows();
    for (origin, words) in [
        (PriceOrigin::User, "Yours, from config.toml"),
        (
            PriceOrigin::Fetched,
            "Fetched with \"Check for latest prices\"",
        ),
        (PriceOrigin::Shipped, "Shipped with LOW"),
        (PriceOrigin::Fixed, "Fixed"),
    ] {
        let prices: Vec<_> = rows
            .iter()
            .filter(|r| r.origin == origin)
            .map(entry_of)
            .collect();
        if prices.is_empty() {
            continue;
        }
        let text = toml::to_string(&Rows { prices }).unwrap_or_default();
        out.push_str(&format!("\n# {words}\n{text}"));
    }
    out
}

fn entry_of(r: &low_types::PriceRow) -> crate::config::PriceEntry {
    let rate = &r.rate;
    crate::config::PriceEntry {
        provider: r.provider.clone(),
        model: r.model.clone(),
        input: rate.input,
        output: rate.output,
        cache_read: rate.cache_read,
        cache_write: rate.cache_write,
        cache_write_long: rate.cache_write_long,
        reasoning: rate.reasoning,
        max_prompt: rate.max_prompt,
        as_of: rate.as_of.clone(),
        source: r.source.clone(),
        tier: rate
            .tiers
            .iter()
            .map(|t| crate::config::PriceTierEntry {
                above: t.above,
                input: t.input,
                output: t.output,
                cache_read: t.cache_read,
                cache_write: t.cache_write,
                cache_write_long: t.cache_write_long,
                reasoning: t.reasoning,
            })
            .collect(),
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, HostError> {
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidInput => {
            Err(HostError::Invalid(e.to_string()))
        }
        Ok(Err(e)) => Err(HostError::Io(e)),
        Err(e) => Err(HostError::Io(std::io::Error::other(e.to_string()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{Response, serve};

    fn paths(tag: &str) -> (std::path::PathBuf, Paths) {
        let home = crate::tools::testutil::tempdir(tag);
        let h = home.clone();
        (
            home,
            Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None),
        )
    }

    fn newer_table() -> String {
        let shipped = crate::pricing::SHIPPED;
        shipped
            .replace("version = \"2026-11-29\"", "version = \"2026-12-15\"")
            .replacen("input = 4.0", "input = 4.5", 1)
    }

    #[tokio::test]
    async fn prices_are_fetched_once_checked_and_saved() {
        let (home, paths) = paths("fetch-prices");
        let body = newer_table();
        assert_ne!(body, crate::pricing::SHIPPED, "the table changed");
        let server = serve(move |_| Response::new(200, body.clone())).await;
        let url = format!("{}/prices.toml", server.url);
        let shipped = PriceBook::shipped().table().clone();
        let got = fetch_prices(&paths, &url, &shipped).await.unwrap();
        assert_eq!(got.changed, 1, "{got:?}");
        let seen = server.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].header("user-agent"), Some("low"));
        assert!(seen[0].header("cookie").is_none());
        assert!(crate::pricing::fetched_path(&paths).is_file());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_bad_or_older_table_changes_nothing() {
        let (home, paths) = paths("fetch-bad");
        let shipped = PriceBook::shipped().table().clone();
        let undated = newer_table().replacen("as_of = \"2026-11-29\"\n", "", 1);
        for (body, why) in [
            ("not = [toml".to_string(), "TOML"),
            (undated, "as_of"),
            (
                crate::pricing::SHIPPED
                    .replace("version = \"2026-11-29\"", "version = \"2026-01-01\""),
                "older",
            ),
            ("x".repeat(FETCH_LIMIT + 1), "KB"),
        ] {
            let server = serve(move |_| Response::new(200, body.clone())).await;
            let e = fetch_prices(&paths, &server.url, &shipped)
                .await
                .unwrap_err();
            assert!(matches!(e, UpdatePricesError::Invalid(_)), "{why}: {e}");
            assert!(!crate::pricing::fetched_path(&paths).exists(), "{why}");
        }
        let server = serve(|_| Response::status(503)).await;
        let e = fetch_prices(&paths, &server.url, &shipped)
            .await
            .unwrap_err();
        assert_eq!(
            e.to_string(),
            "could not reach the prices page: the prices page answered 503"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_prices_as_toml_are_rows_config_toml_accepts() {
        let text = prices_toml(PriceBook::shipped());
        assert!(text.contains("# Shipped with LOW"), "{text}");
        #[derive(serde::Deserialize)]
        struct Rows {
            prices: Vec<crate::config::PriceEntry>,
        }
        let rows: Rows = toml::from_str(&text).unwrap();
        assert_eq!(rows.prices.len(), PriceBook::shipped().rows().len());
        let haiku = rows
            .prices
            .iter()
            .find(|p| p.model == "claude-haiku-5-5")
            .unwrap();
        assert_eq!(haiku.tier.len(), 1);
    }
}
