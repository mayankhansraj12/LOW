//! `config.toml` schema. Every section has defaults so an empty file is valid.

use low_types::{
    BellSetting, CachePlan, IntroSetting, MotionSetting, NetMode, PermissionMode, ReasoningLevel,
    Sampling, ShellChoice, ThinkingDisplay,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub type Kwargs = BTreeMap<String, serde_json::Value>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// `provider/model`, e.g. `local/bonsai-2.5-27b`.
    pub default_model: Option<String>,
    /// How hard new sessions' models think, when the model lets it be set; `None` leaves
    /// it to the model. `--effort` wins for one run.
    pub default_effort: Option<ReasoningLevel>,
    pub ui: UiConfig,
    pub app: AppConfig,
    /// `[providers.<id>]`. A built-in id (`anthropic`, `openai`, `openrouter`, `ollama`,
    /// `chatgpt`) may leave out `type`: `[providers.openai] hide = ["gpt-4o"]` is enough.
    #[serde(deserialize_with = "providers")]
    pub providers: BTreeMap<String, ProviderConfig>,
    pub local: LocalConfig,
    pub context: ContextConfig,
    pub permissions: PermissionsConfig,
    pub memory: MemoryConfig,
    pub anthropic: AnthropicConfig,
    /// `[keys]`: the keyboard map's chords by action name (`"app.palette" =
    /// "cmd+shift+p"`, a list, or `[]` for none). An action left out keeps its default.
    pub keys: BTreeMap<String, low_types::KeyChords>,
    /// `[mcp]`: Model Context Protocol servers and the caps on their tools.
    pub mcp: McpConfig,
    /// `[hooks]`: commands run before and after tool calls and when a turn ends.
    pub hooks: HooksConfig,
    /// `[sandbox]`: the OS sandbox for shell commands (config.toml only).
    pub sandbox: SandboxConfig,
    /// `[agents]`: the `task` tool's sub-agents (config.toml only).
    pub agents: AgentsConfig,
    /// `[agent]`: how the agent talks to you while it works.
    pub agent: AgentConfig,
    /// `[cache]`: how long providers keep the prompt cached (plan-frontier 3.4.1). Applies
    /// from a session's next context epoch.
    pub cache: CachePlan,
    /// `[usage]`: the usage history (config.toml only). Left out when written while it is
    /// the default, as `prices` when empty, so `settings.get` is unchanged without them.
    #[serde(skip_serializing_if = "UsageConfig::is_default")]
    pub usage: UsageConfig,
    /// `[[prices]]`: your own prices per million tokens, which win over LOW's (config.toml
    /// only; docs/usage.md).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prices: Vec<PriceEntry>,
    /// `[secrets]`: where saved API keys and sign-ins live (config.toml only). Left out
    /// when written while it is the default.
    #[serde(skip_serializing_if = "SecretsConfig::is_default")]
    pub secrets: SecretsConfig,
    /// `[profiles]`: the profile new sessions start with. Left out when written while it
    /// is the default.
    #[serde(skip_serializing_if = "ProfilesConfig::is_default")]
    pub profiles: ProfilesConfig,
    /// `[skills]`: skills to leave out of every session's index. Left out when default.
    #[serde(skip_serializing_if = "SkillsConfig::is_default")]
    pub skills: SkillsConfig,
    /// `[tools]`: tools the provider runs itself. Left out when default.
    #[serde(skip_serializing_if = "ToolsConfig::is_default")]
    pub tools: ToolsConfig,
    /// `[attachments]`: how attached files are sent and kept (plan-attachments 6.5). Left
    /// out when default.
    #[serde(skip_serializing_if = "AttachConfig::is_default")]
    pub attachments: AttachConfig,
    /// `[shell]`: the shell commands run in and their time limits (config.toml only).
    /// Left out when default.
    #[serde(skip_serializing_if = "ShellConfig::is_default")]
    pub shell: ShellConfig,
    /// `[rewind]`: whether rewind covers what commands change, and its bounds
    /// (config.toml only). Left out when default.
    #[serde(skip_serializing_if = "RewindConfig::is_default")]
    pub rewind: RewindConfig,
}

/// `[shell]` (config.toml only, plan-windows-shell 2.1 and 2.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellConfig {
    /// The shell on Windows: `auto` (Git Bash, then PowerShell 7, then Windows PowerShell
    /// 5.1), `git-bash`, `pwsh`, `powershell` or `cmd`. macOS and Linux use bash. Fixed
    /// for a context epoch: it is in the prompt.
    pub windows: ShellChoice,
    /// Where the chosen shell is, when LOW cannot find it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// A foreground command's limit when the call sets none.
    pub timeout_secs: u64,
    /// The most a call may ask for ([`ShellConfig::max_timeout`] holds it to 3600).
    pub max_timeout_secs: u64,
    /// Background commands at once in a session.
    pub background_max: u32,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            windows: ShellChoice::Auto,
            path: None,
            timeout_secs: 120,
            max_timeout_secs: 600,
            background_max: 8,
        }
    }
}

impl ShellConfig {
    /// The longest a command may ask for, ever.
    pub const MAX_TIMEOUT_SECS: u64 = 3600;

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// `max_timeout_secs` as it applies: 1 s to an hour.
    pub fn max_timeout(&self) -> u64 {
        self.max_timeout_secs.clamp(1, Self::MAX_TIMEOUT_SECS)
    }

    /// `timeout_secs` as it applies: 1 s to [`ShellConfig::max_timeout`].
    pub fn timeout(&self) -> u64 {
        self.timeout_secs.clamp(1, self.max_timeout())
    }
}

/// `[rewind]` (config.toml only, plan-windows-shell 2.4): command checkpoints and their
/// bounds. Past a bound, commands are not tracked in the project and a notice says so once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RewindConfig {
    /// Rewind and Review cover what `bash` commands change, not only edits.
    pub commands: bool,
    /// More files than this (not ignored): commands are not tracked.
    pub max_files: u64,
    /// A larger file is noted as changed but not kept.
    pub max_file_mb: u64,
    /// A scan that takes longer: this command is not tracked.
    pub max_scan_ms: u64,
}

impl Default for RewindConfig {
    fn default() -> Self {
        Self {
            commands: true,
            max_files: 20_000,
            max_file_mb: 2,
            max_scan_ms: 1500,
        }
    }
}

impl RewindConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// `[attachments]` (plan-attachments 6.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttachConfig {
    /// How large an image is sent: up to what the model reads natively, or at most
    /// 1568 px.
    pub image_detail: ImageDetail,
    /// Whether a PDF goes as itself or as its text (`auto`: plan-attachments 5.3).
    pub pdf: PdfSetting,
    /// Remove place, camera and time details from images before they are stored.
    pub strip_metadata: bool,
    /// The largest file LOW attaches, in MB.
    pub max_file_mb: u32,
    /// Remove stored files no chat uses after this many days; 0: only when asked.
    pub keep_days: u32,
}

impl Default for AttachConfig {
    fn default() -> Self {
        Self {
            image_detail: ImageDetail::Auto,
            pdf: PdfSetting::Auto,
            strip_metadata: true,
            max_file_mb: 30,
            keep_days: 7,
        }
    }
}

impl AttachConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// `max_file_mb` in bytes.
    pub fn max_file_bytes(&self) -> u64 {
        u64::from(self.max_file_mb) * 1024 * 1024
    }
}

/// `[attachments] image_detail`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageDetail {
    /// Up to what the model reads natively: 2576 px on newer Claude models.
    #[default]
    Auto,
    /// At most 1568 px: about a third of the tokens.
    Standard,
}

/// `[attachments] pdf`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PdfSetting {
    /// A small PDF as itself, a large one as its text (plan-attachments 5.3).
    #[default]
    Auto,
    /// Always the PDF itself, where the model reads PDFs.
    Native,
    /// Always its text.
    Text,
}

/// `[profiles]`: `default = "low"` (the one built-in) or one of the user's
/// `<config>/profiles/<id>.toml`, the profile a new session starts with unless `--profile`
/// names another. An earlier version's built-in id (`code`, `general`, `research`) is the
/// built-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfilesConfig {
    pub default: String,
}

impl Default for ProfilesConfig {
    fn default() -> Self {
        Self {
            default: crate::profiles::DEFAULT.into(),
        }
    }
}

impl ProfilesConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// `[skills]`: `disabled = ["release-notes"]` keeps those skills out of the index.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillsConfig {
    pub disabled: Vec<String>,
}

impl SkillsConfig {
    pub fn is_default(&self) -> bool {
        self.disabled.is_empty()
    }
}

/// `[tools]`: `web_search = true` offers the provider's own web search to cloud models
/// whose profile allows it: Claude, and the ChatGPT plan route when its provider's
/// `web_search` is on too. Never to local models, nor through Chat Completions (an OpenAI
/// key, OpenRouter). Fixed for a context epoch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolsConfig {
    pub web_search: bool,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self { web_search: true }
    }
}

impl ToolsConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// `[providers.<id>] body_encoding`: how large request bodies are sent on the ChatGPT plan
/// route. `auto` compresses a body over 768 KiB with zstd; `none` never does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyEncoding {
    #[default]
    Auto,
    None,
}

impl BodyEncoding {
    pub fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}

/// `[secrets]`: where LOW keeps the API keys and sign-ins it saves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsConfig {
    /// `"keychain"` (the default): the OS keychain, which may ask for your password.
    /// `"file"`: `credentials.toml` in LOW's config folder, readable only by you; the
    /// keychain is never touched, so it never asks.
    pub store: SecretStore,
}

impl SecretsConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecretStore {
    #[default]
    Keychain,
    File,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Frontend {
    #[default]
    Tui,
    /// The app: `"gui"`, or `"app"` (seam S2: LAUNCH makes it act as `low app`).
    #[serde(alias = "app")]
    Gui,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub frontend: Frontend,
    pub theme: String,
    pub show_thinking: bool,
    /// Follow the system's light or dark appearance, with `theme_light` and `theme_dark`
    /// instead of `theme`.
    pub follow_system: bool,
    pub theme_light: String,
    pub theme_dark: String,
    /// The terminal interface takes the wheel and clicks (mouse reporting), so the wheel
    /// scrolls the chat; off, the terminal selects text and PgUp/PgDn scroll. `/mouse`
    /// switches it for a run; `LOW_TUI_MOUSE=0` turns it off.
    pub mouse: bool,
    /// What the model's reasoning shows (`notes`, the default: progress notes between tool
    /// calls; `summaries`; `off`). It is sent with each request and fixed for a context
    /// epoch: a change applies from the next one, because the provider may read the whole
    /// conversation again for it.
    pub reasoning: ThinkingDisplay,
    /// The terminal's launch animation (ui-spec.md 6.14): `always` (the default: every
    /// start), `once` (once per LOW minor version), `never`. `LOW_INTRO=0` turns it off.
    pub intro: IntroSetting,
    /// When the terminal rings: `unfocused` (the default: only when it is not in front),
    /// `always`, `notify` (a notification, OSC 9) or `off`. Left out when default.
    #[serde(skip_serializing_if = "BellSetting::is_default")]
    pub bell: BellSetting,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            frontend: Frontend::Tui,
            theme: "low-dark".into(),
            show_thinking: false,
            follow_system: false,
            theme_light: "low-light".into(),
            theme_dark: "low-dark".into(),
            mouse: true,
            reasoning: ThinkingDisplay::Notes,
            intro: IntroSetting::Always,
            bell: BellSetting::Unfocused,
        }
    }
}

/// `[app]`: how the desktop app looks and behaves (its Settings pages write these).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// What a session opens in.
    pub default_view: DefaultView,
    /// What the app shows when it starts.
    pub on_start: OnStart,
    /// The key that sends a message; the other one adds a line.
    pub send_key: SendKey,
    pub density: Density,
    /// Text size in percent.
    pub text_scale: TextScale,
    /// The transcript column is 960 points wide instead of 760.
    pub wide_transcript: bool,
    /// How the model's tool calls are shown in the transcript.
    pub tool_steps: ToolSteps,
    /// Long lines in code blocks wrap instead of scrolling sideways.
    pub wrap_code: bool,
    /// No animations. On macOS the system's setting decides instead.
    pub reduce_motion: bool,
    /// How much moves (ui-spec.md 3.8): `auto` (the default: full; balanced while this
    /// computer runs a local model; reduced with the system's "Reduce motion" or in
    /// low-memory mode), `full`, `balanced`, `reduced`.
    pub motion: MotionSetting,
    /// The launch animation (ui-spec.md 6.14): `always` (the default: every cold launch,
    /// never on reopening a window), `once` (once per LOW minor version), `never`.
    pub intro: IntroSetting,
    /// Low-memory mode: fewer cells kept, no code highlighting, no animations.
    pub low_memory: LowMemory,
    /// What the egui app draws with; applies when it starts. `LOW_RENDERER` wins over it.
    pub renderer: Renderer,
    pub notify: NotifyConfig,
    /// When LOW asks its releases page for a newer version. Only `never`: LOW asks only
    /// when you click "Check for updates".
    pub check_updates: CheckUpdates,
    /// The command that opens a file at a line from the Review tab, with `{path}` (absolute)
    /// and `{line}` filled in: `code -g {path}:{line}`. Left out: the system's default
    /// application for the file, at its top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckUpdates {
    /// Never on its own; About's "Check for updates" asks once per click.
    #[default]
    Never,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultView {
    /// The app's own transcript and composer.
    #[default]
    Rich,
    /// The terminal interface, drawn in the window.
    Terminal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnStart {
    /// Reopen the sessions that were open when the app quit.
    #[default]
    Reopen,
    /// Start with a new session.
    New,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendKey {
    /// Enter sends; Shift+Enter adds a line.
    #[default]
    Enter,
    /// Cmd+Enter (Ctrl+Enter elsewhere) sends; Enter adds a line.
    ModEnter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolSteps {
    /// Runs of read-only steps fold into one row.
    #[default]
    Grouped,
    /// Each step on its own row.
    Each,
    /// Each step on its own row, with its output shown.
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LowMemory {
    /// On when the computer has 8 GB of memory or less.
    #[default]
    Auto,
    On,
    Off,
}

/// `[app] renderer`: what the egui app draws with (ui-spec.md 6.4, Advanced).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Renderer {
    /// The platform's choice.
    #[default]
    Auto,
    /// OpenGL (`glow`).
    Opengl,
    /// `wgpu`. The Linux build has none, so there it means [`Renderer::Auto`].
    Wgpu,
}

/// A text size in percent: one of [`TextScale::STEPS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct TextScale(u16);

impl TextScale {
    pub const STEPS: [u16; 6] = [85, 92, 100, 110, 125, 150];

    /// `None` unless `percent` is one of the steps.
    pub fn new(percent: u16) -> Option<Self> {
        Self::STEPS.contains(&percent).then_some(Self(percent))
    }

    pub fn percent(self) -> u16 {
        self.0
    }

    /// The size as a factor, e.g. 1.25.
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }
}

impl Default for TextScale {
    fn default() -> Self {
        Self(100)
    }
}

impl<'de> Deserialize<'de> for TextScale {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let n = i64::deserialize(d)?;
        u16::try_from(n).ok().and_then(Self::new).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "text_scale is a percentage: 85, 92, 100, 110, 125 or 150, not {n}"
            ))
        })
    }
}

/// `[app.notify]`: what the app tells you about sessions you are not looking at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyConfig {
    /// A session finished its turn.
    pub finished: bool,
    /// A session needs an approval or asks a question.
    pub needs_user: bool,
    /// A session stopped with an error.
    pub failed: bool,
    /// A model download finished or failed.
    pub downloads: bool,
    /// Use the system's notifications only while LOW is not the front application; a
    /// toast in the window otherwise.
    pub background_only: bool,
    /// Play a sound with each notification.
    pub sound: bool,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            finished: true,
            needs_user: true,
            failed: true,
            downloads: true,
            background_only: true,
            sound: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderType {
    OpenaiCompatible,
    LlamaServer,
    Ollama,
    Openai,
    Openrouter,
    /// Venice AI (`https://api.venice.ai/api/v1`), OpenAI-compatible with its own
    /// `venice_parameters`.
    Venice,
    Anthropic,
    /// A ChatGPT plan, used after `low auth login chatgpt`. Its `base_url`, `headers` and
    /// `api_key_env` are ignored, so the sign-in's token only ever goes to OpenAI; `models`
    /// is honoured.
    Chatgpt,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(rename = "type")]
    pub kind: ProviderType,
    #[serde(default)]
    pub base_url: Option<String>,
    /// Environment variable holding the API key. Keys never go in this file.
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// Extra HTTP headers sent with every request.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Context windows the server does not report.
    #[serde(default)]
    pub models: Vec<ModelEntry>,
    /// Model ids left out of the pickers (the Providers page's "Models" toggles).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
    /// How large request bodies are sent (the ChatGPT plan route).
    #[serde(default, skip_serializing_if = "BodyEncoding::is_auto")]
    pub body_encoding: BodyEncoding,
    /// Whether this provider's own web search is offered ([`ProviderConfig::offers_search`]).
    /// Left out: on for the providers that have one, off for a ChatGPT plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_search: Option<bool>,
    /// Sub-agents at once on this provider, 1 to 24, in place of `[agents] parallel` (and of
    /// the one slot a server on a private address gets). Left out: those decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel: Option<u32>,
}

impl ProviderConfig {
    /// `[providers.<id>] web_search`: whether the provider's own web search may be offered
    /// (`[tools] web_search`, the profile, the rules and the model still decide). A ChatGPT
    /// plan is off until it is set to true; any other provider is on until set to false.
    pub fn offers_search(pc: Option<&ProviderConfig>, chatgpt: bool) -> bool {
        pc.and_then(|p| p.web_search).unwrap_or(!chatgpt)
    }
}

/// Per-model facts a server does not report, e.g. `{ id = "my-model", context_window = 32768 }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    #[serde(default)]
    pub context_window: Option<u32>,
    /// The model reads images, where the server does not say (plan-attachments 6.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    /// The model reads a PDF itself, where the server does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepAlive {
    /// Stop managed servers when the session ends.
    #[default]
    Session,
    /// Leave them running for the next session.
    Always,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalConfig {
    /// Default llama-server binary (per-model `binary` wins).
    pub server_binary: Option<PathBuf>,
    pub keep_alive: KeepAlive,
    pub models: Vec<LocalModel>,
    /// Fixed port for managed servers; default picks a free one.
    pub port: Option<u16>,
    /// GPU memory left free for the OS and other apps.
    pub gpu_headroom_mib: u64,
    /// A server LOW started stops after this many minutes without a turn; 0 never.
    pub idle_minutes: u32,
}

impl Default for LocalConfig {
    fn default() -> Self {
        Self {
            server_binary: None,
            keep_alive: KeepAlive::Session,
            models: Vec::new(),
            port: None,
            gpu_headroom_mib: 1024,
            idle_minutes: 15,
        }
    }
}

/// `ctx = "auto"` or `ctx = 65536`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CtxSetting {
    Fixed(u32),
    Named(String),
}

impl Default for CtxSetting {
    fn default() -> Self {
        CtxSetting::Named("auto".into())
    }
}

impl CtxSetting {
    /// `None` means "let the fit calculator choose".
    pub fn fixed(&self) -> Option<u32> {
        match self {
            CtxSetting::Fixed(n) => Some(*n),
            CtxSetting::Named(s) => s.parse().ok(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalModel {
    pub id: String,
    pub path: PathBuf,
    #[serde(default)]
    pub binary: Option<PathBuf>,
    #[serde(default)]
    pub ctx: CtxSetting,
    /// KV cache type override: `f16`, `q8_0` or `q4_0`.
    #[serde(default)]
    pub kv: Option<String>,
    #[serde(default)]
    pub thinking: Option<ThinkingProfile>,
    #[serde(default)]
    pub sampling: SamplingProfiles,
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// Where the file came from (written by `low local pull`; informational).
    #[serde(default)]
    pub source: Option<String>,
    /// Measured prompt-reading speed (written by `low local bench`).
    #[serde(default)]
    pub read_tps: Option<f32>,
    /// Measured generation speed.
    #[serde(default)]
    pub gen_tps: Option<f32>,
    /// The model's projector file, which lets it read images: the server is started with
    /// `--mmproj <path>` (plan-attachments 6.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmproj: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingStyle {
    /// llama.cpp `chat_template_kwargs`.
    #[default]
    TemplateKwargs,
    /// The model always reasons; no control.
    AlwaysOn,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThinkingProfile {
    #[serde(default)]
    pub style: ThinkingStyle,
    /// Levels the template understands, e.g. `["low", "medium", "xhigh"]`.
    #[serde(default)]
    pub levels: Vec<ReasoningLevel>,
    /// Key that carries the level, e.g. `reasoning_effort`.
    #[serde(default = "default_level_key")]
    pub level_key: String,
    /// Kwargs used when no level is chosen.
    #[serde(default)]
    pub default: Option<Kwargs>,
    /// Kwargs that turn thinking off, e.g. `{ enable_thinking = false }`.
    #[serde(default)]
    pub off: Option<Kwargs>,
}

fn default_level_key() -> String {
    "reasoning_effort".into()
}

impl ThinkingProfile {
    /// The `chat_template_kwargs` for a level (`None` = model default).
    pub fn kwargs(&self, level: Option<ReasoningLevel>) -> Option<Kwargs> {
        if self.style != ThinkingStyle::TemplateKwargs {
            return None;
        }
        match level {
            None => self.default.clone(),
            Some(ReasoningLevel::Off) => self.off.clone(),
            Some(l) => {
                // Use the nearest supported level at or below the request.
                let chosen = self
                    .levels
                    .iter()
                    .copied()
                    .filter(|x| *x != ReasoningLevel::Off && *x <= l)
                    .max()
                    .or_else(|| {
                        self.levels
                            .iter()
                            .copied()
                            .filter(|x| *x != ReasoningLevel::Off)
                            .min()
                    })?;
                let mut m = Kwargs::new();
                m.insert(
                    self.level_key.clone(),
                    serde_json::Value::String(chosen.as_str().into()),
                );
                Some(m)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SamplingProfiles {
    #[serde(default)]
    pub thinking: Option<Sampling>,
    #[serde(default)]
    pub plain: Option<Sampling>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextConfig {
    /// Cloud windows are capped here even when the model allows more.
    pub cloud_max_tokens: u32,
    /// Local tool results are capped to what can be read in this many seconds.
    pub max_read_secs_per_result: f32,
    pub cloud_result_cap: u32,
    pub warn_pct: u8,
    pub compact_pct_local: u8,
    pub compact_pct_cloud: u8,
    pub auto_compact: bool,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            cloud_max_tokens: 200_000,
            max_read_secs_per_result: 15.0,
            cloud_result_cap: 10_000,
            warn_pct: 70,
            compact_pct_local: 90,
            compact_pct_cloud: 80,
            auto_compact: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionsConfig {
    /// `allow-all` applies only in a folder where Allow everything was confirmed (the
    /// mode picker asks, once per folder); elsewhere a chat starts in Ask, and says why.
    pub default_mode: PermissionMode,
    pub allow: Vec<String>,
    pub ask: Vec<String>,
    pub deny: Vec<String>,
    /// Extra directories the agent may write to.
    pub add_dirs: Vec<PathBuf>,
}

/// `[providers.<id>]`, a built-in id's `type` taken from its id when it is left out.
fn providers<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, ProviderConfig>, D::Error> {
    use serde::de::Error;
    let raw = BTreeMap::<String, serde_json::Value>::deserialize(d)?;
    raw.into_iter()
        .map(|(id, mut v)| {
            if let serde_json::Value::Object(t) = &mut v
                && !t.contains_key("type")
                && let Some(kind) = crate::secrets::builtin_kind(&id)
            {
                t.insert(
                    "type".into(),
                    serde_json::to_value(kind).map_err(D::Error::custom)?,
                );
            }
            let p = ProviderConfig::deserialize(v)
                .map_err(|e| D::Error::custom(format!("providers.{id}: {e}")))?;
            Ok((id, p))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    /// File names checked per directory, first match wins.
    pub files: Vec<String>,
    pub budget_local: u32,
    pub budget_cloud: u32,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            files: vec!["LOW.md".into(), "AGENTS.md".into()],
            budget_local: 2_000,
            budget_cloud: 8_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnthropicConfig {
    /// Server-side refusal fallbacks: `"default"`, or `"off"`.
    pub fallbacks: String,
}

impl Default for AnthropicConfig {
    fn default() -> Self {
        Self {
            fallbacks: "default".into(),
        }
    }
}

/// `[mcp]`. The caps are config.toml only; `.low/settings.toml` may add servers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    /// Most MCP tools offered to a cloud model.
    pub max_tools_full: u32,
    /// Most tokens the MCP tools' specs may cost a cloud model's prompt.
    pub max_tokens_full: u32,
    /// Most MCP tools offered to a local model; 0 offers none.
    pub max_tools_lean: u32,
    pub max_tokens_lean: u32,
    /// A server with no call for this many minutes is stopped (restarted by the next).
    pub idle_minutes: u32,
    /// `[mcp.servers.<name>]`, by name. Names match `[A-Za-z0-9_-]{1,32}` and hold no `__`.
    pub servers: BTreeMap<String, McpServer>,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            max_tools_full: 40,
            max_tokens_full: 6_000,
            max_tools_lean: 8,
            max_tokens_lean: 1_000,
            idle_minutes: 10,
            servers: BTreeMap::new(),
        }
    }
}

/// `[mcp.servers.<name>]`: a server run as a child process (`command`) or reached over
/// Streamable HTTP (`url`). Exactly one of the two must be set; that is checked when the
/// server is used, and shown as its error, so config.toml still loads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServer {
    pub command: Option<String>,
    pub args: Vec<String>,
    /// Extra environment for the child; not for secrets.
    pub env: BTreeMap<String, String>,
    /// The saved key is passed to the child in this variable.
    pub key_var: Option<String>,
    pub url: Option<String>,
    /// Static HTTP headers; not for secrets.
    pub headers: BTreeMap<String, String>,
    /// The header the key goes in; `Authorization: Bearer <key>` when left out.
    pub key_header: Option<String>,
    /// Read the key from this variable of LOW's environment before the saved one.
    pub key_env: Option<String>,
    /// Globs of the server's tools to offer; empty offers all.
    pub tools: Vec<String>,
    /// Globs of tools never offered.
    pub exclude: Vec<String>,
    /// Seconds one call may take (at most 600).
    pub timeout_secs: u32,
    /// Seconds the server may take to start and answer its first request.
    pub start_timeout_secs: u32,
    pub enabled: bool,
    /// Pin the protocol version (e.g. `2025-11-25`) instead of probing for it.
    pub protocol: Option<String>,
    /// Where it was configured. Not a key: [`crate::config::project::apply`] sets
    /// `project` on the servers a project's settings add.
    #[serde(skip)]
    pub scope: low_types::McpScope,
}

impl Default for McpServer {
    fn default() -> Self {
        Self {
            command: None,
            args: Vec::new(),
            env: BTreeMap::new(),
            key_var: None,
            url: None,
            headers: BTreeMap::new(),
            key_header: None,
            key_env: None,
            tools: Vec::new(),
            exclude: Vec::new(),
            timeout_secs: 60,
            start_timeout_secs: 30,
            enabled: true,
            protocol: None,
            scope: low_types::McpScope::User,
        }
    }
}

/// `[hooks]`: lists of commands. config.toml's come first, then `.low/settings.toml`'s,
/// then `.low/settings.local.toml`'s.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HooksConfig {
    /// `[[hooks.pre_tool_use]]`: before a tool call, before its permission check. Exit 2
    /// blocks the call.
    pub pre_tool_use: Vec<Hook>,
    /// `[[hooks.post_tool_use]]`: after a tool call. Exit 2 adds its stderr to the result.
    pub post_tool_use: Vec<Hook>,
    /// `[[hooks.stop]]`: when a turn ends.
    pub stop: Vec<Hook>,
}

impl HooksConfig {
    pub fn is_empty(&self) -> bool {
        self.pre_tool_use.is_empty() && self.post_tool_use.is_empty() && self.stop.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hook {
    /// A permission rule (`bash(git push*)`, `edit(src/**)`, `mcp(tracker:*)`); left out,
    /// every tool.
    #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    /// Run with `sh -c` (`cmd /C` on Windows) in the project folder.
    pub command: String,
    /// Default 30, at most 600.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
}

/// `[sandbox]` (config.toml only).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SandboxToml", into = "SandboxToml")]
pub struct SandboxConfig {
    /// Run `bash` and `!` commands in the OS sandbox.
    pub enabled: bool,
    /// Let sandboxed commands use the network directly: `network = true` (or `"on"`).
    pub network: bool,
    /// `network = "allowlist"`: sandboxed commands reach only the domains allowed, through
    /// LOW's proxy (plan-windows-shell 2.5, lane K2). `network` is false then.
    pub allowlist: bool,
    /// LOW's named sets of domains the allowlist takes (`rust`, `npm`); none until chosen.
    pub allow_sets: Vec<String>,
    /// Domains the allowlist takes besides the sets (`internal.example.com`,
    /// `10.1.2.3:8443`); each covers its subdomains.
    pub allow_domains: Vec<String>,
    /// A `bash` call that leaves the sandbox (`outside_sandbox`) asks every time, in
    /// every mode, Allow everything included. Off: Allow everything lets it run, and the
    /// other modes can allow its pattern for the session.
    pub always_ask_to_leave: bool,
}

impl SandboxConfig {
    /// `network` as a mode.
    pub fn net(&self) -> NetMode {
        if self.network {
            NetMode::On
        } else if self.allowlist {
            NetMode::Allowlist
        } else {
            NetMode::Off
        }
    }

    /// Set `network` from a mode.
    pub fn set_net(&mut self, net: NetMode) {
        self.network = net == NetMode::On;
        self.allowlist = net == NetMode::Allowlist;
    }
}

/// `[sandbox]` as config.toml writes it: `network` is a bool, as before the allowlist, or
/// one of `"off"`, `"on"` and `"allowlist"`. It is written back as a bool unless it is the
/// allowlist, and the lists only when they hold something, so an older file reads and
/// writes as it did.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SandboxToml {
    enabled: bool,
    network: NetworkToml,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    allow_sets: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    allow_domains: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    always_ask_to_leave: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NetworkToml(NetMode);

impl Serialize for NetworkToml {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            NetMode::Allowlist => s.serialize_str("allowlist"),
            m => s.serialize_bool(m == NetMode::On),
        }
    }
}

impl<'de> Deserialize<'de> for NetworkToml {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = NetworkToml;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str(r#"true, false, "off", "on" or "allowlist""#)
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<NetworkToml, E> {
                Ok(NetworkToml(NetMode::from_bool(v)))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<NetworkToml, E> {
                NetMode::ALL
                    .into_iter()
                    .find(|m| m.word() == v)
                    .map(NetworkToml)
                    .ok_or_else(|| E::invalid_value(serde::de::Unexpected::Str(v), &self))
            }
        }
        d.deserialize_any(V)
    }
}

impl From<SandboxToml> for SandboxConfig {
    fn from(t: SandboxToml) -> Self {
        let mut c = SandboxConfig {
            enabled: t.enabled,
            allow_sets: t.allow_sets,
            allow_domains: t.allow_domains,
            always_ask_to_leave: t.always_ask_to_leave,
            ..Default::default()
        };
        c.set_net(t.network.0);
        c
    }
}

impl From<SandboxConfig> for SandboxToml {
    fn from(c: SandboxConfig) -> Self {
        SandboxToml {
            enabled: c.enabled,
            network: NetworkToml(c.net()),
            allow_sets: c.allow_sets,
            allow_domains: c.allow_domains,
            always_ask_to_leave: c.always_ask_to_leave,
        }
    }
}

/// `[agents]` (config.toml only): the `task` tool, which runs a read-only sub-agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentsConfig {
    pub enabled: bool,
    /// Offer it to local models too. On, LOW's own llama-server gets a slot for each
    /// sub-agent the computer can run beside the conversation (`low_local::fit::
    /// local_parallel`); off, it keeps one slot, which a sub-agent would share with the
    /// conversation and push it out of the cache.
    pub local: bool,
    /// Sub-agents at once on a cloud model, 1 to 24 ([`AgentsConfig::parallel`] clamps). A
    /// local model's number comes from the computer, never from this.
    pub parallel: u32,
    /// Model steps a sub-agent takes at most; at the limit it is asked for its report.
    pub max_steps: u32,
    pub timeout_secs: u64,
    /// Prompt tokens over the child's run; 0 for no limit.
    pub max_tokens: u64,
    /// Input tokens of all the sub-agents one message starts; 0 for no limit. Three million
    /// by default, so 24 at once each have room for more than a short job.
    pub turn_max_tokens: u64,
    /// Their time together, not counting time spent waiting for the user; 0 for no limit.
    pub turn_timeout_secs: u64,
    /// Their cost together, in dollars, on a model paid per token; 0 for no limit.
    pub turn_max_cost_usd: f64,
    /// The built-in tools a sub-agent gets.
    pub tools: Vec<String>,
}

impl AgentsConfig {
    /// `parallel` as it applies: clamped to 1 to 24 (`subagent::PARALLEL_MAX`).
    pub fn parallel(&self) -> u32 {
        self.parallel.clamp(1, crate::subagent::PARALLEL_MAX)
    }
}

impl Default for AgentsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            local: false,
            parallel: 8,
            max_steps: 40,
            timeout_secs: 900,
            max_tokens: 300_000,
            turn_max_tokens: 3_000_000,
            turn_timeout_secs: 1800,
            turn_max_cost_usd: 0.0,
            tools: ["bash", "fetch", "glob", "grep", "read"]
                .map(String::from)
                .to_vec(),
        }
    }
}

/// `[agent]`: how the agent works and talks to you while it works (plan-frontier 3.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    /// After five tool steps in a row with nothing said, the engine reminds the model to
    /// say in a few words what it is doing (at most twice a turn; never headless). `off`
    /// leaves it silent.
    pub narrate: Narrate,
    /// Model requests one message may make; at the limit the model is asked, once more
    /// and without running tools, what is done and what is not. `--max-steps` overrides
    /// it.
    pub max_steps: u32,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            narrate: Narrate::default(),
            max_steps: 200,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Narrate {
    #[default]
    On,
    Off,
}

/// `[usage]` (config.toml only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageConfig {
    /// Keep every request's tokens and cost in `<state>/usage/`. Off: session logs still
    /// keep their records, but nothing goes to the history.
    pub record: bool,
}

impl Default for UsageConfig {
    fn default() -> Self {
        Self { record: true }
    }
}

impl UsageConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One price row, per million tokens in USD: a `[[prices]]` entry of config.toml, and a
/// row of LOW's own `prices.toml`. Unknown keys are refused.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceEntry {
    /// A provider type (`anthropic`, `openai`, `openai-compatible`, ...) or, in config.toml,
    /// a provider's own name from `[providers]`.
    pub provider: String,
    /// An exact model id, or a prefix ending in `*`.
    pub model: String,
    pub input: f64,
    pub output: f64,
    /// Left out: billed as input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    /// Cache writes at the default lifetime. Left out: billed as input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
    /// Cache writes at the longer lifetime (Anthropic 1 h, OpenAI 12 h). Left out: billed
    /// as `cache_write`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_long: Option<f64>,
    /// Left out: reasoning tokens bill inside output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<f64>,
    /// Above this many prompt tokens a request has no price (its long-context price is not
    /// known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_prompt: Option<u64>,
    /// The day the price page was read, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    /// The price page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Different prices above a prompt size.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tier: Vec<PriceTierEntry>,
}

/// `[[prices.tier]]`: a price for prompts above `above` tokens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceTierEntry {
    pub above: u64,
    pub input: f64,
    pub output: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_long: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<f64>,
}

impl Config {
    pub fn local_model(&self, id: &str) -> Option<&LocalModel> {
        self.local.models.iter().find(|m| m.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
default_model = "local/bonsai-2.5-27b"

[ui]
theme = "low-light"

[providers.openrouter]
type = "openrouter"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"

[[local.models]]
id = "bonsai-2.5-27b"
path = "/models/bonsai.gguf"
ctx = "auto"
[local.models.thinking]
levels = ["low", "medium", "xhigh"]
default = { reasoning_effort = "medium" }
off = { enable_thinking = false }
[local.models.sampling.thinking]
temperature = 1.0
top_k = 20
"#;

    #[test]
    fn parses_sample_config() {
        let c: Config = toml::from_str(SAMPLE).unwrap();
        assert_eq!(c.default_model.as_deref(), Some("local/bonsai-2.5-27b"));
        assert_eq!(c.ui.theme, "low-light");
        assert_eq!(c.providers["openrouter"].kind, ProviderType::Openrouter);
        // A built-in id may leave out its type; any other id may not.
        let o: Config = toml::from_str("[providers.openai]\nhide = [\"gpt-4o\"]\n").unwrap();
        assert_eq!(o.providers["openai"].kind, ProviderType::Openai);
        assert_eq!(o.providers["openai"].hide, ["gpt-4o"]);
        let e = toml::from_str::<Config>("[providers.mine]\nbase_url = \"http://x\"\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("providers.mine") && e.contains("type"), "{e}");
        let m = c.local_model("bonsai-2.5-27b").unwrap();
        assert_eq!(m.ctx.fixed(), None);
        assert_eq!(m.sampling.thinking.as_ref().unwrap().top_k, Some(20));
        assert_eq!(c.context.cloud_max_tokens, 200_000);
    }

    #[test]
    fn thinking_kwargs_map_levels() {
        let c: Config = toml::from_str(SAMPLE).unwrap();
        let t = c
            .local_model("bonsai-2.5-27b")
            .unwrap()
            .thinking
            .clone()
            .unwrap();
        assert_eq!(t.kwargs(None).unwrap()["reasoning_effort"], "medium");
        assert_eq!(
            t.kwargs(Some(ReasoningLevel::Off)).unwrap()["enable_thinking"],
            false
        );
        assert_eq!(
            t.kwargs(Some(ReasoningLevel::High)).unwrap()["reasoning_effort"],
            "medium"
        );
        assert_eq!(
            t.kwargs(Some(ReasoningLevel::Max)).unwrap()["reasoning_effort"],
            "xhigh"
        );
    }

    #[test]
    fn empty_config_is_valid() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.permissions.default_mode, PermissionMode::Ask);
    }

    /// `allow-all` reads; where it applies is the session's choice (`wiring`).
    #[test]
    fn allow_all_can_be_the_default_mode() {
        let text = "[permissions]\ndefault_mode = \"allow-all\"\n";
        let c: Config = toml::from_str(text).unwrap();
        assert_eq!(c.permissions.default_mode, PermissionMode::AllowAll);
        let c: Config = toml::from_str("[permissions]\ndefault_mode = \"auto\"\n").unwrap();
        assert_eq!(c.permissions.default_mode, PermissionMode::Auto);
    }

    #[test]
    fn keys_take_one_chord_a_list_or_none() {
        let c: Config = toml::from_str(
            "[ui]\nfrontend = \"app\"\n[keys]\n\"app.palette\" = \"cmd+shift+p\"\n\
             \"session.switcher\" = [\"ctrl+tab\", \"ctrl+shift+tab\"]\n\"turn.stop\" = []\n",
        )
        .unwrap();
        assert_eq!(c.ui.frontend, Frontend::Gui);
        assert_eq!(c.keys["app.palette"].chords(), ["cmd+shift+p"]);
        assert_eq!(c.keys["session.switcher"].chords().len(), 2);
        assert!(c.keys["turn.stop"].chords().is_empty());
        assert!(Config::default().keys.is_empty());
    }

    #[test]
    fn app_and_ui_keys_default_as_the_settings_pages_show_them() {
        let c: Config = toml::from_str("").unwrap();
        let a = &c.app;
        assert_eq!(a.default_view, DefaultView::Rich);
        assert_eq!(a.on_start, OnStart::Reopen);
        assert_eq!(a.send_key, SendKey::Enter);
        assert_eq!(a.density, Density::Comfortable);
        assert_eq!(a.text_scale.percent(), 100);
        assert!(!a.wide_transcript);
        assert_eq!(a.tool_steps, ToolSteps::Grouped);
        assert!(!a.wrap_code);
        assert!(!a.reduce_motion);
        assert_eq!(a.low_memory, LowMemory::Auto);
        assert_eq!(a.renderer, Renderer::Auto);
        let n = &a.notify;
        assert!(n.finished && n.needs_user && n.failed && n.downloads);
        assert!(n.background_only);
        assert!(!n.sound);
        assert!(!c.ui.follow_system);
        assert_eq!(c.ui.theme_light, "low-light");
        assert_eq!(c.ui.theme_dark, "low-dark");
        assert!(c.ui.mouse);
        assert_eq!(c.default_effort, None);
        // The frontier round's keys (plan-frontier 6, rows S2).
        assert_eq!(c.ui.reasoning, ThinkingDisplay::Notes);
        assert_eq!(c.ui.intro, IntroSetting::Always);
        assert_eq!(a.intro, IntroSetting::Always);
        assert_eq!(a.motion, MotionSetting::Auto);
        assert_eq!(c.cache, CachePlan::default());
        assert_eq!(c.agent.narrate, Narrate::On);
        assert_eq!((c.agent.max_steps, c.agents.max_steps), (200, 40));
    }

    #[test]
    fn the_reasoning_launch_motion_cache_and_narration_keys_parse() {
        let c: Config = toml::from_str(
            r#"
[ui]
reasoning = "summaries"
intro = "never"

[app]
intro = "once"
motion = "reduced"

[cache]
tail_ttl = "1h"

[agent]
narrate = "off"
max_steps = 500
"#,
        )
        .unwrap();
        assert_eq!(c.ui.reasoning, ThinkingDisplay::Summaries);
        assert_eq!(c.ui.intro, IntroSetting::Never);
        assert_eq!(c.app.intro, IntroSetting::Once);
        assert_eq!(c.app.motion, MotionSetting::Reduced);
        assert_eq!(
            (c.cache.stable_ttl, c.cache.tail_ttl),
            (low_types::CacheTtl::Long, low_types::CacheTtl::Long)
        );
        assert_eq!(c.agent.narrate, Narrate::Off);
        assert_eq!(c.agent.max_steps, 500);
        assert!(toml::from_str::<Config>("[cache]\nstable_ttl = \"2h\"").is_err());
    }

    #[test]
    fn attachments_parse_and_are_left_out_while_default() {
        let c: Config = toml::from_str(
            r#"
            [attachments]
            image_detail = "standard"
            pdf = "text"
            strip_metadata = false
            keep_days = 0

            [providers.lab]
            type = "openai-compatible"
            base_url = "http://localhost:8080/v1"
            models = [{ id = "pixtral", vision = true, pdf = false }]

            [[local.models]]
            id = "gemma"
            path = "/m/gemma.gguf"
            mmproj = "/m/mmproj-gemma.gguf"
            "#,
        )
        .unwrap();
        assert_eq!(c.attachments.image_detail, ImageDetail::Standard);
        assert_eq!(c.attachments.pdf, PdfSetting::Text);
        assert!(!c.attachments.strip_metadata);
        assert_eq!(
            (c.attachments.max_file_mb, c.attachments.keep_days),
            (30, 0)
        );
        let m = &c.providers["lab"].models[0];
        assert_eq!((m.vision, m.pdf), (Some(true), Some(false)));
        assert_eq!(
            c.local.models[0].mmproj.as_deref(),
            Some(std::path::Path::new("/m/mmproj-gemma.gguf"))
        );
        let plain = serde_json::to_value(Config::default()).unwrap();
        assert!(plain.get("attachments").is_none());
        assert!(toml::from_str::<Config>("[attachments]\npdf = \"always\"").is_err());
    }

    #[test]
    fn app_and_ui_keys_parse() {
        let c: Config = toml::from_str(
            r#"
default_effort = "xhigh"

[ui]
follow_system = true
theme_light = "paper"
theme_dark = "ink"
mouse = false

[app]
default_view = "terminal"
on_start = "new"
send_key = "mod_enter"
density = "compact"
text_scale = 125
wide_transcript = true
tool_steps = "open"
wrap_code = true
reduce_motion = true
low_memory = "on"
renderer = "opengl"

[app.notify]
finished = false
needs_user = false
failed = false
downloads = false
background_only = false
sound = true
"#,
        )
        .unwrap();
        assert_eq!(c.default_effort, Some(ReasoningLevel::XHigh));
        assert!(c.ui.follow_system);
        assert_eq!(
            (c.ui.theme_light.as_str(), c.ui.theme_dark.as_str()),
            ("paper", "ink")
        );
        assert!(!c.ui.mouse);
        let a = &c.app;
        assert_eq!(a.default_view, DefaultView::Terminal);
        assert_eq!(a.on_start, OnStart::New);
        assert_eq!(a.send_key, SendKey::ModEnter);
        assert_eq!(a.density, Density::Compact);
        assert_eq!(a.text_scale, TextScale::new(125).unwrap());
        assert_eq!(a.text_scale.factor(), 1.25);
        assert!(a.wide_transcript && a.wrap_code && a.reduce_motion);
        assert_eq!(a.tool_steps, ToolSteps::Open);
        assert_eq!(a.low_memory, LowMemory::On);
        assert_eq!(a.renderer, Renderer::Opengl);
        assert_eq!(
            toml::from_str::<Config>("[app]\nrenderer = \"wgpu\"")
                .unwrap()
                .app
                .renderer,
            Renderer::Wgpu
        );
        assert_eq!(
            a.notify,
            NotifyConfig {
                finished: false,
                needs_user: false,
                failed: false,
                downloads: false,
                background_only: false,
                sound: true,
            }
        );
        // The bridge's settings.get sends the same keys, defaults filled in.
        let json = serde_json::to_value(Config::default()).unwrap();
        assert_eq!(json["app"]["text_scale"], 100);
        assert_eq!(json["app"]["send_key"], "enter");
        assert_eq!(json["app"]["renderer"], "auto");
        assert_eq!(json["app"]["notify"]["background_only"], true);
        assert_eq!(json["ui"]["theme_dark"], "low-dark");
    }

    #[test]
    fn the_sub_agents_parallel_and_turn_keys_parse_with_defaults_and_clamp() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c.agents.parallel, 8);
        assert_eq!(c.agents.parallel(), 8);
        assert_eq!(c.agents.turn_max_tokens, 3_000_000);
        assert_eq!(c.agents.turn_timeout_secs, 1800);
        assert_eq!(c.agents.turn_max_cost_usd, 0.0);

        let c: Config = toml::from_str(
            r#"
[agents]
parallel = 30
turn_max_tokens = 0
turn_timeout_secs = 600
turn_max_cost_usd = 2.5

[providers.together]
type = "openai-compatible"
base_url = "https://api.together.xyz/v1"
parallel = 2
"#,
        )
        .unwrap();
        assert_eq!((c.agents.parallel, c.agents.parallel()), (30, 24));
        assert_eq!(c.agents.turn_max_tokens, 0);
        assert_eq!(c.agents.turn_timeout_secs, 600);
        assert_eq!(c.agents.turn_max_cost_usd, 2.5);
        assert_eq!(c.providers["together"].parallel, Some(2));
        let c: Config = toml::from_str("[agents]\nparallel = 0\nturn_max_cost_usd = 3\n").unwrap();
        assert_eq!(c.agents.parallel(), 1);
        assert_eq!(
            c.agents.turn_max_cost_usd, 3.0,
            "a whole number of dollars reads"
        );
    }

    #[test]
    fn wave_five_tables_parse_with_defaults() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c.mcp.max_tools_full, 40);
        assert_eq!(c.mcp.max_tokens_lean, 1_000);
        assert!(c.mcp.servers.is_empty() && c.hooks.is_empty());
        assert!(!c.sandbox.enabled && !c.sandbox.network);
        assert!(c.agents.enabled && !c.agents.local);
        assert_eq!(c.agents.tools, ["bash", "fetch", "glob", "grep", "read"]);
        assert_eq!(c.app.check_updates, CheckUpdates::Never);

        let c: Config = toml::from_str(
            r#"
[app]
check_updates = "never"

[mcp]
max_tools_lean = 0

[mcp.servers.files]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "."]
env = { LOG_LEVEL = "warn" }
tools = ["read_*"]

[mcp.servers.tracker]
url = "https://mcp.example.com/mcp"
headers = { "X-Team" = "core" }
key_header = "X-API-Key"
protocol = "2025-11-25"
enabled = false

[[hooks.pre_tool_use]]
match = "bash(git push*)"
command = "scripts/check-push.sh"
timeout_secs = 30

[[hooks.stop]]
command = "notify-send LOW done"

[sandbox]
enabled = true

[agents]
max_steps = 5
"#,
        )
        .unwrap();
        assert_eq!(c.mcp.max_tools_lean, 0);
        let files = &c.mcp.servers["files"];
        assert_eq!(files.command.as_deref(), Some("npx"));
        assert_eq!((files.timeout_secs, files.start_timeout_secs), (60, 30));
        assert!(files.enabled);
        assert!(!c.mcp.servers["tracker"].enabled);
        let pre = &c.hooks.pre_tool_use[0];
        assert_eq!(pre.matcher.as_deref(), Some("bash(git push*)"));
        assert_eq!(pre.timeout_secs, Some(30));
        assert_eq!(c.hooks.stop[0].matcher, None);
        assert!(c.sandbox.enabled);
        assert_eq!(c.agents.max_steps, 5);
        assert!(toml::from_str::<Config>("[app]\ncheck_updates = \"weekly\"").is_err());
    }

    #[test]
    fn app_values_outside_the_choices_are_refused() {
        for bad in [
            "[app]\ntext_scale = 105",
            "[app]\ntext_scale = 1.25",
            "[app]\ntext_scale = -100",
            "[app]\ndensity = \"dense\"",
            "[app]\nlow_memory = \"maybe\"",
            "[app]\nsend_key = \"space\"",
            "[app]\ntool_steps = \"hidden\"",
            "[app]\ndefault_view = \"web\"",
            "[app]\non_start = \"last\"",
            "[app]\nrenderer = \"glow\"",
            "[app.notify]\nsound = \"loud\"",
            "default_effort = \"extreme\"",
        ] {
            assert!(toml::from_str::<Config>(bad).is_err(), "{bad}");
        }
        let e = toml::from_str::<Config>("[app]\ntext_scale = 105").unwrap_err();
        assert!(
            e.to_string().contains("85, 92, 100, 110, 125 or 150"),
            "{e}"
        );
        for step in TextScale::STEPS {
            let c: Config = toml::from_str(&format!("[app]\ntext_scale = {step}")).unwrap();
            assert_eq!(c.app.text_scale.percent(), step);
        }
    }

    #[test]
    fn sandbox_network_reads_a_bool_or_a_mode_and_writes_old_files_back_as_they_were() {
        for (text, net) in [
            ("", NetMode::Off),
            ("network = false", NetMode::Off),
            ("network = true", NetMode::On),
            (r#"network = "off""#, NetMode::Off),
            (r#"network = "on""#, NetMode::On),
            (r#"network = "allowlist""#, NetMode::Allowlist),
        ] {
            let c: Config = toml::from_str(&format!("[sandbox]\nenabled = true\n{text}")).unwrap();
            assert_eq!(c.sandbox.net(), net, "{text}");
            assert_eq!(c.sandbox.network, net == NetMode::On, "{text}");
        }
        assert!(toml::from_str::<Config>("[sandbox]\nnetwork = \"sometimes\"").is_err());
        let c: Config = toml::from_str(
            "[sandbox]\nnetwork = \"allowlist\"\nallow_sets = [\"rust\"]\nallow_domains = [\"internal.example.com\"]",
        )
        .unwrap();
        assert_eq!(c.sandbox.allow_sets, ["rust"]);
        assert_eq!(c.sandbox.allow_domains, ["internal.example.com"]);
        let json = serde_json::to_value(&c.sandbox).unwrap();
        assert_eq!(json["network"], "allowlist");
        // An older file's section is written back unchanged.
        let old = serde_json::to_value(&Config::default().sandbox).unwrap();
        assert_eq!(old, serde_json::json!({"enabled": false, "network": false}));
        let back: SandboxConfig = serde_json::from_value(json).unwrap();
        assert_eq!(back, c.sandbox);
    }

    #[test]
    fn shell_rewind_and_bell_have_the_plans_defaults_and_are_left_out_when_default() {
        let c = Config::default();
        assert_eq!(c.shell.windows, ShellChoice::Auto);
        assert_eq!((c.shell.timeout(), c.shell.max_timeout()), (120, 600));
        assert_eq!(c.shell.background_max, 8);
        assert!(c.rewind.commands);
        assert_eq!(
            (
                c.rewind.max_files,
                c.rewind.max_file_mb,
                c.rewind.max_scan_ms
            ),
            (20_000, 2, 1500)
        );
        assert_eq!(c.ui.bell, BellSetting::Unfocused);
        let json = serde_json::to_value(&c).unwrap();
        assert!(json.get("shell").is_none() && json.get("rewind").is_none());
        assert!(json["ui"].get("bell").is_none());
        let c: Config = toml::from_str(
            "[shell]\nwindows = \"git-bash\"\nmax_timeout_secs = 9000\ntimeout_secs = 7200\n[rewind]\ncommands = false\n[ui]\nbell = \"notify\"",
        )
        .unwrap();
        assert_eq!(c.shell.windows, ShellChoice::GitBash);
        assert_eq!((c.shell.timeout(), c.shell.max_timeout()), (3600, 3600));
        assert!(!c.rewind.commands);
        assert_eq!(c.ui.bell, BellSetting::Notify);
    }
}
