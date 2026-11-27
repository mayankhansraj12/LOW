//! First-run setup: where models run, then a project folder, then the first session.

use super::action::ApiKey;
use low_types::{JobId, ProjectId};
use std::path::PathBuf;

/// The onboarding pages, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// What LOW is, and the privacy statement.
    Welcome,
    /// Where models run.
    Models,
    /// The first project folder.
    Project,
}

impl Step {
    /// "step N of 3".
    pub fn number(self) -> u8 {
        match self {
            Self::Welcome => 1,
            Self::Models => 2,
            Self::Project => 3,
        }
    }

    pub const COUNT: u8 = 3;
}

/// Where models run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// A model file on this computer, run by llama-server.
    #[default]
    Local,
    /// A cloud API key.
    Cloud,
    /// An OpenAI-compatible server the user already runs (Ollama, LM Studio, llama-server).
    Server,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CloudProvider {
    #[default]
    Anthropic,
    OpenAi,
    OpenRouter,
}

impl CloudProvider {
    pub const ALL: [CloudProvider; 3] = [Self::Anthropic, Self::OpenAi, Self::OpenRouter];

    /// The provider id in config.toml and the credentials file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::OpenRouter => "openrouter",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic (Claude)",
            Self::OpenAi => "OpenAI",
            Self::OpenRouter => "OpenRouter",
        }
    }

    /// Where to create a key.
    pub fn key_url(self) -> &'static str {
        match self {
            Self::Anthropic => "https://console.anthropic.com/settings/keys",
            Self::OpenAi => "https://platform.openai.com/api-keys",
            Self::OpenRouter => "https://openrouter.ai/settings/keys",
        }
    }
}

/// The state of a "Test" button.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Check {
    #[default]
    Idle,
    Running,
    /// `verified` is false when the key could not be checked (offline); `note` says why.
    Done {
        verified: bool,
        note: Option<String>,
    },
    Failed(String),
}

impl Check {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

/// What a background job of the host was started for, so its result reaches the page that
/// asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobPurpose {
    /// Check a cloud API key (it lists the models when the provider allows).
    KeyCheck(CloudProvider),
    /// The cloud provider's model list, when the key check gave none.
    CloudModels(CloudProvider),
    /// The models of a server the user runs, by the address typed.
    ServerModels { url: String },
    /// Download a catalog model.
    Download { model: String },
}

/// A catalog model that suits this computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suggestion {
    /// The catalog id, which a download takes.
    pub id: String,
    pub name: String,
    pub about: String,
    /// The smallest download, in GB.
    pub size_gb: f64,
}

/// Local models already set up, llama-server, and what this computer could run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalInfo {
    /// Ids from `[[local.models]]`.
    pub models: Vec<String>,
    /// Path of llama-server, if installed.
    pub server: Option<String>,
    /// How to install llama.cpp on this system.
    pub install_hint: String,
    /// What the computer has for models, e.g. "Apple M5, 10.6 GB free for models".
    pub machine: String,
    /// Catalog models likely to fit, smallest first.
    pub suggestions: Vec<Suggestion>,
    /// The one to suggest, as an index into `suggestions`.
    pub suggested: Option<usize>,
    /// How many catalog models were left out as too big.
    pub too_big: usize,
}

/// A model download in progress.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Download {
    /// The catalog id.
    pub model: String,
    /// The host's job, once started.
    pub job: Option<JobId>,
    pub done: u64,
    pub total: u64,
    /// The file being fetched.
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudForm {
    pub provider: CloudProvider,
    pub key: ApiKey,
    /// Where a key already saved for this provider comes from, e.g. `$ANTHROPIC_API_KEY`.
    pub saved_key: Option<String>,
    /// The model to choose first once the models are listed, when the provider has one.
    pub suggested: Option<String>,
    pub check: Check,
    /// The model list is being fetched after the key check.
    pub listing: bool,
    pub models: Vec<String>,
    pub model: Option<String>,
}

impl CloudForm {
    pub fn has_key(&self) -> bool {
        !self.key.is_blank() || self.saved_key.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerForm {
    pub url: String,
    pub key: ApiKey,
    /// The provider id it is saved under, e.g. `lmstudio`.
    pub name: String,
    pub check: Check,
    /// The address that answered (with `/v1` when the server needed it).
    pub base_url: Option<String>,
    pub models: Vec<String>,
    pub model: Option<String>,
}

impl Default for ServerForm {
    fn default() -> Self {
        Self {
            url: "http://127.0.0.1:1234/v1".into(),
            key: ApiKey::default(),
            name: "lmstudio".into(),
            check: Check::Idle,
            base_url: None,
            models: Vec::new(),
            model: None,
        }
    }
}

/// Built-in provider ids a server cannot be saved under.
const RESERVED: [&str; 6] = [
    "local",
    "anthropic",
    "openai",
    "openrouter",
    "ollama",
    "claude",
];

impl ServerForm {
    /// A name for `[providers.<name>]`: letters, digits, `-` and `_`, not a built-in one.
    pub fn name_problem(&self) -> Option<&'static str> {
        let n = self.name.trim();
        if n.is_empty() {
            Some("give the server a short name")
        } else if !n
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            Some("use letters, digits, - and _ only")
        } else if RESERVED.contains(&n.to_ascii_lowercase().as_str()) {
            Some("that name is taken by a built-in provider")
        } else {
            None
        }
    }

    /// A suggested name from the address: the usual ports of Ollama, LM Studio and
    /// llama-server.
    pub fn suggest_name(url: &str) -> Option<&'static str> {
        let port = url
            .split("://")
            .nth(1)
            .unwrap_or(url)
            .split('/')
            .next()
            .and_then(|host| host.rsplit_once(':'))
            .map(|(_, p)| p);
        match port {
            Some("11434") => Some("ollama-server"),
            Some("1234") => Some("lmstudio"),
            Some("8080") => Some("llama"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalForm {
    /// `None` until loaded.
    pub info: Option<LocalInfo>,
    pub model: Option<String>,
    /// A model file is being registered.
    pub adding: bool,
    pub download: Option<Download>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectForm {
    /// A folder chosen in the dialog.
    pub path: Option<PathBuf>,
    /// Or a project LOW already knows.
    pub existing: Option<ProjectId>,
}

impl ProjectForm {
    pub fn is_chosen(&self) -> bool {
        self.path.is_some() || self.existing.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Onboarding {
    pub source: Source,
    pub cloud: CloudForm,
    pub server: ServerForm,
    pub local: LocalForm,
    pub project: ProjectForm,
    /// The choice is being written to config.toml.
    pub saving: bool,
    pub error: Option<String>,
}

impl Onboarding {
    /// The model "Continue" would save, as `provider/model`.
    pub fn chosen_model(&self) -> Option<String> {
        match self.source {
            Source::Local => self.local.model.as_ref().map(|m| format!("local/{m}")),
            Source::Cloud => self
                .cloud
                .model
                .as_ref()
                .filter(|_| self.cloud.has_key())
                .map(|m| format!("{}/{m}", self.cloud.provider.id())),
            Source::Server => self
                .server
                .model
                .as_ref()
                .filter(|_| self.server.name_problem().is_none() && self.server.base_url.is_some())
                .map(|m| format!("{}/{m}", self.server.name.trim())),
        }
    }

    pub fn can_continue(&self) -> bool {
        !self.saving && self.chosen_model().is_some()
    }
}

/// What the user did on an onboarding page.
#[derive(Clone, Debug, PartialEq)]
pub enum OnboardingAction {
    /// "Get started" on the welcome page.
    Start,
    /// "Skip for now": straight to the workspace.
    Skip,
    Back,
    /// Save the model choice and go on to the project folder.
    Continue,
    Source(Source),
    Provider(CloudProvider),
    Key(ApiKey),
    TestKey,
    CloudModel(String),
    ServerUrl(String),
    ServerKey(ApiKey),
    ServerName(String),
    TestServer,
    ServerModel(String),
    LocalModel(String),
    /// Choose a `.gguf` file and register it.
    AddModelFile,
    /// Download a suggested catalog model, by id.
    Download(String),
    CancelDownload,
    PickFolder,
    ChooseProject(ProjectId),
    /// Open the first session in the chosen folder.
    Finish,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_names_are_checked() {
        let mut f = ServerForm::default();
        assert_eq!(f.name_problem(), None);
        f.name = "openai".into();
        assert!(f.name_problem().is_some());
        f.name = "my server".into();
        assert!(f.name_problem().is_some());
        f.name = String::new();
        assert!(f.name_problem().is_some());
        f.name = "lab-2".into();
        assert_eq!(f.name_problem(), None);
    }

    #[test]
    fn names_are_suggested_from_ports() {
        assert_eq!(
            ServerForm::suggest_name("http://127.0.0.1:11434"),
            Some("ollama-server")
        );
        assert_eq!(
            ServerForm::suggest_name("http://localhost:1234/v1"),
            Some("lmstudio")
        );
        assert_eq!(ServerForm::suggest_name("https://example.com/v1"), None);
    }

    #[test]
    fn continue_needs_a_model_and_a_key() {
        let mut o = Onboarding {
            source: Source::Cloud,
            ..Default::default()
        };
        o.cloud.model = Some("claude-opus-5-5".into());
        assert!(!o.can_continue(), "no key yet");
        o.cloud.key = ApiKey::new("sk-ant-1");
        assert_eq!(
            o.chosen_model().as_deref(),
            Some("anthropic/claude-opus-5-5")
        );
        o.cloud.key = ApiKey::default();
        o.cloud.saved_key = Some("$ANTHROPIC_API_KEY".into());
        assert!(o.can_continue(), "a saved key is enough");
        o.saving = true;
        assert!(!o.can_continue());
    }
}
