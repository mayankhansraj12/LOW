//! The price book: what a request costs, per million tokens in USD.
//!
//! Rows come from three tables, looked up in this order after a fixed rate
//! (`EngineConfig.pricing`, for tests and embedders):
//!
//! 1. `[[prices]]` in config.toml whose `provider` is the provider's own name;
//! 2. `[[prices]]` whose `provider` is the provider's type (`anthropic`, `openai`, ...);
//! 3. a fetched table (`<state>/usage/prices-fetched.toml`, "Check for latest prices"),
//!    by type, when it is newer than the shipped one;
//! 4. the table LOW was built with (`prices.toml`), by type.
//!
//! Within a table the served model's exact id wins, then the requested id's, then the
//! longest `*` prefix of each. Nothing matching is no price: never a family default.

use crate::config::{Config, Paths, PriceEntry, PriceTierEntry, ProviderType};
use low_types::{
    Billing, ModelRef, PriceList, PriceOrigin, PriceRow, PricesInfo, PricesUpdated, ProviderKind,
    Rate, RateTier,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// Where "Check for latest prices" asks for a newer `prices.toml`: the file in LOW's own
/// repository. `None` until the project has a public address (as
/// [`crate::update::RELEASES_API`]); until then the action is disabled and nothing is ever
/// fetched.
pub const PRICES_URL: Option<&str> = None;

/// The table LOW was built with.
pub const SHIPPED: &str = include_str!("prices.toml");

/// Model ids LOW can select that the shipped table leaves out on purpose, because their
/// price is not confirmed on the provider's page: they show "no price".
pub const UNPRICED: &[&str] = &[
    // Anthropic fallback ids, never in the picker.
    "claude-opus-5",
    "claude-fable-5-1",
    // Not on OpenAI's price page.
    "o4-mini",
];

/// The longest a fetched table may be.
pub const FETCH_LIMIT: usize = 256 * 1024;

/// A price table: `prices.toml`, or a fetched copy of it. Unknown keys are refused.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceTable {
    /// The date of the newest row.
    pub version: String,
    /// `USD`, the only value this version accepts.
    pub currency: String,
    #[serde(default)]
    pub prices: Vec<PriceEntry>,
}

impl PriceTable {
    /// Parse a table strictly: the TOML, its currency and every row. A fetched table must
    /// also pass [`PriceTable::check_dated`].
    pub fn parse(text: &str) -> Result<PriceTable, String> {
        let t: PriceTable = toml::from_str(text).map_err(|e| e.to_string())?;
        if t.currency != "USD" {
            return Err(format!(
                "the currency is `{}`; only USD is supported",
                t.currency
            ));
        }
        if !is_date(&t.version) {
            return Err(format!("the version `{}` is not a date", t.version));
        }
        let mut seen = std::collections::BTreeSet::new();
        for (i, e) in t.prices.iter().enumerate() {
            check_row(e).map_err(|why| format!("{}: {why}", row_name(i, e)))?;
            if !seen.insert((e.provider.as_str(), e.model.as_str())) {
                return Err(format!("{}: listed twice", row_name(i, e)));
            }
        }
        Ok(t)
    }

    /// Every row says when its page was read and which page: shipped and fetched tables.
    pub fn check_dated(&self) -> Result<(), String> {
        for (i, e) in self.prices.iter().enumerate() {
            if e.as_of.is_none() {
                return Err(format!("{}: no `as_of`", row_name(i, e)));
            }
            if e.source
                .as_deref()
                .is_none_or(|s| !s.starts_with("https://"))
            {
                return Err(format!("{}: no `source` page", row_name(i, e)));
            }
        }
        Ok(())
    }

    /// The newest `as_of` of its rows.
    pub fn newest_as_of(&self) -> Option<&str> {
        self.prices.iter().filter_map(|e| e.as_of.as_deref()).max()
    }

    /// What `newer` changes against this table: rows whose numbers changed, rows it adds
    /// and rows it drops, by provider and model.
    pub fn diff(&self, newer: &PriceTable) -> PricesUpdated {
        let key = |e: &PriceEntry| (e.provider.clone(), e.model.clone());
        let old: BTreeMap<_, _> = self.prices.iter().map(|e| (key(e), e)).collect();
        let new: BTreeMap<_, _> = newer.prices.iter().map(|e| (key(e), e)).collect();
        let mut u = PricesUpdated {
            as_of: newer.newest_as_of().unwrap_or(&newer.version).to_string(),
            ..Default::default()
        };
        for (k, e) in &new {
            match old.get(k) {
                None => u.added += 1,
                Some(o) if !same_numbers(o, e) => u.changed += 1,
                Some(_) => {}
            }
        }
        u.removed = old.keys().filter(|k| !new.contains_key(*k)).count() as u32;
        u
    }
}

fn same_numbers(a: &PriceEntry, b: &PriceEntry) -> bool {
    let strip = |e: &PriceEntry| PriceEntry {
        as_of: None,
        source: None,
        ..e.clone()
    };
    strip(a) == strip(b)
}

fn row_name(i: usize, e: &PriceEntry) -> String {
    format!("price row {} ({}/{})", i + 1, e.provider, e.model)
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// What is wrong with a row, beyond its TOML types: a negative or non-finite number, an
/// empty name, a `*` anywhere but at the end, an undated `as_of`, overlapping tiers.
pub fn check_row(e: &PriceEntry) -> Result<(), String> {
    if e.provider.trim().is_empty() {
        return Err("`provider` is empty".into());
    }
    let m = e.model.trim();
    if m.is_empty() || m == "*" {
        return Err("`model` names no model".into());
    }
    if m.chars().rev().skip(1).any(|c| c == '*') {
        return Err("`*` may only end `model`".into());
    }
    let num = |name: &str, v: Option<f64>| match v {
        Some(x) if !x.is_finite() => Err(format!("`{name}` is not a number")),
        Some(x) if x < 0.0 => Err(format!("`{name}` is negative")),
        _ => Ok(()),
    };
    let nums = |input: f64,
                output: f64,
                cr: Option<f64>,
                cw: Option<f64>,
                cwl: Option<f64>,
                rs: Option<f64>| {
        num("input", Some(input))?;
        num("output", Some(output))?;
        num("cache_read", cr)?;
        num("cache_write", cw)?;
        num("cache_write_long", cwl)?;
        num("reasoning", rs)
    };
    nums(
        e.input,
        e.output,
        e.cache_read,
        e.cache_write,
        e.cache_write_long,
        e.reasoning,
    )?;
    if e.max_prompt == Some(0) {
        return Err("`max_prompt` is 0".into());
    }
    if let Some(d) = &e.as_of
        && !is_date(d)
    {
        return Err(format!("`as_of` is `{d}`, not a YYYY-MM-DD date"));
    }
    let mut above = Vec::new();
    for t in &e.tier {
        nums(
            t.input,
            t.output,
            t.cache_read,
            t.cache_write,
            t.cache_write_long,
            t.reasoning,
        )
        .map_err(|why| format!("tier above {}: {why}", t.above))?;
        if t.above == 0 || above.contains(&t.above) {
            return Err(format!("tier above {}: another tier starts there", t.above));
        }
        if e.max_prompt.is_some_and(|m| t.above >= m) {
            return Err(format!("tier above {}: past `max_prompt`", t.above));
        }
        above.push(t.above);
    }
    Ok(())
}

fn origin_word(o: PriceOrigin) -> &'static str {
    match o {
        PriceOrigin::Fixed => "fixed",
        PriceOrigin::User => "user",
        PriceOrigin::Fetched => "fetched",
        PriceOrigin::Shipped => "shipped",
    }
}

/// `<origin>:<as_of or undated>:<8 hex of SHA-256 over the row's canonical JSON>`: stable
/// for a row, and different when any of its numbers (or names) is.
pub fn price_id(origin: PriceOrigin, e: &PriceEntry) -> String {
    let canonical = serde_json::to_string(e).expect("a price row always serialises");
    let hash = Sha256::digest(canonical.as_bytes());
    let hex: String = hash[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}:{}:{hex}",
        origin_word(origin),
        e.as_of.as_deref().unwrap_or("undated")
    )
}

/// The rate of a row.
pub fn rate_of(origin: PriceOrigin, e: &PriceEntry) -> Rate {
    let tier = |t: &PriceTierEntry| RateTier {
        above: t.above,
        input: t.input,
        output: t.output,
        cache_read: t.cache_read,
        cache_write: t.cache_write,
        cache_write_long: t.cache_write_long,
        reasoning: t.reasoning,
    };
    let mut tiers: Vec<RateTier> = e.tier.iter().map(tier).collect();
    tiers.sort_by_key(|t| t.above);
    Rate {
        id: price_id(origin, e),
        input: e.input,
        output: e.output,
        cache_read: e.cache_read,
        cache_write: e.cache_write,
        cache_write_long: e.cache_write_long,
        reasoning: e.reasoning,
        as_of: e.as_of.clone(),
        max_prompt: e.max_prompt,
        tiers,
    }
}

/// A fixed rate for tests and embedders (`EngineConfig.pricing`), with a `fixed:` id.
pub fn fixed(input: f64, output: f64) -> Rate {
    let e = PriceEntry {
        provider: "fixed".into(),
        model: "*".into(),
        input,
        output,
        ..Default::default()
    };
    rate_of(PriceOrigin::Fixed, &e)
}

/// The name a provider type has in a price row: config.toml's spelling.
pub fn type_name(ty: ProviderType) -> &'static str {
    match ty {
        ProviderType::OpenaiCompatible => "openai-compatible",
        ProviderType::LlamaServer => "llama-server",
        ProviderType::Ollama => "ollama",
        ProviderType::Openai => "openai",
        ProviderType::Openrouter => "openrouter",
        ProviderType::Venice => "venice",
        ProviderType::Anthropic => "anthropic",
        ProviderType::Chatgpt => "chatgpt",
    }
}

#[derive(Clone, Debug)]
struct Row {
    entry: PriceEntry,
    rate: Rate,
}

impl Row {
    fn new(origin: PriceOrigin, entry: &PriceEntry) -> Row {
        Row {
            rate: rate_of(origin, entry),
            entry: entry.clone(),
        }
    }

    /// How well it matches `id`: `Some(usize::MAX)` exactly, `Some(n)` as a prefix of `n`
    /// characters.
    fn score(&self, id: &str) -> Option<usize> {
        match self.entry.model.strip_suffix('*') {
            Some(prefix) => id.starts_with(prefix).then_some(prefix.len()),
            None => (self.entry.model == id).then_some(usize::MAX),
        }
    }
}

/// The best row of `rows` for `provider` (a name or a type): exact served, exact
/// requested, then the longest prefix of the served id, then of the requested one.
fn pick<'a>(
    rows: impl Iterator<Item = &'a Row> + Clone,
    provider: &str,
    model: &str,
    served: Option<&str>,
) -> Option<&'a Row> {
    let rows = rows.filter(move |r| r.entry.provider == provider);
    let exact = |id: &str| rows.clone().find(|r| r.score(id) == Some(usize::MAX));
    let prefix = |id: &str| {
        rows.clone()
            .filter_map(|r| r.score(id).filter(|s| *s != usize::MAX).map(|s| (s, r)))
            .max_by_key(|(s, _)| *s)
            .map(|(_, r)| r)
    };
    served
        .and_then(exact)
        .or_else(|| exact(model))
        .or_else(|| served.and_then(prefix))
        .or_else(|| prefix(model))
}

/// The resolved prices: the user's rows, a fetched table and the shipped one.
#[derive(Clone, Debug)]
pub struct PriceBook {
    user: Vec<Row>,
    fetched: Vec<Row>,
    shipped: Vec<Row>,
    shipped_table: PriceTable,
    fetched_table: Option<PriceTable>,
    /// The day the fetched table was saved.
    updated: Option<String>,
}

impl PriceBook {
    /// The shipped table alone, parsed once.
    pub fn shipped() -> &'static PriceBook {
        static BOOK: OnceLock<PriceBook> = OnceLock::new();
        BOOK.get_or_init(|| {
            let t = PriceTable::parse(SHIPPED).expect("prices.toml is valid");
            PriceBook {
                shipped: t
                    .prices
                    .iter()
                    .map(|e| Row::new(PriceOrigin::Shipped, e))
                    .collect(),
                shipped_table: t,
                user: Vec::new(),
                fetched: Vec::new(),
                fetched_table: None,
                updated: None,
            }
        })
    }

    /// The shipped table with config.toml's `[[prices]]` rows over it, and one sentence
    /// for each row that is ignored. The fetched layer is empty: see [`PriceBook::load`].
    pub fn for_config(cfg: &Config) -> (Arc<PriceBook>, Vec<String>) {
        let (book, problems) = Self::shipped().clone().with_user(&cfg.prices);
        (Arc::new(book), problems)
    }

    /// [`PriceBook::for_config`], with the fetched table saved in `paths` when there is a
    /// valid one newer than the shipped table.
    pub fn load(cfg: &Config, paths: &Paths) -> (Arc<PriceBook>, Vec<String>) {
        let mut book = Self::shipped().clone();
        if let Some((table, updated)) = load_fetched(paths) {
            book = book.with_fetched(table, updated);
        }
        let (book, problems) = book.with_user(&cfg.prices);
        (Arc::new(book), problems)
    }

    /// This book with `rows` as its user rows; the bad ones are left out and reported.
    pub fn with_user(mut self, rows: &[PriceEntry]) -> (PriceBook, Vec<String>) {
        let mut problems = Vec::new();
        self.user.clear();
        for (i, e) in rows.iter().enumerate() {
            match check_row(e) {
                Ok(()) => self.user.push(Row::new(PriceOrigin::User, e)),
                Err(why) => problems.push(format!(
                    "[[prices]] {}: {why}; it is ignored",
                    row_name(i, e).trim_start_matches("price ")
                )),
            }
        }
        (self, problems)
    }

    /// This book with `table` as its fetched layer, saved on `updated`. A table older than
    /// the shipped one is ignored: the shipped rows are newer.
    pub fn with_fetched(mut self, table: PriceTable, updated: Option<String>) -> PriceBook {
        if table.version < self.shipped_table.version {
            return self;
        }
        self.fetched = table
            .prices
            .iter()
            .map(|e| Row::new(PriceOrigin::Fetched, e))
            .collect();
        self.fetched_table = Some(table);
        self.updated = updated;
        self
    }

    /// The table in use for LOW's own rows: the fetched one when there is one.
    pub fn table(&self) -> &PriceTable {
        self.fetched_table.as_ref().unwrap_or(&self.shipped_table)
    }

    /// The price for `model` of the provider named `provider`, of type `ty`, when the
    /// model that answered was `served`. `None`: no row matches.
    pub fn rate(
        &self,
        provider: &str,
        ty: ProviderType,
        model: &str,
        served: Option<&str>,
    ) -> Option<Rate> {
        let ty = type_name(ty);
        pick(self.user.iter(), provider, model, served)
            .or_else(|| pick(self.user.iter(), ty, model, served))
            .or_else(|| self.by_type(ty, model, served))
            .map(|r| r.rate.clone())
    }

    /// What a ChatGPT plan request would have cost at OpenAI's API price: the `openai`
    /// rows (yours by type, fetched, shipped) for the served model, else the requested one.
    pub fn api_equiv(&self, model: &str, served: Option<&str>) -> Option<Rate> {
        let ty = type_name(ProviderType::Openai);
        pick(self.user.iter(), ty, model, served)
            .or_else(|| self.by_type(ty, model, served))
            .map(|r| r.rate.clone())
    }

    fn by_type(&self, ty: &str, model: &str, served: Option<&str>) -> Option<&Row> {
        pick(self.fetched.iter(), ty, model, served)
            .or_else(|| pick(self.shipped.iter(), ty, model, served))
    }

    /// Every row in lookup order: yours, fetched, shipped (`low usage prices`,
    /// `usage.prices`). Shipped rows stay listed while a fetched table is in use.
    pub fn rows(&self) -> Vec<PriceRow> {
        let row = |origin: PriceOrigin, r: &Row| PriceRow {
            provider: r.entry.provider.clone(),
            model: r.entry.model.clone(),
            origin,
            source: r.entry.source.clone(),
            rate: r.rate.clone(),
        };
        let user = self.user.iter().map(|r| row(PriceOrigin::User, r));
        let fetched = self.fetched.iter().map(|r| row(PriceOrigin::Fetched, r));
        let shipped = self.shipped.iter().map(|r| row(PriceOrigin::Shipped, r));
        user.chain(fetched).chain(shipped).collect()
    }

    /// The price page of the row whose rate has `id`.
    pub fn source_of(&self, id: &str) -> Option<String> {
        self.user
            .iter()
            .chain(&self.fetched)
            .chain(&self.shipped)
            .find(|r| r.rate.id == id)
            .and_then(|r| r.entry.source.clone())
    }

    /// "Prices as of <date>", and whether they were updated.
    pub fn info(&self) -> PricesInfo {
        let t = self.table();
        PricesInfo {
            version: t.version.clone(),
            currency: t.currency.clone(),
            as_of: t.newest_as_of().map(str::to_string),
            updated: self.fetched_table.as_ref().and(self.updated.clone()),
        }
    }

    /// `usage.prices`: every row, with the problems of the user's.
    pub fn list(&self, problems: Vec<String>) -> PriceList {
        let info = self.info();
        PriceList {
            version: info.version,
            currency: info.currency,
            as_of: info.as_of,
            updated: info.updated,
            prices: self.rows(),
            problems,
            can_update: PRICES_URL.is_some(),
        }
    }
}

/// The price of `model`'s requests by the book, the provider's type coming from `cfg`.
pub fn rate_for(
    book: &PriceBook,
    cfg: &Config,
    model: &ModelRef,
    served: Option<&str>,
) -> Option<Rate> {
    let ty = crate::settings::provider_kind(cfg, &model.provider);
    book.rate(&model.provider, ty, &model.model, served)
}

/// Who pays for a session's requests, and the rate they are costed at before the served
/// model is known: a fixed rate (`EngineConfig.pricing`) makes them metered at it; a plan
/// or a local model has none.
pub fn session_price(
    book: &PriceBook,
    cfg: &Config,
    model: &ModelRef,
    kind: ProviderKind,
    fixed: Option<&Rate>,
) -> (Billing, Option<Rate>) {
    if let Some(r) = fixed {
        return (Billing::Metered, Some(r.clone()));
    }
    match billing(cfg, model, kind) {
        Billing::Metered => (Billing::Metered, rate_for(book, cfg, model, None)),
        other => (other, None),
    }
}

/// Who pays for `model`'s requests:
///
/// - a ChatGPT plan: `plan`;
/// - a provider a `[[prices]]` row names: `metered`;
/// - a model on this computer (llama-server, Ollama), the mock, or an OpenAI-compatible
///   server on a loopback address: `local`;
/// - anything else: `metered`.
pub fn billing(cfg: &Config, model: &ModelRef, kind: ProviderKind) -> Billing {
    let ty = crate::settings::provider_kind(cfg, &model.provider);
    if ty == ProviderType::Chatgpt || kind == ProviderKind::OpenAiResponses {
        return Billing::Plan;
    }
    if cfg.prices.iter().any(|p| p.provider == model.provider) {
        return Billing::Metered;
    }
    let loopback = || {
        cfg.providers
            .get(&model.provider)
            .and_then(|p| p.base_url.as_deref())
            .is_some_and(is_loopback)
    };
    if kind.is_local()
        || kind == ProviderKind::Mock
        || (ty == ProviderType::OpenaiCompatible && loopback())
    {
        return Billing::Local;
    }
    Billing::Metered
}

/// `http://127.0.0.1:8080/v1`, `http://localhost:1234`, `http://[::1]:8000`.
fn is_loopback(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Where a fetched table is saved.
pub fn fetched_path(paths: &Paths) -> PathBuf {
    paths.usage_dir().join("prices-fetched.toml")
}

/// The fetched table and the day it was saved, when the file is there and valid.
pub fn load_fetched(paths: &Paths) -> Option<(PriceTable, Option<String>)> {
    let path = fetched_path(paths);
    let text = std::fs::read_to_string(&path).ok()?;
    let table = match PriceTable::parse(&text).and_then(|t| t.check_dated().map(|()| t)) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("ignoring {}: {e}", path.display());
            return None;
        }
    };
    let updated = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| jiff::Timestamp::try_from(t).ok())
        .map(|t| {
            jiff::tz::TimeZone::system()
                .to_datetime(t)
                .date()
                .to_string()
        });
    Some((table, updated))
}

/// Check `text` as a fetched table and save it, replacing the one before. Returns the
/// table; nothing is written when it is refused.
pub fn save_fetched(paths: &Paths, text: &str) -> Result<PriceTable, String> {
    if text.len() > FETCH_LIMIT {
        return Err(format!("the table is over {} KB", FETCH_LIMIT / 1024));
    }
    let table = PriceTable::parse(text)?;
    table.check_dated()?;
    let path = fetched_path(paths);
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(paths.usage_dir())?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)
    };
    write().map_err(|e| format!("cannot save {}: {e}", path.display()))?;
    Ok(table)
}

/// Why "Check for latest prices" failed (`usage.update_prices`'s error kinds).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UpdatePricesError {
    /// The request failed: no network, a timeout, a server error.
    #[error("could not reach the prices page: {0}")]
    Offline(String),
    /// This build has no [`PRICES_URL`].
    #[error("Price updates are not set up in this build.")]
    NotConfigured,
    /// The answer is not a valid table: nothing was changed.
    #[error("the prices page sent a table LOW cannot use: {0}")]
    Invalid(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::Usage;

    fn entry(provider: &str, model: &str, input: f64) -> PriceEntry {
        PriceEntry {
            provider: provider.into(),
            model: model.into(),
            input,
            output: input * 5.0,
            ..Default::default()
        }
    }

    fn cfg_with(prices: Vec<PriceEntry>) -> Config {
        Config {
            prices,
            ..Default::default()
        }
    }

    #[test]
    fn shipped_table_parses_without_duplicates_or_prefixes() {
        let t = PriceTable::parse(SHIPPED).unwrap();
        assert_eq!(t.currency, "USD");
        assert!(!t.prices.is_empty());
        assert!(t.prices.iter().all(|e| !e.model.ends_with('*')));
        assert_eq!(t.newest_as_of(), Some(t.version.as_str()));
        assert_eq!(PriceBook::shipped().rows().len(), t.prices.len());
    }

    #[test]
    fn shipped_rows_have_as_of_and_source() {
        let t = PriceTable::parse(SHIPPED).unwrap();
        t.check_dated().unwrap();
        for e in &t.prices {
            let page = e.source.as_deref().unwrap();
            assert!(
                page == "https://platform.claude.com/docs/en/about-claude/pricing"
                    || page == "https://developers.openai.com/api/docs/pricing",
                "{page}"
            );
        }
    }

    #[test]
    fn every_selectable_claude_id_has_a_row_or_is_listed_unpriced() {
        let book = PriceBook::shipped();
        let ids = low_providers::anthropic::models()
            .into_iter()
            .map(|m| m.id)
            .chain(low_providers::anthropic::FALLBACK_MODELS.map(String::from));
        for id in ids {
            let priced = book
                .rate("anthropic", ProviderType::Anthropic, &id, None)
                .is_some();
            let listed = UNPRICED.contains(&id.as_str());
            assert!(priced != listed, "{id}: priced {priced}, listed {listed}");
        }
        assert!(UNPRICED.contains(&"claude-opus-5"));
        assert!(UNPRICED.contains(&"claude-fable-5-1"));
    }

    #[test]
    fn openai_rows_unprice_long_prompts() {
        let book = PriceBook::shipped();
        for row in book.rows().iter().filter(|r| r.provider == "openai") {
            assert_eq!(row.rate.max_prompt, Some(272_000), "{}", row.model);
        }
        let r = book
            .rate("openai", ProviderType::Openai, "gpt-6.2-sol", None)
            .unwrap();
        let mut u = Usage {
            input: 1_000,
            cache_read: 271_000,
            output: 1_000,
            ..Default::default()
        };
        assert!(r.cost(&u).is_some());
        u.input += 1;
        assert_eq!(r.cost(&u), None);
    }

    #[test]
    fn shipped_numbers_price_a_request() {
        let book = PriceBook::shipped();
        let opus = book
            .rate(
                "anthropic",
                ProviderType::Anthropic,
                "claude-opus-5-5",
                None,
            )
            .unwrap();
        let u = Usage {
            web_searches: 0,
            cache_write_reported: None,
            input: 1_000_000,
            cache_read: 1_000_000,
            cache_write: 1_000_000,
            cache_write_long: Some(500_000),
            output: 1_000_000,
            reasoning: Some(10),
        };
        let c = opus.cost(&u).unwrap();
        assert!((c - (4.0 + 0.2 + 2.5 + 4.0 + 20.0)).abs() < 1e-9, "{c}");
        // Haiku's tier covers the whole request above 100,000 prompt tokens.
        let haiku = book
            .rate(
                "anthropic",
                ProviderType::Anthropic,
                "claude-haiku-5-5",
                None,
            )
            .unwrap();
        let small = Usage {
            input: 100_000,
            output: 1_000_000,
            ..Default::default()
        };
        let big = Usage {
            input: 100_001,
            ..small.clone()
        };
        assert!((haiku.cost(&small).unwrap() - (0.01 + 0.5)).abs() < 1e-9);
        assert!((haiku.cost(&big).unwrap() - (100_001.0 * 0.5 / 1e6 + 2.5)).abs() < 1e-9);
    }

    #[test]
    fn lookup_goes_name_type_fetched_shipped_and_served_before_requested() {
        let cfg = cfg_with(vec![
            entry("work", "claude-opus-5-5", 1.0),
            entry("anthropic", "claude-opus-5-5", 2.0),
            entry("anthropic", "claude-*", 3.0),
            entry("anthropic", "claude-son*", 4.0),
        ]);
        let (book, problems) = PriceBook::for_config(&cfg);
        assert!(problems.is_empty(), "{problems:?}");
        let input = |p: &str, m: &str, served: Option<&str>| {
            book.rate(p, ProviderType::Anthropic, m, served)
                .map(|r| r.input)
        };
        assert_eq!(input("work", "claude-opus-5-5", None), Some(1.0));
        assert_eq!(input("anthropic", "claude-opus-5-5", None), Some(2.0));
        // Served before requested, exact before prefix, longest prefix first.
        assert_eq!(
            input("anthropic", "claude-x", Some("claude-opus-5-5")),
            Some(2.0)
        );
        assert_eq!(input("anthropic", "claude-sonnet-9", None), Some(4.0));
        assert_eq!(input("anthropic", "claude-x", None), Some(3.0));
        // Shipped rows apply by type, under any provider name.
        let shipped = PriceBook::shipped();
        assert_eq!(
            shipped
                .rate("mine", ProviderType::Anthropic, "claude-opus-5-5", None)
                .map(|r| r.input),
            Some(4.0)
        );

        // A fetched table newer than the shipped one comes before it; an older one is
        // ignored.
        let mut t = PriceTable::parse(SHIPPED).unwrap();
        t.version = "2099-01-01".into();
        t.prices[0].input = 9.0;
        let fetched = shipped
            .clone()
            .with_fetched(t.clone(), Some("2099-01-02".into()));
        assert_eq!(
            fetched
                .rate(
                    "anthropic",
                    ProviderType::Anthropic,
                    &t.prices[0].model,
                    None
                )
                .map(|r| r.input),
            Some(9.0)
        );
        assert_eq!(fetched.info().updated.as_deref(), Some("2099-01-02"));
        assert_eq!(fetched.info().version, "2099-01-01");
        t.version = "2000-01-01".into();
        let old = shipped.clone().with_fetched(t, None);
        assert_eq!(old.info(), shipped.info());
        assert_eq!(old.info().updated, None);
    }

    #[test]
    fn an_unknown_model_has_no_price_and_plan_rows_price_at_the_api() {
        let book = PriceBook::shipped();
        assert_eq!(
            book.rate("anthropic", ProviderType::Anthropic, "claude-opus-6", None),
            None
        );
        assert_eq!(
            book.rate("chatgpt", ProviderType::Chatgpt, "gpt-6.2-sol", None),
            None
        );
        for id in ["gpt-6.2-sol", "gpt-6.1-sol"] {
            let r = book.api_equiv(id, None).unwrap();
            assert!(r.id.starts_with("shipped:2026-11-29:"), "{}", r.id);
        }
        assert_eq!(
            book.api_equiv("gpt-x", Some("gpt-6.1-sol"))
                .map(|r| r.input),
            Some(2.0)
        );
        assert_eq!(book.api_equiv("o4-mini", None), None);
    }

    #[test]
    fn a_bad_user_row_is_reported_and_ignored() {
        let mut nan = entry("openai", "gpt-x", 1.0);
        nan.output = f64::NAN;
        let mut tiers = entry("openai", "gpt-y", 1.0);
        tiers.tier = vec![
            PriceTierEntry {
                above: 10,
                ..Default::default()
            },
            PriceTierEntry {
                above: 10,
                ..Default::default()
            },
        ];
        let cfg = cfg_with(vec![
            entry("openai", "gpt-z", -1.0),
            nan,
            entry("openai", "gp*t", 1.0),
            tiers,
            entry("openai", "gpt-ok", 1.0),
        ]);
        let (book, problems) = PriceBook::for_config(&cfg);
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(
            problems[0].contains("`input` is negative"),
            "{}",
            problems[0]
        );
        assert!(problems[1].contains("not a number"), "{}", problems[1]);
        assert!(problems[0].starts_with("[[prices]] row 1 (openai/gpt-z)"));
        let user: Vec<_> = book
            .rows()
            .into_iter()
            .filter(|r| r.origin == PriceOrigin::User)
            .collect();
        assert_eq!(user.len(), 1);
        assert_eq!(user[0].model, "gpt-ok");
        assert_eq!(
            book.list(problems).problems.len(),
            4,
            "usage.prices carries them"
        );
    }

    #[test]
    fn a_strict_parser_refuses_unknown_keys_currencies_and_duplicates() {
        let ok = "version = \"2026-11-29\"\ncurrency = \"USD\"\n";
        assert!(PriceTable::parse(ok).unwrap().prices.is_empty());
        assert!(PriceTable::parse(&format!("{ok}extra = 1\n")).is_err());
        assert!(PriceTable::parse(&ok.replace("USD", "EUR")).is_err());
        let row = "[[prices]]\nprovider = \"openai\"\nmodel = \"m\"\ninput = 1.0\noutput = 2.0\n";
        assert!(PriceTable::parse(&format!("{ok}{row}")).is_ok());
        assert!(PriceTable::parse(&format!("{ok}{row}{row}")).is_err());
        assert!(PriceTable::parse(&format!("{ok}{row}cache_write_1h = 2.0\n")).is_err());
        // A fetched table also needs dates and pages.
        let t = PriceTable::parse(&format!("{ok}{row}")).unwrap();
        assert!(t.check_dated().is_err());
    }

    #[test]
    fn a_price_id_is_stable_and_changes_with_any_number() {
        let e = entry("anthropic", "m", 1.0);
        let id = price_id(PriceOrigin::User, &e);
        assert_eq!(id, price_id(PriceOrigin::User, &e.clone()));
        assert!(id.starts_with("user:undated:"), "{id}");
        assert_eq!(id.len(), "user:undated:".len() + 8);
        let mut f = e.clone();
        f.cache_read = Some(0.1);
        assert_ne!(price_id(PriceOrigin::User, &f), id);
        f = e.clone();
        f.output += 0.000001;
        assert_ne!(price_id(PriceOrigin::User, &f), id);
        f = e.clone();
        f.as_of = Some("2026-01-02".into());
        assert!(price_id(PriceOrigin::Shipped, &f).starts_with("shipped:2026-01-02:"));
        assert!(fixed(1.0, 2.0).id.starts_with("fixed:undated:"));
    }

    #[test]
    fn billing_follows_the_provider() {
        use crate::config::ProviderConfig;
        let m = |p: &str| ModelRef {
            provider: p.into(),
            model: "m".into(),
        };
        let mut cfg = Config::default();
        let provider = |kind, base_url: Option<&str>| ProviderConfig {
            parallel: None,
            web_search: None,
            body_encoding: Default::default(),
            hide: Vec::new(),
            kind,
            base_url: base_url.map(str::to_string),
            api_key_env: None,
            headers: Default::default(),
            models: Vec::new(),
        };
        cfg.providers.insert(
            "lab".into(),
            provider(
                ProviderType::OpenaiCompatible,
                Some("http://127.0.0.1:1234/v1"),
            ),
        );
        cfg.providers.insert(
            "box".into(),
            provider(ProviderType::OpenaiCompatible, Some("http://[::1]:8000")),
        );
        cfg.providers.insert(
            "far".into(),
            provider(
                ProviderType::OpenaiCompatible,
                Some("https://llm.example.com/v1"),
            ),
        );
        cfg.providers
            .insert("work".into(), provider(ProviderType::Chatgpt, None));
        use ProviderKind as K;
        assert_eq!(
            billing(&cfg, &m("chatgpt"), K::OpenAiResponses),
            Billing::Plan
        );
        assert_eq!(billing(&cfg, &m("work"), K::OpenAiResponses), Billing::Plan);
        assert_eq!(billing(&cfg, &m("local"), K::LlamaServer), Billing::Local);
        assert_eq!(billing(&cfg, &m("ollama"), K::Ollama), Billing::Local);
        assert_eq!(billing(&cfg, &m("mock"), K::Mock), Billing::Local);
        assert_eq!(billing(&cfg, &m("lab"), K::OpenAiCompat), Billing::Local);
        assert_eq!(billing(&cfg, &m("box"), K::OpenAiCompat), Billing::Local);
        assert_eq!(billing(&cfg, &m("far"), K::OpenAiCompat), Billing::Metered);
        assert_eq!(
            billing(&cfg, &m("anthropic"), K::Anthropic),
            Billing::Metered
        );
        assert_eq!(billing(&cfg, &m("openai"), K::OpenAi), Billing::Metered);
        assert_eq!(
            billing(&cfg, &m("openrouter"), K::OpenAiCompat),
            Billing::Metered
        );
        // A row that names the provider makes it metered, even on this computer.
        cfg.prices.push(entry("lab", "m", 0.0));
        assert_eq!(billing(&cfg, &m("lab"), K::OpenAiCompat), Billing::Metered);
    }

    #[test]
    fn a_newer_table_says_what_it_changed() {
        let old = PriceTable::parse(SHIPPED).unwrap();
        let mut new = old.clone();
        new.prices[0].input += 1.0;
        new.prices[1].as_of = Some("2027-01-01".into());
        new.prices.remove(2);
        new.prices.push(PriceEntry {
            as_of: Some("2027-01-02".into()),
            ..entry("openai", "gpt-7", 1.0)
        });
        let d = old.diff(&new);
        assert_eq!((d.changed, d.added, d.removed), (1, 1, 1));
        assert_eq!(d.as_of, "2027-01-02");
    }

    #[test]
    fn a_fetched_table_is_saved_only_when_valid() {
        let home = crate::tools::testutil::tempdir("fetched-prices");
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        assert!(load_fetched(&paths).is_none());
        assert!(save_fetched(&paths, "version = 1").is_err());
        let undated = SHIPPED.replace("as_of = \"2026-11-29\"\n", "");
        assert!(save_fetched(&paths, &undated).is_err());
        assert!(!fetched_path(&paths).exists(), "nothing written");
        let newer = SHIPPED.replace("version = \"2026-11-29\"", "version = \"2027-01-01\"");
        save_fetched(&paths, &newer).unwrap();
        let (t, updated) = load_fetched(&paths).unwrap();
        assert_eq!(t.version, "2027-01-01");
        assert!(updated.is_some());
        let (book, _) = PriceBook::load(&Config::default(), &paths);
        assert_eq!(book.info().version, "2027-01-01");
        assert!(book.rows().iter().any(|r| r.origin == PriceOrigin::Fetched));
        assert!(save_fetched(&paths, &"x".repeat(FETCH_LIMIT + 1)).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }
}
