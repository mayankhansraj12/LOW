//! The Usage screen's effects: the host's usage calls, off the UI thread. A seam: the
//! VIEW lane keeps it in step with the page.

use low_core::host::Host;
use low_types::{JobSpec, UsageExportParams};
use low_view::app::Outcome;
use low_view::app::usage::{UsageEffect, UsageOutcome};

/// The outcome of one of the page's effects (run on the runtime).
pub async fn run(host: Host, e: UsageEffect) -> Outcome {
    let o = match e {
        UsageEffect::Summary(q) => UsageOutcome::Summary(
            host.usage_summary(q)
                .await
                .map(Box::new)
                .map_err(|e| e.to_string()),
        ),
        UsageEffect::Records(q) => UsageOutcome::Records(
            host.usage_records(q)
                .await
                .map(Box::new)
                .map_err(|e| e.to_string()),
        ),
        UsageEffect::Prices => UsageOutcome::Prices(Ok(Box::new(host.usage_prices()))),
        UsageEffect::UpdatePrices => {
            UsageOutcome::PricesUpdated(host.update_prices().await.map_err(|e| e.to_string()))
        }
        UsageEffect::Export {
            query,
            what,
            format,
            path,
        } => UsageOutcome::Exported(
            host.usage_export(UsageExportParams {
                query,
                what,
                format,
                path,
            })
            .await
            .map_err(|e| e.to_string()),
        ),
        UsageEffect::Import => UsageOutcome::Importing(host.start_job(JobSpec::UsageImport)),
    };
    Outcome::Usage(o)
}
