//! Every effect of the shared app model is either run by the executor, or named as the
//! settings screen's own or the apps' own. The matches below have no wildcard: a variant
//! added to `Effect`, `SettingsEffect`, `McpEffect`, `UsageEffect` or `PermissionsEffect`
//! stops this test compiling until it is placed here and in `low_fx::handler`.

use low_fx::{Handler, handler};
use low_types::{JobId, JobSpec, ProjectId};
use low_view::app::mcp::McpEffect;
use low_view::app::permissions::PermissionsEffect;
use low_view::app::settings::SettingsEffect;
use low_view::app::usage::UsageEffect;
use low_view::app::{CloudProvider, Effect, JobPurpose, TerminalEffect};

/// Who should answer each effect.
fn expected(e: &Effect) -> Handler {
    use Handler::{Apps, Host, Screen};
    match e {
        Effect::Copy(_) | Effect::OpenUrl(_) | Effect::Notify(_) | Effect::SaveState => Screen,
        Effect::Open(_)
        | Effect::Review(_)
        | Effect::Request(_)
        | Effect::RestartEngine
        | Effect::LoadLocal
        | Effect::FindKey(_) => Apps,
        Effect::Settings(s) => settings(s),
        Effect::Mcp(m) => {
            mcp(m);
            Host
        }
        Effect::Usage(u) => {
            usage(u);
            Host
        }
        Effect::Permissions(p) => {
            permissions(p);
            Host
        }
        Effect::Close(_)
        | Effect::AddProject(_)
        | Effect::LoadProjects
        | Effect::LoadSessions(_)
        | Effect::LoadArchived(_)
        | Effect::RelocateProject { .. }
        | Effect::PickFolder
        | Effect::PickProjectFolder(_)
        | Effect::ChangeLocalModel { .. }
        | Effect::PickModelFile
        | Effect::FindAccount(_)
        | Effect::CheckKey { .. }
        | Effect::StartJob { .. }
        | Effect::CancelJob(_)
        | Effect::StoreKey { .. }
        | Effect::AddProvider { .. }
        | Effect::AddLocalModel(_)
        | Effect::SetDefaultModel(_)
        | Effect::DiscardJob(_)
        | Effect::PickServerBinary
        | Effect::SetServerBinary(_)
        | Effect::SetDefaultMode(_)
        | Effect::SetModelWindow { .. }
        | Effect::LoadModels
        | Effect::LoadModelRows
        | Effect::LoadDownloads
        | Effect::RunModel(_)
        | Effect::StopModel(_)
        | Effect::DeleteModel(_)
        | Effect::ListFiles { .. }
        | Effect::ReloadConfig
        | Effect::RenameSession { .. }
        | Effect::ArchiveSession { .. }
        | Effect::SetProjectFlags { .. }
        | Effect::RemoveProject(_)
        | Effect::Reveal(_)
        | Effect::OpenLogs
        | Effect::Fork { .. }
        | Effect::LoadSkills(_)
        | Effect::PlanModel { .. }
        | Effect::Scratch
        | Effect::Terminal(_) => Host,
    }
}

fn settings(e: &SettingsEffect) -> Handler {
    use SettingsEffect as E;
    match e {
        E::PickFolder | E::PickProgram | E::Restart => Handler::Screen,
        E::Load
        | E::LoadKeys
        | E::Diagnostics
        | E::Set { .. }
        | E::Unset(_)
        | E::SetIn { .. }
        | E::UnsetIn { .. }
        | E::SetKeys { .. }
        | E::Prefs { .. }
        | E::SaveKey { .. }
        | E::RemoveKey(_)
        | E::TestKey(_)
        | E::ListModels(_)
        | E::LoadAccounts
        | E::SignIn { .. }
        | E::SignOut(_)
        | E::PlanModels(_)
        | E::SaveServer { .. }
        | E::CheckRule { .. }
        | E::AddProject
        | E::UpdateProject { .. }
        | E::RemoveProject(_)
        | E::Reveal(_)
        | E::CheckSandbox
        | E::CheckUpdates
        | E::StartUpdate => Handler::Host,
    }
}

fn mcp(e: &McpEffect) {
    match e {
        McpEffect::List { .. }
        | McpEffect::Refresh { .. }
        | McpEffect::SetEnabled { .. }
        | McpEffect::SetKey { .. } => {}
    }
}

fn usage(e: &UsageEffect) {
    match e {
        UsageEffect::Summary(_)
        | UsageEffect::Records(_)
        | UsageEffect::Prices
        | UsageEffect::UpdatePrices
        | UsageEffect::Export { .. }
        | UsageEffect::Import
        | UsageEffect::PickExport { .. }
        | UsageEffect::OpenFolder
        | UsageEffect::OpenConfig => {}
    }
}

fn permissions(e: &PermissionsEffect) {
    match e {
        PermissionsEffect::Info { .. }
        | PermissionsEffect::Ack { .. }
        | PermissionsEffect::Forget => {}
    }
}

#[test]
fn every_effect_is_answered_by_someone_named() {
    let p = ProjectId("p".into());
    let samples = vec![
        Effect::Copy("x".into()),
        Effect::OpenUrl("http://127.0.0.1/".into()),
        Effect::SaveState,
        Effect::RestartEngine,
        Effect::LoadLocal,
        Effect::FindKey(CloudProvider::Anthropic),
        Effect::FindAccount(CloudProvider::ChatGpt),
        Effect::LoadProjects,
        Effect::LoadSessions(p.clone()),
        Effect::PickFolder,
        Effect::PickModelFile,
        Effect::PickServerBinary,
        Effect::StartJob {
            spec: JobSpec::UsageImport,
            purpose: JobPurpose::KeyCheck(CloudProvider::OpenAi),
        },
        Effect::CancelJob(JobId(1)),
        Effect::DiscardJob(JobId(1)),
        Effect::LoadModels,
        Effect::LoadModelRows,
        Effect::LoadDownloads,
        Effect::RunModel("m".into()),
        Effect::StopModel("m".into()),
        Effect::DeleteModel("m".into()),
        Effect::ListFiles {
            key: "k".into(),
            spec: "o/r".into(),
        },
        Effect::PlanModel {
            model: "m".into(),
            ctx: Some(8192),
            kv: None,
        },
        Effect::ReloadConfig,
        Effect::RemoveProject(p.clone()),
        Effect::OpenLogs,
        Effect::LoadSkills(None),
        Effect::Scratch,
        Effect::Terminal(TerminalEffect::Acks),
        Effect::Settings(SettingsEffect::PickFolder),
        Effect::Settings(SettingsEffect::PickProgram),
        Effect::Settings(SettingsEffect::TestKey("openai".into())),
        Effect::Settings(SettingsEffect::SignIn {
            provider: "chatgpt".into(),
            consent: false,
            fresh: false,
        }),
        Effect::Settings(SettingsEffect::CheckSandbox),
        Effect::Settings(SettingsEffect::StartUpdate),
        Effect::Settings(SettingsEffect::Restart),
        Effect::Mcp(McpEffect::List { project: None }),
        Effect::Usage(UsageEffect::UpdatePrices),
        Effect::Permissions(PermissionsEffect::Forget),
    ];
    for e in &samples {
        assert_eq!(handler(e), expected(e), "{e:?}");
    }
}
