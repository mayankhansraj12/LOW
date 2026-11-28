//! The host's usage history (`usage.*` in the protocol, the Usage screen): the store and
//! the price book behind [`Host::usage_summary`], [`Host::usage_records`],
//! [`Host::usage_export`], [`Host::usage_prices`] and [`Host::update_prices`].
//!
//! The signatures are frozen for the wave (usage-seam.md). STORE fills the bodies: titles
//! from the session index and project names from the project list are joined here, since
//! the ledger never holds a title. Each call reads files, so it runs off the async
//! threads.

use crate::host::{Host, HostError};
use crate::pricing::{PRICES_URL, PriceBook, UpdatePricesError};
use low_types::{
    PriceList, PricesUpdated, UsageExportParams, UsageExported, UsagePage, UsageQuery,
    UsageRecordsQuery, UsageSummary,
};
use std::sync::Arc;

impl Host {
    /// The price book as config.toml and a fetched table make it now, with the problems
    /// of the user's rows.
    pub fn price_book(&self) -> (Arc<PriceBook>, Vec<String>) {
        PriceBook::load(&self.config(), self.paths())
    }

    /// `usage.summary`.
    pub async fn usage_summary(&self, q: UsageQuery) -> Result<UsageSummary, HostError> {
        let (store, (book, _)) = (self.usage_store(), self.price_book());
        let today = crate::usage::today();
        blocking(move || store.summary(&q, &book, &today)).await
    }

    /// `usage.records`.
    pub async fn usage_records(&self, q: UsageRecordsQuery) -> Result<UsagePage, HostError> {
        let store = self.usage_store();
        blocking(move || store.records(&q)).await
    }

    /// `usage.export`: write the rows or records of `p.query` to `p.path`.
    pub async fn usage_export(&self, p: UsageExportParams) -> Result<UsageExported, HostError> {
        let (store, (book, _)) = (self.usage_store(), self.price_book());
        let today = crate::usage::today();
        blocking(move || {
            let mut out = std::io::BufWriter::new(std::fs::File::create(&p.path)?);
            let rows = store.export(&p.query, p.what, p.format, &mut out, &book, &today)?;
            let file = out.into_inner().map_err(|e| e.into_error())?;
            let bytes = file.metadata()?.len();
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
    /// ([`crate::pricing::save_fetched`]). Stub until STORE builds the request: without an
    /// address it is `NotConfigured`, as it stays while [`PRICES_URL`] is `None`.
    pub async fn update_prices(&self) -> Result<PricesUpdated, UpdatePricesError> {
        match self.prices_address() {
            None => Err(UpdatePricesError::NotConfigured),
            Some(_) => Err(UpdatePricesError::Offline(
                "price updates are not built into this version yet".into(),
            )),
        }
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, HostError> {
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => r.map_err(HostError::Io),
        Err(e) => Err(HostError::Io(std::io::Error::other(e.to_string()))),
    }
}
