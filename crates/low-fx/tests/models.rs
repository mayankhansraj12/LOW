//! The model manager's effects against a real host: the overview and its catalogue, the
//! model list, a plan for a context size, a server asked to run and stop, a repository
//! looked up, a download started, followed and cancelled, a benchmark, and a model
//! removed with its file. Hugging Face is a fake on 127.0.0.1; no llama-server runs (only
//! models that do not exist are asked to start).

mod support;

use low_types::{AppEvent, JobEvent, JobSpec};
use low_view::app::{AppAction, Effect, JobPurpose, ModelsAction, Outcome, UiAction};
use support::{Fake, Home, start};

fn config(home: &Home) -> std::path::PathBuf {
    let models = home.dir.join("models");
    std::fs::create_dir_all(&models).unwrap();
    let file = models.join("tiny.gguf");
    std::fs::write(&file, b"not a real model").unwrap();
    home.config(&format!(
        "[[local.models]]\nid = \"tiny\"\npath = {}\n",
        toml::Value::String(file.display().to_string())
    ));
    file
}

#[tokio::test(flavor = "multi_thread")]
async fn the_overview_the_list_a_plan_and_a_server() {
    let home = Home::new("models");
    config(&home);
    let (fx, sunk) = start(home.host_config(), None);

    fx.run(Effect::LoadModels);
    let Outcome::Models {
        overview: Ok(o),
        models_dir,
        ..
    } = sunk.outcome()
    else {
        panic!("the overview");
    };
    assert!(o.installed.iter().any(|m| m.id == "tiny"));
    assert!(!o.catalog.is_empty(), "the catalogue to discover");
    assert!(!models_dir.is_empty());

    fx.run(Effect::LoadModelRows);
    let Outcome::ModelRows(rows) = sunk.outcome() else {
        panic!("the rows");
    };
    assert!(rows.iter().any(|r| r.id == "local/tiny"), "{rows:?}");

    fx.run(Effect::PlanModel {
        model: "tiny".into(),
        ctx: Some(4096),
        kv: None,
    });
    let Outcome::ModelPlan { model, ctx, plan } = sunk.outcome() else {
        panic!("a plan");
    };
    assert_eq!((model.as_str(), ctx), ("tiny", Some(4096)));
    assert!(plan.is_err(), "the file is not a model");

    fx.run(Effect::RunModel("nope".into()));
    let o = sunk.outcome();
    assert!(
        matches!(&o, Outcome::Server { model, started: true, result: Err(_) } if model == "nope"),
        "{o:?}"
    );
    fx.run(Effect::StopModel("nope".into()));
    let o = sunk.outcome();
    assert!(
        matches!(&o, Outcome::Server { started: false, .. }),
        "{o:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_is_followed_and_cancelled_and_a_lookup_asks_the_hub() {
    let home = Home::new("pull");
    config(&home);
    let hub = Fake::start(&[]);
    let mut cfg = home.host_config();
    cfg.hub = Some(low_local::hf::Hub::new(&hub.url, None));
    let (fx, sunk) = start(cfg, None);

    fx.run(Effect::ListFiles {
        key: "row".into(),
        spec: "owner/repo".into(),
    });
    let Outcome::Files { key, result } = sunk.outcome() else {
        panic!("the files");
    };
    assert_eq!(key, "row");
    assert!(result.is_err(), "the fake has no such repository");
    assert!(!hub.got.lock().unwrap().is_empty(), "it asked the fake");

    // A pull: its id at once, then the job's events, then its end.
    let spec = JobSpec::Pull {
        spec: "owner/repo:Q4_K_M".into(),
        file: None,
    };
    let o = fx.run(Effect::StartJob {
        spec: spec.clone(),
        purpose: JobPurpose::Pull(spec.clone()),
    });
    let Some(Outcome::JobStarted { id, .. }) = o else {
        panic!("a pull answers its id at once: {o:?}");
    };
    sunk.until(|a| match a {
        AppAction::Host(AppEvent::Job {
            id: j,
            event: JobEvent::Started { .. },
        }) if j == id => Some(()),
        _ => None,
    });
    let (ok, _, _) = sunk.finished(id);
    assert!(!ok, "the fake hub has nothing to download");

    // Another, cancelled.
    let Some(Outcome::JobStarted { id, .. }) = fx.run(Effect::StartJob {
        spec: spec.clone(),
        purpose: JobPurpose::Pull(spec),
    }) else {
        panic!("a pull");
    };
    fx.run(Effect::CancelJob(id));
    let (ok, _, _) = sunk.finished(id);
    assert!(!ok);

    fx.run(Effect::LoadDownloads);
    assert!(matches!(sunk.outcome(), Outcome::Unfinished(_)));

    // A benchmark of a model that does not exist ends at once, running nothing.
    let bench = JobSpec::Bench {
        model: "nope".into(),
    };
    let Some(Outcome::JobStarted { id, .. }) = fx.run(Effect::StartJob {
        spec: bench.clone(),
        purpose: JobPurpose::Pull(bench),
    }) else {
        panic!("a bench");
    };
    let (ok, _, _) = sunk.finished(id);
    assert!(!ok);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_is_removed_with_its_file() {
    let home = Home::new("remove");
    let file = config(&home);
    let (fx, sunk) = start(home.host_config(), None);
    fx.run(Effect::DeleteModel("tiny".into()));
    sunk.until(|a| match a {
        AppAction::Ui(UiAction::Models(ModelsAction::Load)) => Some(()),
        AppAction::Host(AppEvent::Notice { text, .. }) => panic!("{text}"),
        _ => None,
    });
    assert!(!file.exists(), "the file is deleted");
    assert!(!home.read_config().contains("tiny"));

    fx.run(Effect::DeleteModel("tiny".into()));
    let said = sunk.until(|a| match a {
        AppAction::Host(AppEvent::Notice { text, .. }) => Some(text),
        _ => None,
    });
    assert!(said.starts_with("Could not remove tiny"), "{said}");
}
