//! The Usage screen's effects: the host's usage calls, off the UI thread.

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
        UsageEffect::PickExport { what, format, name } => UsageOutcome::ExportPicked {
            what,
            format,
            path: save_dialog(&name).await,
        },
        UsageEffect::OpenFolder => {
            let dir = host.usage_store().dir();
            // The folder exists once something was recorded; show its parent before that.
            let shown = if dir.exists() {
                dir
            } else {
                dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir)
            };
            UsageOutcome::Reveal(shown)
        }
        UsageEffect::OpenConfig => UsageOutcome::Reveal(host.paths().config_file()),
    };
    Outcome::Usage(o)
}

/// The save dialog of "Export…", suggesting `name`; `None` when cancelled (or in a build
/// without the window, as in tests).
async fn save_dialog(name: &str) -> Option<String> {
    #[cfg(feature = "native")]
    {
        let mut d = rfd::AsyncFileDialog::new()
            .set_title("Export usage")
            .set_file_name(name);
        if let Some(home) = std::env::home_dir() {
            d = d.set_directory(home);
        }
        d.save_file()
            .await
            .map(|f| f.path().to_string_lossy().into_owned())
    }
    #[cfg(not(feature = "native"))]
    {
        let _ = name;
        None
    }
}
