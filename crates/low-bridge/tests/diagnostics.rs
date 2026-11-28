//! `app.diagnostics` end to end: the real host with the mock model in a temporary home
//! answers with `low doctor`'s report. The mock host runs no llama-server, and the config
//! has no `[providers]`, so nothing is asked over the network.

mod common;

use common::{Client, Home};
use low_bridge::MockScript;
use serde_json::json;

#[tokio::test]
async fn app_diagnostics_answers_low_doctors_report() {
    let home = Home::new("diagnostics");
    home.write(
        "home/config/config.toml",
        "default_model = \"local/tiny\"\n\n[[local.models]]\nid = \"tiny\"\npath = \"/nowhere/tiny.gguf\"\n",
    );
    home.write(
        "home/config/credentials.toml",
        "[anthropic]\napi_key = \"test-secret-not-real\"\n",
    );
    let mut c = Client::start(&home, MockScript::default());
    c.hello().await;
    let r = c.ok("app.diagnostics", json!({})).await;
    let text = r["text"].as_str().expect("text");
    assert!(
        text.starts_with(&format!("low {}\n", env!("CARGO_PKG_VERSION"))),
        "{text}"
    );
    for part in [
        "\nSystem\n",
        "\nPaths\n",
        "\nLocal models (llama.cpp)\n",
        "\nProviders\n",
        "local/tiny",
        "file missing",
        // Whatever this machine has, the mock host looks for no llama-server.
        "llama-server  not found",
        "LOW never sends telemetry.",
    ] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }
    assert!(!text.contains("test-secret-not-real"), "{text}");
    assert_eq!(r.as_object().map(|o| o.len()), Some(1), "{r}");
    c.shutdown().await;
}
