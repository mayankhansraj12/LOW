use clap::{Parser, Subcommand, ValueEnum};
use low_types::ReasoningLevel;

#[derive(Debug, Parser)]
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

    /// Maximum output tokens per model request.
    #[arg(long, value_name = "N", default_value_t = 8192)]
    pub max_tokens: u32,

    /// Print the model's reasoning (to stderr) in `-p` text mode.
    #[arg(long)]
    pub show_thinking: bool,

    #[command(subcommand)]
    pub command: Option<Cmd>,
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

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Check the installation: paths, hardware, llama-server and providers.
    Doctor,
    /// Open the terminal interface.
    Tui,
    /// Open the graphical interface.
    Gui,
}
