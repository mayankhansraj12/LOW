use clap::{Parser, Subcommand, ValueEnum};
use low_types::ReasoningLevel;

#[derive(Clone, Debug, Parser)]
#[command(
    name = "low",
    version,
    about = "A lean AI agent harness that runs well on low-end machines.",
    long_about = "LOW runs local GGUF models through llama.cpp and cloud models through \
                  OpenAI-compatible, Anthropic and OpenAI APIs, with a context system \
                  designed around slow prompt reading."
)]
pub struct Cli {
    /// Run one prompt non-interactively and print the answer.
    #[arg(short = 'p', long = "print", value_name = "PROMPT")]
    pub print: Option<String>,

    /// Model to use, as `provider/model`.
    #[arg(short = 'm', long, value_name = "PROVIDER/MODEL", global = true)]
    pub model: Option<String>,

    /// Talk to an OpenAI-compatible server directly (llama-server, Ollama, LM Studio...).
    #[arg(long, value_name = "URL", global = true)]
    pub base_url: Option<String>,

    /// Environment variable holding the API key for `--base-url`.
    #[arg(long, value_name = "VAR", global = true)]
    pub api_key_env: Option<String>,

    /// Reasoning effort: off, low, medium, high, xhigh or max.
    #[arg(long, value_name = "LEVEL", global = true)]
    pub effort: Option<ReasoningLevel>,

    /// Output format for `-p`.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub output_format: OutputFormat,

    /// Extra system prompt text.
    #[arg(long, value_name = "TEXT")]
    pub system: Option<String>,

    /// Maximum output tokens per model request [default: 32000 for a Claude model on
    /// Anthropic's API, 8192 elsewhere].
    #[arg(long, value_name = "N")]
    pub max_tokens: Option<u32>,

    /// Print the model's reasoning (to stderr) in `-p` text mode.
    #[arg(long)]
    pub show_thinking: bool,

    /// Advanced: run as one of your own profiles in <config>/profiles (docs/profiles.md).
    /// LOW's own, `low`, is the default and works for every task.
    #[arg(long, value_name = "ID", global = true)]
    pub profile: Option<String>,

    /// Permission mode: plan, ask, accept-edits, auto or allow-all.
    #[arg(long, value_name = "MODE", global = true)]
    pub mode: Option<low_types::PermissionMode>,

    /// Allow a tool call pattern without asking, e.g. `bash(cargo test*)` (repeatable).
    #[arg(long = "allow", value_name = "RULE", global = true)]
    pub allow: Vec<String>,

    /// Permit `auto` mode without the OS sandbox's check (use with care).
    #[arg(long, global = true)]
    pub dangerously_auto: bool,

    /// Permit `allow-all` mode without the project's confirmation; a headless run
    /// (`-p --mode allow-all`) needs it. Implies --dangerously-auto.
    #[arg(long, global = true)]
    pub dangerously_allow_all: bool,

    /// Maximum model requests per message [default: `[agent] max_steps`, 200]. At the
    /// limit the model is asked, without tools, what is done and what is not.
    #[arg(long, value_name = "N")]
    pub max_steps: Option<u32>,

    /// Answer directly without tools (plain chat).
    #[arg(long)]
    pub no_tools: bool,

    /// Attach a file to the `-p` prompt: an image, a PDF, a document, a spreadsheet, text
    /// (repeatable). `PATH:3-5` sends pages 3 to 5. A file that cannot go stops the run
    /// with exit code 2.
    #[arg(long = "attach", value_name = "PATH")]
    pub attach: Vec<String>,

    /// Continue the most recent session in this folder.
    #[arg(short = 'c', long = "continue", global = true)]
    pub continue_last: bool,

    /// Resume a session by id (see `low sessions`).
    #[arg(short = 'r', long = "resume", value_name = "ID", global = true)]
    pub resume: Option<String>,

    #[command(subcommand)]
    pub command: Option<Cmd>,
}

#[derive(Clone, Debug, Subcommand)]
pub enum AuthCmd {
    /// Save an API key (read without echo; or pipe it on stdin).
    Set {
        /// Provider id, e.g. anthropic, openai, openrouter, venice.
        provider: String,
    },
    /// Show which providers have a key or a sign-in, and where each is kept.
    Status,
    /// Remove a saved key.
    Rm { provider: String },
    /// Sign in with ChatGPT, so requests in LOW use your ChatGPT plan (opens the browser).
    Login {
        /// The sign-in provider: `chatgpt`, or another ChatGPT account added with `--as`.
        #[arg(default_value = "chatgpt")]
        provider: String,
        /// Add another ChatGPT account or workspace, as the provider `chatgpt-<NAME>`.
        #[arg(long = "as", value_name = "NAME")]
        as_name: Option<String>,
        /// Ask OpenAI's consent page again, to enable ChatGPT plan usage.
        #[arg(long)]
        consent: bool,
        /// Register LOW with OpenAI again instead of reusing the saved registration.
        #[arg(long, visible_alias = "new")]
        fresh: bool,
        /// Only print the sign-in page's address; do not open a browser.
        #[arg(long)]
        no_browser: bool,
    },
    /// Sign out of ChatGPT: revoke LOW's tokens and forget them on this computer.
    Logout {
        #[arg(default_value = "chatgpt")]
        provider: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ExportFormat {
    Md,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Plain text answer on stdout; stats on stderr.
    Text,
    /// One JSON object at the end.
    Json,
    /// One JSON event per line while streaming.
    StreamJson,
}

#[derive(Clone, Debug, Subcommand)]
pub enum Cmd {
    /// Choose where models run (this computer or a cloud API) and write the config.
    Setup,
    /// Check the installation: paths, hardware, llama-server and providers.
    Doctor,
    /// Open the terminal interface.
    Tui,
    /// Open the app: the one running, or start it. `--resume ID` opens a saved session.
    #[command(visible_alias = "gui")]
    App {
        /// A folder to open in the app (default: none, or the session's).
        path: Option<std::path::PathBuf>,
        /// Print which app would be used, and how, without starting it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Store or check API keys, or sign in with ChatGPT (kept out of config.toml).
    Auth {
        #[command(subcommand)]
        cmd: AuthCmd,
    },
    /// List saved sessions for this folder, or fork one (`low sessions fork ID`).
    Sessions {
        #[command(subcommand)]
        cmd: Option<SessionsCmd>,
    },
    /// Export a session as Markdown or JSON.
    Export {
        /// Session id (see `low sessions`).
        id: String,
        #[arg(long, value_enum, default_value_t = ExportFormat::Md)]
        format: ExportFormat,
        /// Also copy the session's attached files into DIR, as `6-1-report.pdf`.
        #[arg(long, value_name = "DIR")]
        files: Option<std::path::PathBuf>,
    },
    /// Manage local GGUF models (llama.cpp).
    Local {
        #[command(subcommand)]
        cmd: LocalCmd,
    },
    /// List MCP servers, list their tools again, or save their keys.
    Mcp {
        #[command(subcommand)]
        cmd: crate::mcp_cmd::McpCmd,
    },
    /// Tokens and cost over time, kept on this computer (`low usage --help`).
    Usage(crate::usage_cmd::UsageArgs),
    /// Settings, the model manager and Usage in the terminal (`low settings --help`).
    Settings(crate::settings_cmd::SettingsArgs),
    /// Install the latest release of `low` in place of this one (docs/install.md).
    Update {
        /// Only say whether a newer release exists.
        #[arg(long)]
        check: bool,
    },
    /// Serve the app protocol (JSON lines) for the macOS app.
    #[command(hide = true)]
    Host {
        /// On stdin and stdout.
        #[arg(long)]
        stdio: bool,
        /// Answer with the scripted model replies in FILE instead of real models.
        #[arg(long, value_name = "FILE")]
        mock: Option<std::path::PathBuf>,
    },
}

#[derive(Clone, Debug, Subcommand)]
pub enum SessionsCmd {
    /// Copy a saved session into a new one, up to a message, with the same model, so the
    /// fork's first request reads the parent's cache.
    Fork {
        /// Session id (see `low sessions`), or a unique start of it.
        id: String,
        /// Keep the conversation up to this item; all of it when left out.
        #[arg(long, value_name = "ITEM")]
        at: Option<u64>,
    },
    /// Export a session as Markdown or JSON, as `low export` does.
    Export {
        /// Session id (see `low sessions`), or a unique start of it.
        id: String,
        #[arg(long, value_enum, default_value_t = ExportFormat::Md)]
        format: ExportFormat,
        /// Also copy the session's attached files into DIR, as `6-1-report.pdf`.
        #[arg(long, value_name = "DIR")]
        files: Option<std::path::PathBuf>,
    },
}

#[derive(Clone, Debug, Subcommand)]
pub enum LocalCmd {
    /// Show what a GGUF model needs in memory (reads metadata only).
    Inspect {
        /// Configured model id or path to a .gguf file.
        model: String,
    },
    /// Show the settings LOW would use to run a model on this machine.
    Plan {
        /// Configured model id or path to a .gguf file.
        model: String,
        /// Context size to aim for (default: automatic).
        #[arg(long)]
        ctx: Option<u32>,
        /// KV cache type: f16, q8_0 or q4_0.
        #[arg(long)]
        kv: Option<String>,
    },
    /// Start a model in the background with llama-server.
    Run {
        /// Configured model id or path to a .gguf file.
        model: String,
        /// Context size to aim for (default: automatic).
        #[arg(long)]
        ctx: Option<u32>,
        /// KV cache type: f16, q8_0 or q4_0.
        #[arg(long)]
        kv: Option<String>,
        /// Fixed port (default: `[local] port` when set, else a free one).
        #[arg(long)]
        port: Option<u16>,
    },
    /// Stop a running model.
    Stop {
        /// Model id (omit with --all).
        model: Option<String>,
        /// Stop every model LOW started.
        #[arg(long)]
        all: bool,
    },
    /// List running models.
    Ps,
    /// Download a GGUF model from Hugging Face and add it to config.toml.
    #[command(after_help = "Examples:\n  \
        low local pull bonsai-2.5-27b\n  \
        low local pull prism-ml/Ternary-Bonsai-2.5-27B-GGUF\n  \
        low local pull org/Model-GGUF:Q4_K_M\n  \
        low local pull https://huggingface.co/org/Model-GGUF/blob/main/Model-Q8_0.gguf\n\n\
        Set HF_TOKEN for gated or private models, and HF_ENDPOINT to use a mirror.")]
    Pull {
        /// A catalog id (`low local catalog`), `owner/name`, `owner/name:QUANT`,
        /// `owner/name:FILE`, or a huggingface.co link.
        repo: String,
        /// Branch, tag or commit (default: main).
        #[arg(long)]
        rev: Option<String>,
        /// Only show the files and how each would run on this machine.
        #[arg(long)]
        list: bool,
        /// Take the recommended file without asking.
        #[arg(short = 'y', long)]
        yes: bool,
        /// Id to register the model under (default: from the file name).
        #[arg(long)]
        id: Option<String>,
        /// Download only; leave config.toml alone.
        #[arg(long)]
        no_register: bool,
    },
    /// List configured and downloaded models.
    #[command(visible_alias = "ls")]
    List,
    /// Measure a model's prompt-reading and generation speeds and save them in config.toml.
    Bench {
        /// Configured model id.
        model: String,
    },
    /// Suggested models to download, and whether each fits this machine.
    Catalog,
}

impl Cli {
    /// The model part of the flags.
    pub fn model_request(&self) -> low_core::wiring::ModelRequest {
        low_core::wiring::ModelRequest {
            model: self.model.clone(),
            base_url: self.base_url.clone(),
            api_key_env: self.api_key_env.clone(),
            ..Default::default()
        }
    }

    /// The session part of the flags, for a session in `cwd`.
    pub fn session_options(
        &self,
        cwd: std::path::PathBuf,
        headless: bool,
    ) -> low_core::wiring::SessionOptions {
        low_core::wiring::SessionOptions {
            profile: self.profile.clone(),
            cwd,
            allow: self.allow.clone(),
            mode: self.mode,
            auto_allowed: self.dangerously_auto || self.dangerously_allow_all,
            allow_all: self.dangerously_allow_all,
            allow_all_acked: None,
            // Not given: the route's (`default_output`).
            max_output: self.max_tokens,
            reasoning: self.effort,
            max_steps: self.max_steps,
            system_extra: self.system.clone(),
            headless,
            trusted: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_output_are_left_to_config_and_route_unless_given() {
        let p = std::path::PathBuf::from("/p");
        let plain = Cli::parse_from(["low"]).session_options(p.clone(), false);
        assert_eq!((plain.max_steps, plain.max_output), (None, None));
        let given = Cli::parse_from(["low", "--max-steps", "300", "--max-tokens", "16000"])
            .session_options(p.clone(), false);
        assert_eq!(
            (given.max_steps, given.max_output),
            (Some(300), Some(16_000))
        );
        // The old default, asked for, is honoured: it is not "not given".
        let asked = Cli::parse_from(["low", "--max-tokens", "8192"]).session_options(p, false);
        assert_eq!(asked.max_output, Some(8192));
    }
}
