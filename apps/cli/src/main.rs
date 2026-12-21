//! `dream` — the Dream Agent command-line interface (Layer 1).
//!
//! ```text
//! dream run "<goal>" [--mode observe|supervised|autonomous] [--provider openai]
//! dream plan "<goal>"            # show the plan, do not execute it
//! dream chat                     # interactive REPL (demo or configured provider)
//! dream sessions [--limit N]
//! dream memory search <query>
//! dream memory export
//! dream memory clear
//! dream config                   # show effective configuration
//! dream tools                    # list the tool registry
//! dream router                   # show the Intelligence Router table
//! dream serve [--addr 127.0.0.1:8080] [--open]   # HTTP API + web dashboard
//! dream dashboard [--addr 127.0.0.1:8080]        # start the server, open the dashboard
//! dream monitor                                 # agent monitoring summary
//! dream workspace init [path] [--name NAME]     # initialise a project directory
//! dream workflow list | validate <file> | run <file>
//! dream voice transcribe <audio.wav> | speak <text> | run <audio.wav>
//! dream vision describe <image.png> | ocr <image.png>
//! dream create report|slides|summary|newsletter <topic|file>
//! dream schedule add|list|remove|run-now <name> | run   # cron automation
//! dream remote add|list|remove|run <name>              # delegate to another Dream server
//! dream analyze <file.csv|file.md>                     # real stats, no invented numbers
//! dream doctor                                         # installation health check
//! dream benchmark [--only <id>] [--list]               # public benchmark suite (Demo provider)
//! ```
//!
//! No provider key is needed to run: without a key the Demo provider
//! runs the loop end-to-end offline. Set `OPENAI_API_KEY` (or another
//! provider's key, see `dream router`) to use a real model.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use dream_memory::MemoryStore;
use dream_orchestrator::{intervention_points, parallel_groups, Coordinator, Team};
use dream_permissions::{Category, Mode, Policy};
use dream_providers::{
    ChatMessage, ChatRequest, DemoProvider, HttpProvider, Provider, ProviderKind,
};
use dream_reasoning::{
    benchmark_providers, parallel_reason, pick_best, IntelligenceRouter, Route, RouterConfig,
    RunOutcome, TaskType,
};
use dream_runtime::{
    propose_improvements, AgentRuntime, Approver, ConfigChange, ImprovementProposal,
    ProposalStatus, RuntimeConfig,
};
use dream_sessions::SessionStore;
use dream_tools::{ToolContext, ToolRegistry};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Parser)]
#[command(
    name = "dream",
    version = "1.0.1",
    about = "Dream Agent — autonomous AI operating system (1.0.1: Public Release)"
)]
struct Cli {
    /// Execution mode: observe | supervised | autonomous
    #[arg(long, global = true)]
    mode: Option<String>,

    /// Data directory (sessions, memory, journal). Default: ~/.local/share/dream-agent
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run a goal to completion (with proof-of-completion)
    Run {
        goal: String,
        /// Provider to use first (openai, anthropic, google, deepseek, mistral, qwen, groq, openrouter, ollama, demo)
        #[arg(long)]
        provider: Option<String>,
        /// Working directory the agent may touch
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Attach an image to the goal (described first: AI vision when a key is set, else honest local analysis)
        #[arg(long)]
        image: Option<PathBuf>,
        /// Fail fast on approval instead of prompting: supervised runs deny
        /// actions that need approval rather than blocking on stdin
        #[arg(long)]
        non_interactive: bool,
    },
    /// Show the plan for a goal without executing it
    Plan { goal: String },
    /// Interactive chat
    Chat {
        #[arg(long)]
        provider: Option<String>,
    },
    /// List past sessions
    Sessions {
        #[arg(long, default_value = "10")]
        limit: i64,
    },
    /// Memory commands
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },
    /// Show the effective configuration
    Config,
    /// List the tool registry
    Tools,
    /// Show the Intelligence Router table (task type -> model)
    Router {
        #[command(subcommand)]
        action: Option<RouterAction>,
    },
    /// Deep research: multi-engine search, credibility, verification, report
    Research {
        /// Topic to research
        topic: String,
        /// quick (search + Wikipedia) or deep (+ GitHub + page fetches)
        #[arg(long, default_value = "quick")]
        depth: String,
        /// Where to write the Markdown report (default: research-<slug>.md)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Multi-agent team commands
    Team {
        #[command(subcommand)]
        action: TeamAction,
    },
    /// Resume a project: restore its state, decisions and open tasks
    Resume {
        /// Project name (see `dream resume` list via memory export, or create with `dream run`)
        project: String,
    },
    /// Agent Intelligence Lab: evidence-based improvement proposals
    Lab {
        #[command(subcommand)]
        action: LabAction,
    },
    /// Serve the HTTP API + web dashboard
    Serve {
        #[arg(long, default_value = "127.0.0.1:8080")]
        addr: String,
        /// Try to open the dashboard in the default browser
        #[arg(long)]
        open: bool,
        /// Bind 0.0.0.0:8080 so other machines can reach the API (refused unless DREAM_API_TOKEN is set or --i-understand-the-risk is passed)
        #[arg(long)]
        expose: bool,
        /// Acknowledge the risk of exposing the API without a token
        /// (only meaningful with --expose and no DREAM_API_TOKEN)
        #[arg(long)]
        i_understand_the_risk: bool,
    },
    /// Start the server and print the dashboard URL (same as `serve --open`)
    Dashboard {
        #[arg(long, default_value = "127.0.0.1:8080")]
        addr: String,
    },
    /// Agent monitoring: sessions, steps, evaluations, tool usage (real numbers only)
    Monitor,
    /// Project workspace: initialise a project directory for Dream Agent
    Workspace {
        #[command(subcommand)]
        action: WorkspaceAction,
    },
    /// Workflows: list, validate, run (JSON step lists with dependencies)
    Workflow {
        #[command(subcommand)]
        action: WorkflowAction,
    },
    /// Checkpoints: list, create, restore, roll back
    Checkpoint {
        #[command(subcommand)]
        action: CheckpointAction,
    },
    /// MCP over stdio: serve tools, or talk to an external server
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// Evaluation Lab report (from persisted run history)
    Eval {
        #[arg(long, default_value = "20")]
        limit: i64,
    },
    /// Run a command inside the OS sandbox
    Sandbox {
        /// Command to run, e.g. `dream sandbox echo hello`
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Test tools: generate, run, regression-check
    Test {
        #[command(subcommand)]
        action: TestAction,
    },
    /// Browser automation (System 8): open, click, type, screenshot, test, login
    Browser {
        #[command(subcommand)]
        action: BrowserAction,
    },
    /// Visual computer control, safe subset (System 2): windows, launch, screen, clipboard, banner
    Computer {
        #[command(subcommand)]
        action: ComputerAction,
    },
    /// Visual verification loop: build a page, open it in the browser, check it renders
    VerifyPage {
        /// Local HTML file inside the workspace, e.g. index.html
        file: String,
        /// CSS selectors that must be present (repeatable); default: h1
        #[arg(long)]
        expect: Vec<String>,
    },
    /// Skills: the local-first marketplace (install, run, test, rate, recommend)
    Skill {
        #[command(subcommand)]
        action: SkillAction,
    },
    /// Plugins: scaffold a new plugin from a template
    Plugin {
        #[command(subcommand)]
        action: PluginAction,
    },
    /// WASM plugins: run a .wasm plugin in the sandbox
    Wasm {
        #[command(subcommand)]
        action: WasmAction,
    },
    /// Voice input/output: transcribe audio, speak text, run a spoken goal
    Voice {
        #[command(subcommand)]
        action: VoiceAction,
    },
    /// Multimodal image input: describe (AI vision or honest local analysis), OCR
    Vision {
        #[command(subcommand)]
        action: VisionAction,
    },
    /// Creative production studio: reports, slide decks, summaries, newsletters
    Create {
        #[command(subcommand)]
        action: CreateAction,
    },
    /// Scheduled automation: cron schedules that run workflows or goals
    Schedule {
        #[command(subcommand)]
        action: ScheduleAction,
    },
    /// Remote Dream Agent servers: delegate a run to another `dream serve`
    Remote {
        #[command(subcommand)]
        action: RemoteAction,
    },
    /// Data analysis: real stats from a CSV or text file (no invented numbers)
    Analyze {
        /// CSV or text/Markdown file to analyse
        file: PathBuf,
        /// Where to write the Markdown report (default: <file>.analysis.md)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Installation health check: probe the toolchain, data dir, sandbox, API token and Ollama
    Doctor {
        /// Print the report as JSON instead of human-readable text
        #[arg(long)]
        json: bool,
    },
    /// Public benchmark suite: the fixed 10-task set, Demo provider, real measured numbers
    Benchmark {
        /// Only run one task by id (see `dream benchmark --list`)
        #[arg(long)]
        only: Option<String>,
        /// List the task set without running it
        #[arg(long)]
        list: bool,
        /// Where to write the JSON results (default: benchmarks/results/<date>.json)
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum RouterAction {
    /// Compare providers on recorded run history (no data yet = no ranking)
    Benchmark,
}

#[derive(Subcommand)]
enum TeamAction {
    /// Run a goal with a visible team: delegation, parallel groups, per-agent outcomes
    Run {
        goal: String,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Delegate the Researcher role to a remote Dream Agent server (see `dream remote add`)
        #[arg(long)]
        remote: Option<String>,
    },
}

#[derive(Subcommand)]
enum VoiceAction {
    /// Transcribe an audio file (whisper.cpp when installed, else OpenAI Whisper API; honest error when neither exists)
    Transcribe {
        /// Audio file (wav/mp3/m4a/ogg…)
        file: PathBuf,
    },
    /// Speak text aloud (espeak-ng / festival / say when installed)
    Speak {
        /// Text to speak
        text: String,
        /// Write a WAV file instead of speaking aloud
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Transcribe audio, then run the transcribed text as a goal
    Run {
        /// Audio file holding the spoken goal
        file: PathBuf,
        /// Working directory the agent may touch
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum VisionAction {
    /// Describe an image: AI vision when OPENAI_API_KEY is set, otherwise honest local analysis (dimensions, colours)
    Describe {
        /// Image file (PNG/JPEG/GIF/BMP)
        file: PathBuf,
    },
    /// OCR an image with tesseract when installed
    Ocr {
        /// Image file
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum CreateAction {
    /// Research a topic and write a Markdown report with cited sources
    Report {
        /// Topic to research
        topic: String,
        /// Output file (default: report-<slug>.md)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Research a topic and build a self-contained HTML slide deck
    Slides {
        /// Topic to research
        topic: String,
        /// Output file (default: slides-<slug>.html)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Extractively summarise a document (sentences from the source only)
    Summary {
        /// File to summarise
        file: PathBuf,
        /// Sentences to keep (default 5)
        #[arg(long, default_value = "5")]
        sentences: usize,
    },
    /// Build a Markdown newsletter from recent memory decisions + research
    Newsletter {
        /// Topic to research for the newsletter
        topic: String,
        /// Output file (default: newsletter-<slug>.md)
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ScheduleAction {
    /// Add a schedule: --cron "0 9 * * *" with --workflow <file> or --goal "<goal>"
    Add {
        /// Schedule name
        name: String,
        /// 5-field cron expression, e.g. "0 9 * * *"
        #[arg(long)]
        cron: String,
        /// Workflow JSON file to run
        #[arg(long)]
        workflow: Option<PathBuf>,
        /// Goal to run
        #[arg(long)]
        goal: Option<String>,
        /// Working directory for the run
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// List schedules with next run times
    List,
    /// Remove a schedule
    Remove {
        /// Schedule name
        name: String,
    },
    /// Run a schedule immediately (and update its next run)
    RunNow {
        /// Schedule name
        name: String,
    },
    /// Run the scheduler daemon: tick every 30 s and execute due schedules (Ctrl-C to stop)
    Run,
}

#[derive(Subcommand)]
enum RemoteAction {
    /// Register a remote Dream Agent server (another `dream serve`)
    Add {
        /// Remote name
        name: String,
        /// Base URL, e.g. http://192.168.1.10:8080
        url: String,
        /// Bearer token for the remote (DREAM_API_TOKEN on that server)
        #[arg(long)]
        token: Option<String>,
    },
    /// List registered remotes
    List,
    /// Remove a remote
    Remove {
        /// Remote name
        name: String,
    },
    /// Check a remote is reachable (GET /health)
    Check {
        /// Remote name
        name: String,
    },
    /// Run a goal on a remote server and return its report
    Run {
        /// Remote name
        name: String,
        /// Goal to run remotely
        goal: String,
    },
}

#[derive(Subcommand)]
enum LabAction {
    /// Generate improvement proposals from Evaluation Lab history
    Propose,
    /// List stored proposals and their status
    List,
    /// Apply a proposal (config-level only; versioned, reversible)
    Apply {
        /// Proposal id, e.g. lab-1
        id: String,
    },
    /// Roll a proposal back to its previous value
    Rollback {
        /// Proposal id, e.g. lab-1
        id: String,
    },
}

#[derive(Subcommand)]
enum CheckpointAction {
    /// List checkpoints (newest last)
    List,
    /// Create a checkpoint of the workspace now
    Create {
        /// Label for the checkpoint
        #[arg(long, default_value = "manual")]
        label: String,
        /// Working directory to snapshot
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Restore the workspace to a checkpoint
    Restore {
        /// Checkpoint id (see `dream checkpoint list`)
        id: String,
        /// Working directory to restore
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Roll back to the latest checkpoint
    Rollback {
        /// Working directory to roll back
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum SkillAction {
    /// List installed skills
    List,
    /// List the skills shipped with Dream Agent (available to install)
    Bundled,
    /// Install a skill from a local .lua file (validated before it is registered)
    Install {
        /// Path to the .lua skill file
        path: PathBuf,
    },
    /// Remove an installed skill
    Uninstall {
        /// Skill name
        name: String,
    },
    /// Show a skill's manifest
    Info {
        /// Skill name
        name: String,
    },
    /// Search installed skills by name, description or author
    Search {
        /// Query
        query: String,
    },
    /// Run an installed skill for real, in the workspace
    Run {
        /// Skill name
        name: String,
        /// Working directory (default: current directory)
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Test an installed skill in a scratch workspace
    Test {
        /// Skill name
        name: String,
    },
    /// Rate an installed skill 1-5 stars (stored locally)
    Rate {
        /// Skill name
        name: String,
        /// Stars 1-5
        stars: u32,
    },
    /// Recommend skills for a goal (simple keyword matching — labelled as such)
    Recommend {
        /// The goal, e.g. "summarise every file"
        goal: String,
    },
}

#[derive(Subcommand)]
enum PluginAction {
    /// Scaffold a new Lua-skill plugin under plugins/<name>/
    New {
        /// Plugin name (letters, digits, '-' or '_')
        name: String,
    },
}

#[derive(Subcommand)]
enum WasmAction {
    /// Run a .wasm plugin: `dream wasm run plugin.wasm add 40 2`
    Run {
        /// Path to the .wasm file
        file: PathBuf,
        /// Exported function to call (default: add)
        #[arg(default_value = "add")]
        function: String,
        /// Integer arguments (default: 40 2)
        #[arg(default_value = "40")]
        a: i32,
        #[arg(default_value = "2")]
        b: i32,
    },
    /// Describe a .wasm plugin: list its exports
    Info {
        /// Path to the .wasm file
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum WorkspaceAction {
    /// Initialise a project directory: dream-agent.yaml + .dream/ dir, registered in memory
    Init {
        /// Project directory (created if missing); default: current directory
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Project name (default: directory name)
        #[arg(long)]
        name: Option<String>,
    },
    /// Show the current workspace (files + config) from disk
    Show {
        /// Project directory; default: current directory
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

#[derive(Subcommand)]
enum WorkflowAction {
    /// List workflow files (project workflows/ + bundled examples)
    List {
        /// Directory to search; default: workflows/ under the workspace, then bundled examples
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Validate a workflow file (ids, kinds, references, cycles)
    Validate {
        /// Path to the workflow JSON file
        file: PathBuf,
    },
    /// Run a workflow end-to-end (checkpoint first, evidence per step)
    Run {
        /// Path to the workflow JSON file
        file: PathBuf,
        /// Working directory the workflow may touch
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum McpAction {
    /// Serve Dream Agent's tools over stdio (full registry, permission-checked)
    Serve,
    /// List the tools of an external MCP server (spawn it)
    List {
        /// Command that starts the server, e.g. `python3 server.py`
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Call a tool on an external MCP server
    Call {
        /// Tool name
        tool: String,
        /// Arguments as JSON, e.g. '{"path": "README.md"}'
        #[arg(long, default_value = "{}")]
        args: String,
        /// Command that starts the server
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// List the prompts of an external MCP server (spawn it)
    Prompts {
        /// Command that starts the server
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// List the resources of an external MCP server (spawn it)
    Resources {
        /// Command that starts the server
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Connect to an MCP server over SSE, e.g. `dream mcp sse http://127.0.0.1:8080/mcp/sse`
    Sse {
        /// SSE endpoint URL
        url: String,
    },
}

#[derive(Subcommand)]
enum TestAction {
    /// Run the project's test suite (sandboxed)
    Run {
        /// Project directory (default: current directory)
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Generate a test-file skeleton for a function
    Generate {
        /// Source file, e.g. src/calc.py
        file: String,
        /// Function name, e.g. add
        function: String,
        /// Project directory
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Run the suite and compare with a baseline {"passed": N, "failed": M}
    Regression {
        /// Baseline JSON, e.g. '{"passed": 12, "failed": 0}'
        #[arg(long)]
        baseline: String,
        /// Project directory
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum BrowserAction {
    /// Open a URL in a new tab (Chromium when installed, else HTTP-DOM)
    Open { url: String },
    /// Click a link or submit button by CSS selector
    Click { selector: String },
    /// Type text into a form field by CSS selector
    Type { selector: String, text: String },
    /// Screenshot the current tab (needs Chromium installed)
    Shot {
        /// Where to save the PNG (default: <data-dir>/shots/browser-<ts>.png)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Test a website: page loads, title present, expected elements present
    Test {
        url: String,
        /// CSS selectors that must be present (repeatable)
        #[arg(long)]
        expect: Vec<String>,
    },
    /// List open tabs (restored from the saved session when present)
    Tabs,
    /// Log in: fill fields from named env vars and submit (values never logged)
    Login {
        url: String,
        /// Username field name, e.g. username
        #[arg(long, default_value = "username")]
        user_field: String,
        /// Password field name, e.g. password
        #[arg(long, default_value = "password")]
        pass_field: String,
        /// Env var holding the username
        #[arg(long)]
        user_env: String,
        /// Env var holding the password
        #[arg(long)]
        pass_env: String,
    },
}

#[derive(Subcommand)]
enum ComputerAction {
    /// List windows (needs wmctrl + a display; honest error when headless)
    List,
    /// Focus a window by id or title
    Focus { window: String },
    /// Launch an allowlisted app (sensitive apps always refused)
    Launch { app: String },
    /// Capture the screen and describe it (needs scrot/import; OCR needs tesseract)
    Shot {
        /// Where to save the PNG (default: <data-dir>/shots/screen-<ts>.png)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Clipboard: read, or write <text>
    Clipboard {
        /// read or write
        action: String,
        /// Text to write (for `write`)
        text: Option<String>,
    },
    /// Show / pause / resume the "Dream is controlling X" banner
    Banner {
        /// show, pause or resume
        action: String,
    },
}

#[derive(Subcommand)]
enum MemoryAction {
    /// Search memory (FTS)
    Search { query: String },
    /// Ranked (TF-IDF) search over memory
    Ranked { query: String },
    /// Export all memory as JSON
    Export,
    /// Delete all memory (irreversible)
    Clear,
    /// Summarise a session (decisions + reasons kept, detail compressed)
    Summarize { session: String },
    /// Remove exact-duplicate memory rows and graph edges
    Dedupe,
    /// Delete conversation/attempt records older than N days (decisions kept)
    Expire {
        #[arg(long)]
        days: i64,
    },
    /// Build a model context block within a token budget (pinned items never dropped)
    Context {
        query: String,
        #[arg(long, default_value = "2000")]
        budget: usize,
    },
    /// Vector search over memory (cosine similarity; reports the embedding mode)
    Vector { query: String },
    /// (Re)build the vector index from the memory corpus
    Index,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Config {
    #[serde(default = "default_mode")]
    mode: String,
    #[serde(default)]
    default_provider: Option<String>,
    #[serde(default)]
    workspace_root: Option<PathBuf>,
    #[serde(default)]
    allowed_commands: Vec<String>,
    #[serde(default)]
    allowed_domains: Vec<String>,
    /// Intelligence Router user overrides (Lab proposals write here).
    #[serde(default)]
    router_overrides: std::collections::HashMap<String, Route>,
    /// Terminal timeout in seconds (Lab proposals may raise it).
    #[serde(default)]
    terminal_timeout_secs: Option<u64>,
    /// Max retries per failed step (Lab proposals may tune it).
    #[serde(default)]
    retry_max_attempts: Option<u32>,
}

fn default_mode() -> String {
    "supervised".to_string()
}

fn default_data_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("dream-agent");
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("dream-agent");
    }
    PathBuf::from(".dream-agent")
}

fn load_config(data_dir: &Path) -> Config {
    let path = data_dir.join("config.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Config::default(),
    }
}

fn save_config(data_dir: &Path, config: &Config) -> Result<()> {
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(
        data_dir.join("config.json"),
        serde_json::to_string_pretty(config)?,
    )?;
    Ok(())
}

/// Default seconds to wait for an interactive approval answer before
/// denying. Overridable with `DREAM_APPROVAL_TIMEOUT_SECS`.
const DEFAULT_APPROVAL_TIMEOUT_SECS: u64 = 300;

/// Prompts for approval on stdin. Never blocks forever: with
/// `--non-interactive` (or a non-terminal stdin, e.g. piped or closed
/// stdin in scripts and cron) it denies immediately instead of
/// waiting, and an interactive prompt times out.
struct StdinApprover {
    non_interactive: bool,
}

impl StdinApprover {
    fn new(non_interactive: bool) -> Self {
        Self { non_interactive }
    }

    /// Parse the timeout override; anything unparseable (or <= 0)
    /// falls back to the default — never panics.
    fn timeout_from(raw: Option<String>) -> std::time::Duration {
        raw.and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&secs| secs > 0)
            .map(std::time::Duration::from_secs)
            .unwrap_or_else(|| std::time::Duration::from_secs(DEFAULT_APPROVAL_TIMEOUT_SECS))
    }

    fn timeout() -> std::time::Duration {
        Self::timeout_from(std::env::var("DREAM_APPROVAL_TIMEOUT_SECS").ok())
    }
}

impl Approver for StdinApprover {
    fn approve(&self, category: Category, action: &str) -> bool {
        if self.non_interactive {
            eprintln!(
                "[approval] denied: --non-interactive — {:?} — {} needs approval. Run interactively or pre-approve this action.",
                category, action
            );
            return false;
        }
        if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            eprintln!(
                "[approval] denied: stdin is not a terminal — {:?} — {} needs approval. Run interactively, or pass --non-interactive to fail fast instead of waiting.",
                category, action
            );
            return false;
        }
        // Strip control characters: the action text is model-written
        // and must not spoof prompt text with ANSI escapes/newlines.
        let safe_action: String = action
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        print!(
            "\n[approval] {:?} — {} \nApprove this action? [y/N] ",
            category, safe_action
        );
        let _ = std::io::stdout().flush();
        // One process-wide stdin reader thread: spawning a reader per
        // prompt left stale threads blocked on stdin that could
        // consume the answer meant for the next prompt. Lines typed
        // after a timeout are drained before the next prompt so a
        // late "y" cannot approve a different action.
        static RX: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Receiver<String>>> =
            std::sync::OnceLock::new();
        let rx = RX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || loop {
                let mut line = String::new();
                match std::io::stdin().read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                }
            });
            std::sync::Mutex::new(rx)
        });
        let rx = rx.lock().expect("approval reader lock");
        while rx.try_recv().is_ok() {} // drain stale answers
        let timeout = Self::timeout();
        match rx.recv_timeout(timeout) {
            Ok(line) => matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes"),
            Err(_) => {
                eprintln!(
                    "\n[approval] no answer within {}s — denied.",
                    timeout.as_secs()
                );
                false
            }
        }
    }
}

/// Build the provider fallback chain: preferred provider (if its key
/// is present) → Ollama (local) → Demo (offline). A provider whose key
/// is missing is skipped, not fatal.
/// Best-effort browser open for `dream serve --open` / `dream
/// dashboard`. Never fails the command: if no opener exists (or it
/// fails), the URL is already printed, so the user can open it by hand.
fn open_dashboard(addr: &str) {
    let url = format!("http://{}", addr);
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "start"
    } else {
        "xdg-open"
    };
    match std::process::Command::new(opener).arg(&url).spawn() {
        Ok(_) => println!("Opening {} in your browser…", url),
        Err(_) => println!(
            "Could not open a browser automatically — open {} by hand.",
            url
        ),
    }
}

fn build_providers(preferred: Option<&str>) -> Vec<Box<dyn Provider>> {
    let mut kinds: Vec<ProviderKind> = Vec::new();
    if let Some(id) = preferred {
        if let Some(kind) = ProviderKind::from_id(id) {
            kinds.push(kind);
        }
    }
    for kind in [ProviderKind::OpenAi, ProviderKind::Ollama] {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    let mut providers: Vec<Box<dyn Provider>> = Vec::new();
    for kind in kinds {
        match kind {
            ProviderKind::Demo => providers.push(Box::new(DemoProvider)),
            ProviderKind::Ollama => {
                if let Ok(p) = HttpProvider::from_env(kind, None) {
                    providers.push(Box::new(p));
                }
            }
            _ => {
                if let Ok(p) = HttpProvider::from_env(kind, None) {
                    providers.push(Box::new(p));
                }
            }
        }
    }
    providers.push(Box::new(DemoProvider));
    providers
}

fn build_runtime(
    mode: Mode,
    workspace: PathBuf,
    data_dir: PathBuf,
    config: &Config,
    providers: Vec<Box<dyn Provider>>,
    non_interactive: bool,
) -> Result<AgentRuntime> {
    let mut runtime_config = RuntimeConfig::new(mode, workspace.clone(), data_dir);
    runtime_config.router_config.user_override = config.router_overrides.clone();
    if let Some(secs) = config.terminal_timeout_secs {
        runtime_config.terminal_timeout_secs = secs;
    }
    if let Some(n) = config.retry_max_attempts {
        runtime_config.retry_policy.max_attempts = n;
    }
    let mut policy = Policy::with_mode(mode).allow_path(workspace.to_string_lossy().as_ref());
    for cmd in &config.allowed_commands {
        policy = policy.allow_command(cmd);
    }
    for domain in &config.allowed_domains {
        policy = policy.allow_domain(domain);
    }
    // Sensible Phase 1 defaults for the local workspace: read-only
    // commands the agent needs to inspect its own workspace.
    for cmd in ["ls", "pwd", "echo", "cat", "cargo", "git"] {
        policy = policy.allow_command(cmd);
    }
    // In Autonomous mode the loop needs its categories granted up
    // front; in Supervised mode the user approves them interactively.
    if mode == Mode::Autonomous {
        policy = policy
            .grant(Category::FilesystemRead)
            .grant(Category::FilesystemWrite)
            .grant(Category::Terminal)
            .grant(Category::Git)
            .grant(Category::GitWrite);
    }
    runtime_config.policy = policy;
    let mut runtime = AgentRuntime::new(runtime_config, providers)?;
    runtime.set_approver(Arc::new(StdinApprover::new(non_interactive)));
    Ok(runtime)
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("dream=info")
        .try_init()
        .ok();
    let cli = Cli::parse();
    let data_dir = cli.data_dir.clone().unwrap_or_else(default_data_dir);
    let mut config = load_config(&data_dir);
    if config.mode.is_empty() {
        config.mode = default_mode();
    }
    // A typo'd mode must never silently fall back (e.g. intending
    // --mode observe and getting the config's autonomous).
    let mode = match &cli.mode {
        Some(m) => Mode::parse(m).ok_or_else(|| {
            anyhow::anyhow!("invalid --mode '{m}' (expected observe, supervised or autonomous)")
        })?,
        None => Mode::parse(&config.mode).ok_or_else(|| {
            anyhow::anyhow!(
                "invalid mode '{}' in config (expected observe, supervised or autonomous)",
                config.mode
            )
        })?,
    };

    match cli.command {
        Commands::Run {
            goal,
            provider,
            workspace,
            image,
            non_interactive,
        } => {
            let ws = workspace
                .or_else(|| config.workspace_root.clone())
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let preferred = provider.as_deref().or(config.default_provider.as_deref());
            let providers = build_providers(preferred);
            println!(
                "Dream Agent 1.0.1 — mode: {} — workspace: {}",
                mode.as_str(),
                ws.display()
            );
            // Multimodal input: describe the attached image first and
            // append the description to the goal, labelled by tier.
            let mut goal = goal;
            if let Some(img) = image {
                let desc = if dream_vision::vision_provider_available() {
                    match dream_vision::describe_with_provider(&img, "Describe this image in detail: what it shows, any text, and anything unusual.") {
                        Ok(d) => format!("[attached image, vision: ai]\n{}", d),
                        Err(e) => {
                            println!("AI vision failed ({}); falling back to local analysis.", e);
                            let a = dream_vision::analyze_local(&img)?;
                            format!("[attached image, vision: local]\n{}", a.describe())
                        }
                    }
                } else {
                    let a = dream_vision::analyze_local(&img)?;
                    println!("No vision provider configured — using local image analysis (not AI vision).");
                    format!("[attached image, vision: local]\n{}", a.describe())
                };
                println!("Image description:\n{}\n", desc);
                goal = format!("{}\n\n{}", goal, desc);
            }
            println!(
                "Providers (fallback order): {}",
                providers
                    .iter()
                    .map(|p| p.id())
                    .collect::<Vec<_>>()
                    .join(" -> ")
            );
            register_project(&data_dir, &ws, &goal);
            let mut runtime =
                build_runtime(mode, ws, data_dir, &config, providers, non_interactive)?;
            let report = runtime.run(&goal).await?;
            println!("\n=== Run report ===");
            println!("status: {:?}", report.status);
            println!("session: {}", report.session_id);
            println!("steps: {}", report.steps.len());
            for step in &report.steps {
                let mark = if step.success { "ok " } else { "FAIL" };
                println!(
                    "  [{}] {} ({} attempt(s), {} evidence)",
                    mark, step.description, step.attempts, step.evidence_count
                );
                if !step.output.is_empty() {
                    for line in step.output.lines().take(3) {
                        println!("        {}", line);
                    }
                }
            }
            println!("evidence items: {}", report.evidence_count);
            println!(
                "estimated cost: ${:.4} (estimate, not a bill)",
                report.estimated_cost_usd
            );
            println!("duration: {} ms", report.duration_ms);
            if let Some(e) = &report.error {
                println!("error: {}", e);
            }
            println!(
                "lab: success rate {:.0}% over {} run(s)",
                runtime.lab().success_rate() * 100.0,
                runtime.lab().len()
            );
            // Honest exit code for scripts/CI.
            if report.status != dream_runtime::RunStatus::Completed {
                std::process::exit(1);
            }
        }
        Commands::Plan { goal } => {
            let ws = config
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            let runtime = build_runtime(mode, ws, data_dir, &config, build_providers(None), false)?;
            let plan = runtime.plan_only(&goal);
            println!("{}", plan.to_json());
        }
        Commands::Chat { provider } => {
            let preferred = provider.as_deref().or(config.default_provider.as_deref());
            let providers = build_providers(preferred);
            println!(
                "Dream Agent chat — provider chain: {}. Type 'exit' to quit.",
                providers
                    .iter()
                    .map(|p| p.id())
                    .collect::<Vec<_>>()
                    .join(" -> ")
            );
            let mut history: Vec<ChatMessage> = vec![ChatMessage::system(
                "You are Dream Agent, a helpful autonomous AI operating system assistant.",
            )];
            loop {
                print!("you> ");
                let _ = std::io::stdout().flush();
                let mut line = String::new();
                match std::io::stdin().read_line(&mut line) {
                    Ok(0) | Err(_) => break, // EOF: do not busy-loop
                    Ok(_) => {}
                }
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if line == "exit" || line == "quit" {
                    break;
                }
                history.push(ChatMessage::user(line));
                let req = ChatRequest {
                    messages: history.clone(),
                    model: "default".to_string(),
                    temperature: 0.7,
                    json_mode: false,
                };
                match dream_providers::chat_with_fallback(&providers, &req) {
                    Ok((resp, used)) => {
                        println!("dream [{}]> {}", used, resp.text);
                        history.push(ChatMessage {
                            role: "assistant".to_string(),
                            content: resp.text,
                        });
                    }
                    Err(e) => println!("error: {}", e),
                }
            }
        }
        Commands::Sessions { limit } => {
            let store = SessionStore::open(&data_dir.join("sessions.db"))?;
            let sessions = store.list(limit)?;
            if sessions.is_empty() {
                println!("No sessions yet. Run `dream run \"<goal>\"` first.");
            }
            for s in sessions {
                println!("{} | {:?} | {} | {}", s.id, s.status, s.mode, s.goal);
            }
        }
        Commands::Memory { action } => {
            let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
            match action {
                MemoryAction::Search { query } => {
                    let hits = memory.search(&query, 10)?;
                    if hits.is_empty() {
                        println!("No memory matches '{}'.", query);
                    }
                    for (kind, session, text) in hits {
                        println!(
                            "[{}] ({}): {}",
                            kind,
                            session,
                            text.chars().take(200).collect::<String>()
                        );
                    }
                }
                MemoryAction::Ranked { query } => {
                    let hits = memory.search_ranked(&query, 10)?;
                    if hits.is_empty() {
                        println!("No memory matches '{}'.", query);
                    }
                    for hit in hits {
                        println!(
                            "[{:.3}] [{}] ({}): {}",
                            hit.score,
                            hit.kind,
                            hit.session_id,
                            hit.text.chars().take(200).collect::<String>()
                        );
                    }
                    println!("\nRanking is TF-IDF over memory keywords. For vector search, use `dream memory vector <query>`.");
                }
                MemoryAction::Vector { query } => {
                    let mode = memory.vector_mode();
                    println!("Vector search (mode: {}).", mode.as_str());
                    if mode == dream_memory::EmbeddingMode::Tfidf {
                        println!("TF-IDF vectors with cosine similarity — no neural embedding model is running. Start Ollama with `nomic-embed-text` for real embeddings.");
                    }
                    let hits = memory.search_vector(&query, 10)?;
                    if hits.is_empty() {
                        println!("No memory matches '{}'.", query);
                    }
                    for hit in hits {
                        println!(
                            "[{:.3}] [{}] [{}] ({}): {}",
                            hit.score,
                            hit.mode,
                            hit.kind,
                            hit.session_id,
                            hit.text.chars().take(200).collect::<String>()
                        );
                    }
                }
                MemoryAction::Index => {
                    let (mode, count) = memory.rebuild_vector_index()?;
                    println!(
                        "Vector index rebuilt: {} document(s), mode {}.",
                        count,
                        mode.as_str()
                    );
                }
                MemoryAction::Export => {
                    println!("{}", serde_json::to_string_pretty(&memory.export_json()?)?);
                }
                MemoryAction::Clear => {
                    print!("Delete ALL memory? This cannot be undone. [y/N] ");
                    let _ = std::io::stdout().flush();
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line)?;
                    if matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                        memory.delete_all()?;
                        println!("Memory deleted.");
                    } else {
                        println!("Cancelled.");
                    }
                }
                MemoryAction::Summarize { session } => {
                    let summary = memory.summarize_session(&session)?;
                    if summary.is_empty() {
                        println!("No memory for session '{}'.", session);
                    } else {
                        println!("Summary of session {}:\n{}", session, summary);
                    }
                }
                MemoryAction::Dedupe => {
                    let removed = memory.deduplicate()?;
                    println!("Removed {} duplicate memory row(s)/edge(s).", removed);
                }
                MemoryAction::Expire { days } => {
                    let removed = memory.expire_memory(days)?;
                    println!(
                        "Expired {} conversation/attempt record(s) older than {} day(s). Decisions, facts and projects are kept.",
                        removed, days
                    );
                }
                MemoryAction::Context { query, budget } => {
                    let block = memory.build_context(
                        "current goal (see `dream run`)",
                        &query,
                        budget,
                        "default-deny approvals; hard boundaries on delete/publish/spend/credentials",
                    )?;
                    for p in &block.pinned {
                        println!("PINNED: {}", p);
                    }
                    for item in &block.items {
                        println!("  {}", item.chars().take(200).collect::<String>());
                    }
                    println!(
                        "\nestimated tokens: {} (budget {}) · dropped: {} item(s)",
                        block.estimated_tokens, budget, block.dropped
                    );
                }
            }
        }
        Commands::Config => {
            println!("data dir: {}", data_dir.display());
            println!("config file: {}", data_dir.join("config.json").display());
            println!("{}", serde_json::to_string_pretty(&config)?);
            println!("\nSet a provider key to use a real model, e.g.:");
            println!("  export OPENAI_API_KEY=sk-...   (OpenAI)");
            println!("  export ANTHROPIC_API_KEY=...   (Anthropic)");
            println!("  export GOOGLE_API_KEY=...      (Gemini)");
            println!("  # Ollama needs no key: ollama serve && ollama pull llama3.1");
            if !data_dir.join("config.json").exists() {
                save_config(&data_dir, &config).context("save default config")?;
                println!("\nWrote a default config file — edit it to change mode, provider and allowlists.");
            }
        }
        Commands::Tools => {
            for spec in ToolRegistry::specs() {
                println!(
                    "{:<12} {:?} — {}",
                    spec.name, spec.category, spec.description
                );
            }
            println!(
                "\n{} tools (Phase 4: browser + computer control included).",
                ToolRegistry::specs().len()
            );
        }
        Commands::Router { action } => match action {
            Some(RouterAction::Benchmark) => {
                // Intelligent model marketplace (Phase 3): compare
                // providers on *recorded* history only.
                let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
                let rows = memory.list_evaluations(200)?;
                if rows.is_empty() {
                    println!("No data yet — no runs recorded. Run `dream run \"<goal>\"` first; the benchmark ranks providers only from real history, never from invented numbers.");
                    return Ok(());
                }
                let outcomes: Vec<RunOutcome> = rows
                    .iter()
                    .map(|r| RunOutcome {
                        provider: r.provider.clone(),
                        success: r.success,
                        cost_usd: r.cost_usd,
                        latency_ms: r.latency_ms,
                        error_class: r.error_class.clone(),
                    })
                    .collect();
                let stats = benchmark_providers(&outcomes);
                println!("Model marketplace — from {} recorded run(s):", rows.len());
                for s in stats {
                    println!(
                        "  {:<12} {} run(s) | success {:.0}% | avg ${:.4} | avg {:.0} ms | provider-error rate {:.0}%",
                        s.provider,
                        s.runs,
                        s.success_rate * 100.0,
                        s.avg_cost_usd,
                        s.avg_latency_ms,
                        s.provider_error_rate * 100.0
                    );
                }
                println!("\n'unknown' = runs recorded before the provider was tracked. Ranking is best success rate, then lowest cost.");
            }
            None => {
                let router = IntelligenceRouter::new(RouterConfig::default());
                println!("Intelligence Router (task type -> provider/model, estimated cost for 1000 in / 500 out tokens):");
                for task in [
                    TaskType::Simple,
                    TaskType::Research,
                    TaskType::Coding,
                    TaskType::CodeReview,
                    TaskType::Vision,
                    TaskType::Private,
                    TaskType::Verification,
                ] {
                    let d = router.route(task);
                    println!(
                        "  {:<14} {:<12} {:<28} ${:.4} — {}",
                        format!("{:?}", task).to_lowercase(),
                        d.route.provider_id,
                        d.route.model,
                        d.estimated_cost_usd,
                        d.route.reason
                    );
                }
                println!("\nFallback chain: <provider> -> ollama -> demo.");
                println!("Costs are estimates from configured prices, not a bill.");
                println!("Try `dream router benchmark` for the ranking from recorded runs.");
            }
        },
        Commands::Research { topic, depth, out } => {
            let depth = dream_research::ResearchDepth::parse(&depth)
                .ok_or_else(|| anyhow::anyhow!("depth must be 'quick' or 'deep'"))?;
            println!(
                "Researching '{}' ({:?}) — DuckDuckGo + Wikipedia{} …",
                topic,
                depth,
                if depth == dream_research::ResearchDepth::Deep {
                    " + GitHub + page fetches"
                } else {
                    ""
                }
            );
            let topic_clone = topic.clone();
            let report = tokio::task::spawn_blocking(move || {
                dream_research::run_research(&topic_clone, depth)
            })
            .await??;
            let slug: String = topic
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .split('-')
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join("-")
                .chars()
                .take(40)
                .collect();
            let path = out.unwrap_or_else(|| {
                PathBuf::from(format!(
                    "research-{}.md",
                    if slug.is_empty() {
                        "topic".to_string()
                    } else {
                        slug
                    }
                ))
            });
            std::fs::write(&path, report.to_markdown())?;
            let verified = report
                .verified
                .iter()
                .filter(|v| v.status == dream_research::ClaimStatus::Verified)
                .count();
            let single = report
                .verified
                .iter()
                .filter(|v| v.status == dream_research::ClaimStatus::SingleSource)
                .count();
            println!("Report written to {}", path.display());
            println!(
                "sources: {} · verified facts: {} · single-source claims: {} · assumptions: {} · contradictions: {}",
                report.sources.len(),
                verified,
                single,
                report.assumptions.len(),
                report.contradictions.len()
            );
            for note in &report.engine_notes {
                println!("  {}", note);
            }
            if report.sources.is_empty() {
                println!("No live sources could be reached — nothing is presented as verified. Check the network and try again.");
            }
        }
        Commands::Team { action } => match action {
            TeamAction::Run {
                goal,
                provider,
                workspace,
                remote,
            } => {
                let ws = workspace
                    .or_else(|| config.workspace_root.clone())
                    .unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                    });
                let preferred = provider.as_deref().or(config.default_provider.as_deref());
                let providers = build_providers(preferred);
                println!(
                    "Dream Agent team run — mode: {} — workspace: {}",
                    mode.as_str(),
                    ws.display()
                );
                // Distributed team (Phase 7): the Researcher role is
                // delegated to a remote Dream Agent server over the
                // real /v1/run API. Its evidence is merged below and
                // labelled by origin (remote), never as local work.
                let mut remote_research: Option<serde_json::Value> = None;
                if let Some(remote_name) = &remote {
                    let registry = dream_remote::RemoteRegistry::open(&data_dir)?;
                    let Some(r) = registry.get(remote_name) else {
                        return Err(anyhow::anyhow!(
                            "no remote named '{}' — register it with `dream remote add {} <url>`",
                            remote_name,
                            remote_name
                        ));
                    };
                    let client = dream_remote::RemoteClient::new(r);
                    println!("Delegating Researcher to remote '{}' ({}) …", r.name, r.url);
                    let report = client.run_goal(&format!(
                        "Research the following goal and return the key findings, facts and sources: {}",
                        goal
                    ))?;
                    let status = report
                        .get("status")
                        .and_then(|s| s.as_str())
                        .unwrap_or("unknown");
                    println!("  remote Researcher finished: status={}", status);
                    if let Ok(memory) = MemoryStore::open(&data_dir.join("memory.db")) {
                        let _ = memory.record_conversation(
                            &format!("team-remote:{}", remote_name),
                            "remote",
                            &format!(
                                "remote Researcher (origin: remote '{}') for goal '{}': {}",
                                remote_name,
                                goal,
                                serde_json::to_string(&report)
                                    .unwrap_or_default()
                                    .chars()
                                    .take(500)
                                    .collect::<String>()
                            ),
                        );
                    }
                    remote_research = Some(report);
                }
                // Plan first, then build the team from the plan.
                let mut runtime = build_runtime(
                    mode,
                    ws.clone(),
                    data_dir.clone(),
                    &config,
                    providers,
                    false,
                )?;
                let plan = runtime.plan_only(&goal);
                let assignments = Coordinator::delegate(&plan);
                let mut team = Team::new();
                let mut agent_for_step: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                for a in &assignments {
                    let instance = team.spawn(a.role);
                    agent_for_step.insert(a.step_id.clone(), instance.id.clone());
                    let desc = plan
                        .steps
                        .iter()
                        .find(|st| st.id == a.step_id)
                        .map(|st| st.description.clone())
                        .unwrap_or_default();
                    println!(
                        "  [{}] {} → {} ({})",
                        a.step_id, desc, instance.id, a.reason
                    );
                }
                let groups = parallel_groups(&plan)?;
                println!("Parallel groups (steps in a group may run concurrently):");
                for (i, group) in groups.iter().enumerate() {
                    println!(
                        "  level {}: {}",
                        i,
                        group
                            .iter()
                            .map(|s| s.id.clone())
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
                let points = intervention_points(&plan);
                if !points.is_empty() {
                    println!("Human intervention points:");
                    for p in &points {
                        println!("  {} — {}", p.step_id, p.reason);
                    }
                }
                // Parallel reasoning: explore approaches before acting.
                let candidates = parallel_reason(
                    &goal,
                    &[
                        "direct plan",
                        "test-first plan with rollback",
                        "stepwise plan",
                    ],
                );
                if let Some(best) = pick_best(&candidates) {
                    println!(
                        "Parallel reasoning: best approach is '{}' (verification score {:.2})",
                        best.approach, best.verification_score
                    );
                }
                register_project(&data_dir, &ws, &goal);
                team.broadcast("coordinator", &format!("goal started: {}", goal));
                let report = runtime.run(&goal).await?;
                println!("\n=== Team run report ===");
                println!("status: {:?}", report.status);
                for step in &report.steps {
                    let agent = agent_for_step
                        .get(&step.step_id)
                        .map(|s| s.as_str())
                        .unwrap_or("coordinator");
                    let mark = if step.success { "ok " } else { "FAIL" };
                    println!(
                        "  [{}] {} ran '{}' ({} attempt(s), {} evidence)",
                        mark, agent, step.description, step.attempts, step.evidence_count
                    );
                    team.record_outcome(agent, step.success);
                }
                println!("\nAgent scores (from this run's evidence):");
                for agent in &team.agents {
                    println!(
                        "  {} ({:?}): {:.0}% over {} outcome(s)",
                        agent.id,
                        agent.role,
                        agent.score() * 100.0,
                        agent.successes + agent.failures
                    );
                }
                println!("evidence items: {}", report.evidence_count);
                if let Some(rr) = &remote_research {
                    println!(
                        "\nRemote evidence (origin: remote, Researcher role): {}",
                        serde_json::to_string(rr)
                            .unwrap_or_default()
                            .chars()
                            .take(800)
                            .collect::<String>()
                    );
                }
                if let Some(e) = &report.error {
                    println!("error: {}", e);
                }
            }
        },
        Commands::Resume { project } => {
            let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
            let Some(p) = memory.get_project(&project)? else {
                println!("No project named '{}' in memory.", project);
                let all = memory.list_projects()?;
                if all.is_empty() {
                    println!("No projects yet. Run `dream run \"<goal>\"` first, or create one with the project API.");
                } else {
                    println!("Known projects:");
                    for proj in all {
                        println!("  {} — {}", proj.name, proj.path);
                    }
                }
                return Ok(());
            };
            println!("Resuming project '{}' — {}", p.name, p.description);
            println!("path: {}", p.path);
            if !p.instructions.is_empty() {
                println!("project instructions: {}", p.instructions);
            }
            if p.state_json != "{}" {
                println!("saved state: {}", p.state_json);
            }
            let ws = PathBuf::from(&p.path);
            if ws.exists() {
                println!("workspace exists on disk: {}", ws.display());
                if let Some(cfg) = load_project_config(&ws) {
                    println!("dream-agent.yaml: {}", cfg);
                }
            } else {
                println!("WARNING: workspace path no longer exists: {}", ws.display());
            }
            let tasks = memory.list_project_tasks(&project)?;
            println!(
                "Open tasks ({}):",
                tasks.iter().filter(|t| t.status == "open").count()
            );
            for t in &tasks {
                println!("  [{}] {} — {}", t.status, t.id, t.title);
            }
            println!("Recent decisions (why, not just what):");
            for d in memory.recent_decisions(5)? {
                println!("  {} — why: {}", d.decision, d.reason);
            }
            // Remember the resume itself, so the next session sees it.
            let _ = memory.record_conversation(
                &format!("resume:{}", project),
                "system",
                &format!("resumed project {} at {}", project, p.path),
            );
        }
        Commands::Lab { action } => match action {
            LabAction::Propose => {
                let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
                let rows = memory.list_evaluations(200)?;
                let fresh = propose_improvements(&rows);
                let mut stored = load_proposals(&data_dir)?;
                for proposal in fresh {
                    if !stored
                        .iter()
                        .any(|p: &ImprovementProposal| p.id == proposal.id)
                    {
                        stored.push(proposal);
                    }
                }
                save_proposals(&data_dir, &stored)?;
                if stored.is_empty() {
                    println!("No proposals — no recorded history to learn from, or history is already good. Run `dream run \"<goal>\"` a few times first.");
                }
                for p in &stored {
                    println!(
                        "[{}] {} — {} (v{}, status: {:?})\n    evidence: {}\n    change: {:?}",
                        p.id, p.title, p.rationale, p.version, p.status, p.evidence, p.change
                    );
                }
                println!("\nProposals are suggestions only. Apply one with `dream lab apply <id>`; nothing changes until you do.");
            }
            LabAction::List => {
                let stored = load_proposals(&data_dir)?;
                if stored.is_empty() {
                    println!("No proposals stored. Run `dream lab propose` first.");
                }
                for p in &stored {
                    println!(
                        "[{}] {} (v{}, {:?}) — {:?}",
                        p.id, p.title, p.version, p.status, p.change
                    );
                }
            }
            LabAction::Apply { id } => {
                let mut stored = load_proposals(&data_dir)?;
                let Some(idx) = stored.iter().position(|p| p.id == id) else {
                    println!(
                        "No proposal '{}'. Run `dream lab list` to see stored proposals.",
                        id
                    );
                    return Ok(());
                };
                if stored[idx].status != ProposalStatus::Proposed {
                    println!(
                        "Proposal {} is {:?} — only Proposed proposals can be applied.",
                        id, stored[idx].status
                    );
                    return Ok(());
                }
                let proposal = &mut stored[idx];
                // Apply the config-level change and record the previous value.
                match &proposal.change {
                    ConfigChange::RouterOverride {
                        task_type,
                        provider,
                        model,
                    } => {
                        let prev = config.router_overrides.get(task_type).cloned();
                        proposal.previous_value_json = Some(serde_json::to_string(&prev)?);
                        let defaults =
                            TaskType::parse(task_type).map(dream_reasoning::default_route);
                        config.router_overrides.insert(
                            task_type.clone(),
                            Route {
                                provider_id: provider.clone(),
                                model: model.clone(),
                                cost_input_per_1k: defaults
                                    .as_ref()
                                    .map(|r| r.cost_input_per_1k)
                                    .unwrap_or(0.0),
                                cost_output_per_1k: defaults
                                    .as_ref()
                                    .map(|r| r.cost_output_per_1k)
                                    .unwrap_or(0.0),
                                reason: format!("Lab proposal {} (evidence-based)", id),
                            },
                        );
                        println!(
                            "Router override applied: {} tasks -> {} ({})",
                            task_type, provider, model
                        );
                    }
                    ConfigChange::TerminalTimeoutSecs { secs } => {
                        proposal.previous_value_json =
                            Some(serde_json::to_string(&config.terminal_timeout_secs)?);
                        config.terminal_timeout_secs = Some(*secs);
                        println!("Terminal timeout set to {}s", secs);
                    }
                    ConfigChange::RetryPolicy {
                        max_attempts,
                        base_backoff_ms: _,
                    } => {
                        proposal.previous_value_json =
                            Some(serde_json::to_string(&config.retry_max_attempts)?);
                        config.retry_max_attempts = Some(*max_attempts);
                        println!("Max retries per step set to {}", max_attempts);
                    }
                }
                proposal.status = ProposalStatus::Applied;
                proposal.version += 1;
                let version = proposal.version;
                save_config(&data_dir, &config)?;
                save_proposals(&data_dir, &stored)?;
                println!(
                    "Proposal {} applied (v{}). Roll back with `dream lab rollback {}`.",
                    id, version, id
                );
            }
            LabAction::Rollback { id } => {
                let mut stored = load_proposals(&data_dir)?;
                let Some(idx) = stored.iter().position(|p| p.id == id) else {
                    println!("No proposal '{}'.", id);
                    return Ok(());
                };
                if stored[idx].status != ProposalStatus::Applied {
                    println!(
                        "Proposal {} is {:?} — only Applied proposals can be rolled back.",
                        id, stored[idx].status
                    );
                    return Ok(());
                }
                let proposal = &mut stored[idx];
                let prev_json = proposal
                    .previous_value_json
                    .clone()
                    .unwrap_or_else(|| "null".to_string());
                match &proposal.change {
                    ConfigChange::RouterOverride { task_type, .. } => {
                        let prev: Option<Route> = serde_json::from_str(&prev_json)?;
                        match prev {
                            Some(route) => {
                                config.router_overrides.insert(task_type.clone(), route);
                            }
                            None => {
                                config.router_overrides.remove(task_type);
                            }
                        }
                        println!(
                            "Router override for '{}' restored to its previous value.",
                            task_type
                        );
                    }
                    ConfigChange::TerminalTimeoutSecs { .. } => {
                        config.terminal_timeout_secs = serde_json::from_str(&prev_json)?;
                        println!("Terminal timeout restored to its previous value.");
                    }
                    ConfigChange::RetryPolicy { .. } => {
                        config.retry_max_attempts = serde_json::from_str(&prev_json)?;
                        println!("Retry policy restored to its previous value.");
                    }
                }
                proposal.status = ProposalStatus::RolledBack;
                proposal.version += 1;
                let version = proposal.version;
                save_config(&data_dir, &config)?;
                save_proposals(&data_dir, &stored)?;
                println!("Proposal {} rolled back (v{}).", id, version);
            }
        },
        Commands::Serve {
            addr,
            open,
            expose,
            i_understand_the_risk,
        } => {
            let addr = if expose {
                // --expose: bind all interfaces so another machine
                // can reach this server (e.g. `dream remote run`).
                // Refuse to start unauthenticated unless the operator
                // explicitly accepts the risk.
                if std::env::var("DREAM_API_TOKEN")
                    .map(|t| t.trim().is_empty())
                    .unwrap_or(true)
                    && !i_understand_the_risk
                {
                    anyhow::bail!("Refusing to start: --expose would bind the API to 0.0.0.0:8080 with no authentication (DREAM_API_TOKEN is not set). Set DREAM_API_TOKEN and retry, or pass --i-understand-the-risk to expose the API unauthenticated.");
                }
                println!("⚠  --expose: the API will listen on 0.0.0.0:8080 — reachable from your whole network.");
                if std::env::var("DREAM_API_TOKEN")
                    .map(|t| !t.trim().is_empty())
                    .unwrap_or(false)
                {
                    println!("⚠  Token auth is ON (DREAM_API_TOKEN): remote callers need the Bearer token.");
                } else {
                    println!("⚠  WARNING: --i-understand-the-risk passed — the exposed API is unauthenticated. Anyone on your network can run goals on this machine.");
                }
                "0.0.0.0:8080".to_string()
            } else {
                addr
            };
            println!(
                "Dream Agent API on http://{} — dashboard at http://{} (GET /health, GET /v1/status, POST /v1/plan, POST /v1/run, GET /v1/tools, GET /v1/skills, GET /v1/monitor, GET /mcp/sse)",
                addr, addr
            );
            if std::env::var("DREAM_API_TOKEN")
                .map(|t| !t.trim().is_empty())
                .unwrap_or(false)
            {
                println!("Token auth is ON (DREAM_API_TOKEN): /v1/* and /mcp/* need a Bearer token; /health and the dashboard page stay open.");
            } else if expose {
                println!("No DREAM_API_TOKEN set: the exposed API is unauthenticated on 0.0.0.0:8080 (--i-understand-the-risk was passed). Do not leave this running.");
            } else {
                println!("No DREAM_API_TOKEN set: the API is unauthenticated (non-loopback binds are refused without a token). Set DREAM_API_TOKEN before exposing it.");
            }
            if open {
                open_dashboard(&addr);
            }
            let workspace = config
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let server = dream_api::ApiServer::new(&addr, mode.as_str())
                .with_data_dir(data_dir.clone())
                .with_workspace(workspace)
                .allow_unauthenticated_expose(i_understand_the_risk);
            server.serve().await?;
        }
        Commands::Dashboard { addr } => {
            println!("Dream Agent dashboard: http://{}", addr);
            open_dashboard(&addr);
            let workspace = config
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let server = dream_api::ApiServer::new(&addr, mode.as_str())
                .with_data_dir(data_dir.clone())
                .with_workspace(workspace);
            server.serve().await?;
        }
        Commands::Monitor => {
            let summary = dream_monitor::summarize(&data_dir)?;
            print!("{}", dream_monitor::render_text(&summary));
        }
        Commands::Workspace { action } => match action {
            WorkspaceAction::Init { path, name } => {
                let root = if path.is_absolute() {
                    path.clone()
                } else {
                    std::env::current_dir()?.join(path)
                };
                std::fs::create_dir_all(root.join(".dream"))?;
                std::fs::create_dir_all(root.join("workflows"))?;
                let project_name = name.clone().unwrap_or_else(|| {
                    root.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "project".to_string())
                });
                let config_path = root.join("dream-agent.yaml");
                if !config_path.exists() {
                    std::fs::write(
                        &config_path,
                        format!(
                            "# Dream Agent project config (Phase 6).\n# The agent reads this when it resumes the project.\nname: {}\nmode: {}\nworkspace: .\n\n# What the agent should know about this project (free text).\ninstructions: \"\"\n",
                            project_name,
                            mode.as_str()
                        ),
                    )?;
                }
                let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
                memory.create_project(
                    &project_name,
                    &root.to_string_lossy(),
                    "Initialised with `dream workspace init`.",
                )?;
                println!("Workspace initialised: {}", root.display());
                println!("  dream-agent.yaml  (project config)");
                println!("  .dream/           (project state)");
                println!("  workflows/        (workflow JSON files)");
                println!(
                    "Project '{}' registered — resume it later with `dream resume {}`.",
                    project_name, project_name
                );
            }
            WorkspaceAction::Show { path } => {
                let root = if path.is_absolute() {
                    path.clone()
                } else {
                    std::env::current_dir()?.join(path)
                };
                println!("Workspace: {}", root.display());
                let config = root.join("dream-agent.yaml");
                if config.exists() {
                    println!("--- dream-agent.yaml ---");
                    println!("{}", std::fs::read_to_string(&config)?);
                } else {
                    println!("No dream-agent.yaml — run `dream workspace init` to create one.");
                }
                let mut entries: Vec<_> = std::fs::read_dir(&root)?
                    .filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .collect();
                entries.sort();
                println!("--- files (top level, max 100) ---");
                for p in entries.into_iter().take(100) {
                    let kind = if p.is_dir() { "dir " } else { "file" };
                    println!(
                        "  {} {}",
                        kind,
                        p.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default()
                    );
                }
            }
        },
        Commands::Workflow { action } => match action {
            WorkflowAction::List { dir } => {
                let mut dirs = Vec::new();
                if let Some(d) = dir {
                    dirs.push(d.clone());
                } else {
                    let ws = config.workspace_root.clone().unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                    });
                    dirs.push(ws.join("workflows"));
                    dirs.push(ws.join("workflows").join("examples"));
                }
                let mut found = false;
                for d in dirs {
                    for path in dream_workflows::list_workflows(&d) {
                        match dream_workflows::Workflow::load(&path) {
                            Ok(w) => {
                                println!(
                                    "{} — {} step(s) — {}",
                                    w.name,
                                    w.steps.len(),
                                    path.display()
                                );
                                found = true;
                            }
                            Err(e) => println!("{} — INVALID: {}", path.display(), e),
                        }
                    }
                }
                if !found {
                    println!("No workflows found. Examples live in workflows/examples/ (research-then-write, code-review, daily-digest).");
                }
            }
            WorkflowAction::Validate { file } => {
                let workflow = dream_workflows::Workflow::load(&file)?;
                let problems = workflow.problems();
                if problems.is_empty() {
                    println!(
                        "Workflow '{}' is valid ({} step(s)).",
                        workflow.name,
                        workflow.steps.len()
                    );
                } else {
                    println!("Workflow '{}' is invalid:", workflow.name);
                    for p in problems {
                        println!("  - {}", p);
                    }
                    anyhow::bail!("workflow validation failed");
                }
            }
            WorkflowAction::Run { file, workspace } => {
                let workflow = dream_workflows::Workflow::load(&file)?;
                let ws = workspace
                    .or_else(|| config.workspace_root.clone())
                    .unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                    });
                let runner = dream_workflows::WorkflowRunner::new(ws, data_dir.clone(), mode);
                let report = runner.run(&workflow).await?;
                println!(
                    "Workflow '{}' {} (run {})",
                    report.workflow,
                    if report.success {
                        "succeeded"
                    } else {
                        "FAILED"
                    },
                    report.run_id
                );
                for step in &report.steps {
                    println!(
                        "  [{}] {} — {}",
                        if step.skipped {
                            "skip"
                        } else if step.success {
                            "ok  "
                        } else {
                            "FAIL"
                        },
                        step.label,
                        step.output.chars().take(160).collect::<String>()
                    );
                }
                if let Some(cp) = &report.checkpoint_id {
                    println!("Checkpoint taken before the run: {} (restore with `dream checkpoint restore {}`)", cp, cp);
                }
                if !report.success {
                    anyhow::bail!("workflow run failed");
                }
            }
        },
        Commands::Checkpoint { action } => {
            let store = dream_checkpoints::CheckpointStore::new(&data_dir)?;
            match action {
                CheckpointAction::List => {
                    let list = store.list();
                    if list.is_empty() {
                        println!("No checkpoints yet. Runs create one automatically; `dream checkpoint create` makes one now.");
                    }
                    for c in list {
                        println!(
                            "{} | {} | {} file(s) | git {} | {}",
                            c.id,
                            c.label,
                            c.files.len(),
                            c.git_head
                                .as_deref()
                                .map(|h| &h[..7.min(h.len())])
                                .unwrap_or("-"),
                            c.created_unix
                        );
                    }
                }
                CheckpointAction::Create { label, workspace } => {
                    let ws = workspace
                        .or_else(|| config.workspace_root.clone())
                        .unwrap_or_else(|| std::env::current_dir().unwrap());
                    let ckpt = store.create(&ws, &label, None)?;
                    println!(
                        "checkpoint {} created ({} files, git {})",
                        ckpt.id,
                        ckpt.files.len(),
                        ckpt.git_head.as_deref().unwrap_or("-")
                    );
                }
                CheckpointAction::Restore { id, workspace } => {
                    let ws = workspace
                        .or_else(|| config.workspace_root.clone())
                        .unwrap_or_else(|| std::env::current_dir().unwrap());
                    let rep = store.restore(&ws, &id)?;
                    println!(
                        "restored checkpoint {}: {} file(s) restored, {} removed",
                        rep.checkpoint_id, rep.files_restored, rep.files_removed
                    );
                }
                CheckpointAction::Rollback { workspace } => {
                    let ws = workspace
                        .or_else(|| config.workspace_root.clone())
                        .unwrap_or_else(|| std::env::current_dir().unwrap());
                    let Some(latest) = store.latest() else {
                        println!("No checkpoints to roll back to.");
                        return Ok(());
                    };
                    let rep = store.restore(&ws, &latest.id)?;
                    println!(
                        "rolled back to {} ({}): {} file(s) restored, {} removed",
                        latest.id, latest.label, rep.files_restored, rep.files_removed
                    );
                }
            }
        }
        Commands::Mcp { action } => match action {
            McpAction::Serve => {
                // Full tool registry, permission-checked: in Observe
                // mode only read-only tools are listed and runnable;
                // Supervised/Autonomous follow the mode's policy
                // (mutating tools need approval, which an MCP client
                // cannot give — they fail with a clear error).
                let ws = config
                    .workspace_root
                    .clone()
                    .unwrap_or_else(|| std::env::current_dir().unwrap());
                let server = dream_mcp::McpServer::with_registry(ws, data_dir.clone(), mode);
                server.serve_stdio().await?;
            }
            McpAction::List { command } => {
                let (prog, args) = split_command(&command)?;
                let mut client = dream_mcp::McpStdioClient::spawn(&prog, &args).await?;
                client.initialize().await?;
                let tools = client.list_tools().await?;
                if tools.is_empty() {
                    println!("No tools reported.");
                }
                for t in tools {
                    println!("{}", t);
                }
                client.shutdown().await?;
            }
            McpAction::Call {
                tool,
                args,
                command,
            } => {
                let (prog, cargs) = split_command(&command)?;
                let arguments: serde_json::Value =
                    serde_json::from_str(&args).context("args must be valid JSON")?;
                let mut client = dream_mcp::McpStdioClient::spawn(&prog, &cargs).await?;
                client.initialize().await?;
                let out = client.call_tool(&tool, arguments).await?;
                println!("{}", serde_json::to_string_pretty(&out)?);
                client.shutdown().await?;
            }
            McpAction::Prompts { command } => {
                let (prog, args) = split_command(&command)?;
                let mut client = dream_mcp::McpStdioClient::spawn(&prog, &args).await?;
                client.initialize().await?;
                let prompts = client.list_prompts().await?;
                if prompts.is_empty() {
                    println!("No prompts reported.");
                }
                for p in prompts {
                    println!("{}", p);
                }
                client.shutdown().await?;
            }
            McpAction::Resources { command } => {
                let (prog, args) = split_command(&command)?;
                let mut client = dream_mcp::McpStdioClient::spawn(&prog, &args).await?;
                client.initialize().await?;
                let resources = client.list_resources().await?;
                if resources.is_empty() {
                    println!("No resources reported.");
                }
                for r in resources {
                    println!("{}", r);
                }
                client.shutdown().await?;
            }
            McpAction::Sse { url } => {
                let mut client = dream_mcp::McpSseClient::connect(&url).await?;
                let init = client.initialize().await?;
                println!(
                    "Connected to {} (server: {})",
                    url,
                    init["serverInfo"]["name"].as_str().unwrap_or("?")
                );
                let tools = client.list_tools().await?;
                if tools.is_empty() {
                    println!("No tools reported.");
                }
                for t in tools {
                    println!("{}", t);
                }
            }
        },
        Commands::Skill { action } => {
            // Local-first marketplace: skills live in
            // <data-dir>/skills (registry.json + installed/*.lua).
            // There is no online store.
            let registry = dream_skills::SkillRegistry::new(&data_dir.join("skills"))?;
            match action {
                SkillAction::List => {
                    let skills = registry.list();
                    if skills.is_empty() {
                        println!("No skills installed. See `dream skill bundled` for the shipped skills, then `dream skill install <path>`.");
                    }
                    for m in skills {
                        println!(
                            "{} v{} — {} [{}]{}",
                            m.name,
                            m.version,
                            m.description,
                            m.capabilities.join(", "),
                            if m.ratings_count > 0 {
                                format!(
                                    " | {:.1}★ ({} rating(s), local)",
                                    m.rating, m.ratings_count
                                )
                            } else {
                                String::new()
                            }
                        );
                    }
                }
                SkillAction::Bundled => {
                    // Prefer the skills dir in the current directory
                    // (running from the repo root), then next to the
                    // binary, then in an ancestor of the binary
                    // (target/debug/dream -> <repo>/skills).
                    let mut candidates = vec![
                        std::env::current_dir().unwrap().join("skills"),
                        std::env::current_exe()
                            .ok()
                            .and_then(|e| e.parent().map(|p| p.join("skills")))
                            .unwrap_or_else(|| PathBuf::from("skills")),
                    ];
                    if let Ok(exe) = std::env::current_exe() {
                        let mut dir = exe.parent().map(|p| p.to_path_buf());
                        for _ in 0..4 {
                            let Some(d) = dir else { break };
                            candidates.push(d.join("skills"));
                            dir = d.parent().map(|p| p.to_path_buf());
                        }
                    }
                    let mut bundled = Vec::new();
                    for dir in candidates {
                        if dir.exists() {
                            bundled = dream_skills::list_bundled(&dir);
                            if !bundled.is_empty() {
                                break;
                            }
                        }
                    }
                    if bundled.is_empty() {
                        println!(
                            "No bundled skills found (looked in ./skills and next to the binary)."
                        );
                    }
                    for m in bundled {
                        println!(
                            "{} v{} — {} [{}]  (install: dream skill install skills/{}.lua)",
                            m.name,
                            m.version,
                            m.description,
                            m.capabilities.join(", "),
                            m.name
                        );
                    }
                }
                SkillAction::Install { path } => {
                    let m = registry.install(&path)?;
                    println!(
                        "Installed {} v{} by {} ({}).",
                        m.name, m.version, m.author, m.description
                    );
                    println!("Run `dream skill test {}` before trusting it.", m.name);
                }
                SkillAction::Uninstall { name } => {
                    registry.uninstall(&name)?;
                    println!("Uninstalled {}.", name);
                }
                SkillAction::Info { name } => {
                    let m = registry.info(&name)?;
                    println!("{}", serde_json::to_string_pretty(&m)?);
                }
                SkillAction::Search { query } => {
                    let found = registry.search(&query);
                    if found.is_empty() {
                        println!("No installed skills match '{}'.", query);
                    }
                    for m in found {
                        println!("{} v{} — {}", m.name, m.version, m.description);
                    }
                }
                SkillAction::Run { name, workspace } => {
                    let ws = workspace
                        .or_else(|| config.workspace_root.clone())
                        .unwrap_or_else(|| std::env::current_dir().unwrap());
                    let out = registry.run(&name, &ws, &serde_json::json!({}))?;
                    println!("{}", serde_json::to_string_pretty(&out)?);
                }
                SkillAction::Test { name } => {
                    // Test in a scratch workspace so the skill cannot
                    // see real project files.
                    let scratch = std::env::temp_dir().join(format!(
                        "dream-skill-test-{}",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.subsec_nanos())
                            .unwrap_or(0)
                    ));
                    std::fs::create_dir_all(&scratch)?;
                    std::fs::write(
                        scratch.join("sample.txt"),
                        "hello from the test workspace\n",
                    )?;
                    match registry.test(&name, &scratch) {
                        Ok(out) => {
                            println!("Skill '{}' PASSED its test.", name);
                            println!("{}", serde_json::to_string_pretty(&out)?);
                        }
                        Err(e) => {
                            println!("Skill '{}' FAILED its test: {}", name, e);
                        }
                    }
                    let _ = std::fs::remove_dir_all(&scratch);
                }
                SkillAction::Rate { name, stars } => {
                    let m = registry.rate(&name, stars)?;
                    println!(
                        "Rated {} {}★ — local average now {:.1}★ ({} rating(s)).",
                        m.name, stars, m.rating, m.ratings_count
                    );
                }
                SkillAction::Recommend { goal } => {
                    let recs = registry.recommend(&goal);
                    if recs.is_empty() {
                        println!("No installed skill matches '{}'.", goal);
                    } else {
                        println!("Recommendations for '{}' (simple keyword matching — not semantic understanding):", goal);
                        for (m, score) in recs {
                            println!(
                                "  {:.0}%  {} v{} — {}",
                                score * 100.0,
                                m.name,
                                m.version,
                                m.description
                            );
                        }
                    }
                }
            }
        }
        Commands::Plugin { action } => match action {
            PluginAction::New { name } => {
                let dir = dream_plugin_sdk::scaffold_plugin(
                    &name,
                    &std::env::current_dir().unwrap().join("plugins"),
                )?;
                println!("Scaffolded plugin '{}' at {}", name, dir.display());
                println!("Install and test it with:");
                println!("  dream skill install {}/skill.lua", dir.display());
                println!("  dream skill test {}", name);
            }
        },
        Commands::Wasm { action } => match action {
            WasmAction::Run {
                file,
                function,
                a,
                b,
            } => {
                let mut plugin = dream_wasm::WasmHost::load_file(&file)?;
                let result = plugin.run_i32(&function, (a, b))?;
                println!("{}({}, {}) = {}", function, a, b, result);
                if !plugin.log.is_empty() {
                    println!("plugin log: {}", plugin.log.join(" | "));
                }
            }
            WasmAction::Info { file } => {
                let plugin = dream_wasm::WasmHost::load_file(&file)?;
                println!("WASM plugin: {}", file.display());
                println!("exports: {}", plugin.exports().join(", "));
                println!("fuel limit: {} instructions per call", plugin.fuel_limit());
            }
        },
        Commands::Voice { action } => match action {
            VoiceAction::Transcribe { file } => {
                let info = dream_voice::probe_audio(&file)?;
                println!(
                    "Audio: {} — {} bytes{}",
                    file.display(),
                    info.size_bytes,
                    match info.duration_secs {
                        Some(d) => format!(", {:.1}s", d),
                        None => String::new(),
                    }
                );
                match dream_voice::transcribe(&file) {
                    Ok(t) => {
                        println!("Engine: {}", t.engine);
                        println!("Transcript: {}", t.text);
                        let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
                        let _ = memory.record_conversation(
                            "voice",
                            "user",
                            &format!("[voice transcript, engine: {}] {}", t.engine, t.text),
                        );
                        println!("(Transcript stored in memory, source: voice.)");
                    }
                    Err(e) => {
                        println!("Could not transcribe:\n{}", e);
                    }
                }
            }
            VoiceAction::Speak { text, out } => match dream_voice::speak(&text, out.as_deref()) {
                Ok((engine, written)) => {
                    println!("Spoken with {}.", engine);
                    if let Some(p) = written {
                        println!("WAV written to {}", p.display());
                    }
                }
                Err(e) => println!("Could not speak:\n{}", e),
            },
            VoiceAction::Run { file, workspace } => {
                let transcript = dream_voice::transcribe(&file)?;
                println!("Heard ({}): {}", transcript.engine, transcript.text);
                if transcript.text.trim().is_empty() {
                    println!("The transcript is empty — nothing to run.");
                    return Ok(());
                }
                let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
                let _ = memory.record_conversation(
                    "voice",
                    "user",
                    &format!(
                        "[voice transcript, engine: {}] {}",
                        transcript.engine, transcript.text
                    ),
                );
                let ws = workspace
                    .or_else(|| config.workspace_root.clone())
                    .unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                    });
                register_project(&data_dir, &ws, &transcript.text);
                let mut runtime =
                    build_runtime(mode, ws, data_dir, &config, build_providers(None), false)?;
                let report = runtime.run(&transcript.text).await?;
                println!("\n=== Run report (from voice) ===");
                println!("status: {:?}", report.status);
                println!("steps: {}", report.steps.len());
                println!("evidence items: {}", report.evidence_count);
                if let Some(e) = &report.error {
                    println!("error: {}", e);
                }
            }
        },
        Commands::Vision { action } => match action {
            VisionAction::Describe { file } => {
                if dream_vision::vision_provider_available() {
                    match dream_vision::describe_with_provider(
                        &file,
                        "Describe this image in detail: what it shows, any text, and anything unusual.",
                    ) {
                        Ok(d) => println!("[vision: ai]\n{}", d),
                        Err(e) => {
                            println!("AI vision failed ({}); falling back to local analysis.", e);
                            let a = dream_vision::analyze_local(&file)?;
                            println!("[vision: local]\n{}", a.describe());
                        }
                    }
                } else {
                    let a = dream_vision::analyze_local(&file)?;
                    println!("[vision: local — not AI vision]\n{}", a.describe());
                }
            }
            VisionAction::Ocr { file } => match dream_vision::ocr(&file) {
                Ok(text) => {
                    if text.is_empty() {
                        println!("OCR found no text in {}.", file.display());
                    } else {
                        println!("OCR text:\n{}", text);
                    }
                }
                Err(e) => println!("Could not OCR:\n{}", e),
            },
        },
        Commands::Create { action } => match action {
            CreateAction::Report { topic, out } => {
                let path = out.unwrap_or_else(|| {
                    PathBuf::from(format!("report-{}.md", dream_creative::slug(&topic)))
                });
                println!("Researching '{}' (deep) …", topic);
                let md = tokio::task::spawn_blocking(move || {
                    dream_creative::create_report(&topic, &path)
                })
                .await??;
                println!("Report written. {} bytes.", md.len());
            }
            CreateAction::Slides { topic, out } => {
                let path = out.unwrap_or_else(|| {
                    PathBuf::from(format!("slides-{}.html", dream_creative::slug(&topic)))
                });
                println!("Researching '{}' and building slides …", topic);
                let path = tokio::task::spawn_blocking(move || {
                    dream_creative::create_slides(&topic, &path)
                })
                .await??;
                println!(
                    "Slide deck written to {} — open it in a browser (← → to navigate).",
                    path.display()
                );
            }
            CreateAction::Summary { file, sentences } => {
                let out = dream_creative::create_summary(&file, sentences)?;
                println!("Summary written to {}", out.display());
            }
            CreateAction::Newsletter { topic, out } => {
                let path = out.unwrap_or_else(|| {
                    PathBuf::from(format!("newsletter-{}.md", dream_creative::slug(&topic)))
                });
                println!("Building newsletter on '{}' …", topic);
                let data_dir2 = data_dir.clone();
                let md = tokio::task::spawn_blocking(move || {
                    dream_creative::create_newsletter(&topic, &data_dir2, &path)
                })
                .await??;
                println!("Newsletter written. {} bytes.", md.len());
            }
        },
        Commands::Schedule { action } => match action {
            ScheduleAction::Add {
                name,
                cron,
                workflow,
                goal,
                workspace,
            } => {
                let (kind, target) = match (workflow, goal) {
                    (Some(w), None) => {
                        (dream_cron::ScheduleKind::Workflow, w.display().to_string())
                    }
                    (None, Some(g)) => (dream_cron::ScheduleKind::Goal, g),
                    _ => {
                        return Err(anyhow::anyhow!(
                            "a schedule needs exactly one of --workflow <file> or --goal \"<goal>\""
                        ));
                    }
                };
                let mut schedule = dream_cron::Schedule::new(&name, &cron, kind, &target)?;
                if let Some(ws) = workspace {
                    schedule.workspace = ws.display().to_string();
                }
                let next = schedule.next_run_unix;
                let mut store = dream_cron::ScheduleStore::open(&data_dir)?;
                store.add(schedule)?;
                println!(
                    "Schedule '{}' added: {} — next run: {}",
                    name,
                    cron,
                    match next {
                        Some(t) => format!("{}", t),
                        None => "never (no matching time in the next year)".to_string(),
                    }
                );
                println!("It runs while `dream schedule run` (or `dream serve`) is running.");
            }
            ScheduleAction::List => {
                let store = dream_cron::ScheduleStore::open(&data_dir)?;
                if store.schedules.is_empty() {
                    println!("No schedules. Add one with `dream schedule add <name> --cron \"0 9 * * *\" --goal \"...\"`.");
                }
                for s in &store.schedules {
                    println!(
                        "{} — {} {:?} '{}' — next: {} — last: {} — runs: {} — {}",
                        s.name,
                        s.cron,
                        s.kind,
                        s.target,
                        s.next_run_unix
                            .map(|t| t.to_string())
                            .unwrap_or_else(|| "never".to_string()),
                        s.last_status
                            .clone()
                            .unwrap_or_else(|| "never run".to_string()),
                        s.run_count,
                        if s.enabled { "enabled" } else { "disabled" }
                    );
                }
            }
            ScheduleAction::Remove { name } => {
                let mut store = dream_cron::ScheduleStore::open(&data_dir)?;
                if store.remove(&name)? {
                    println!("Schedule '{}' removed.", name);
                } else {
                    println!("No schedule named '{}'.", name);
                }
            }
            ScheduleAction::RunNow { name } => {
                let status = run_schedule_now(&name, &data_dir, &config, mode).await?;
                println!("Schedule '{}' ran now: {}", name, status);
            }
            ScheduleAction::Run => {
                println!("Scheduler daemon running — ticking every 30 s. Ctrl-C to stop.");
                println!("Schedules run while this process is alive; `dream schedule run-now <name>` runs one immediately.");
                loop {
                    let now = dream_cron::now_unix();
                    let due: Vec<String> = {
                        let store = dream_cron::ScheduleStore::open(&data_dir)?;
                        store.due(now).iter().map(|s| s.name.clone()).collect()
                    };
                    for name in due {
                        match run_schedule_now(&name, &data_dir, &config, mode).await {
                            Ok(status) => println!("[schedule {}] {}", name, status),
                            Err(e) => println!("[schedule {}] failed: {}", name, e),
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                }
            }
        },
        Commands::Remote { action } => match action {
            RemoteAction::Add { name, url, token } => {
                let mut registry = dream_remote::RemoteRegistry::open(&data_dir)?;
                registry.add(dream_remote::Remote {
                    name: name.clone(),
                    url,
                    token,
                })?;
                println!(
                    "Remote '{}' registered. Check it with `dream remote check {}`.",
                    name, name
                );
            }
            RemoteAction::List => {
                let registry = dream_remote::RemoteRegistry::open(&data_dir)?;
                if registry.remotes.is_empty() {
                    println!("No remotes registered. Add one with `dream remote add <name> <url> [--token X]`.");
                    println!("(There is no hosted Dream cloud — a remote is another `dream serve` you run yourself.)");
                }
                for r in &registry.remotes {
                    println!(
                        "{} — {} — token: {}",
                        r.name,
                        r.url,
                        if r.token.is_some() { "set" } else { "none" }
                    );
                }
            }
            RemoteAction::Remove { name } => {
                let mut registry = dream_remote::RemoteRegistry::open(&data_dir)?;
                if registry.remove(&name)? {
                    println!("Remote '{}' removed.", name);
                } else {
                    println!("No remote named '{}'.", name);
                }
            }
            RemoteAction::Check { name } => {
                let registry = dream_remote::RemoteRegistry::open(&data_dir)?;
                let Some(r) = registry.get(&name) else {
                    return Err(anyhow::anyhow!("no remote named '{}'", name));
                };
                let client = dream_remote::RemoteClient::new(r);
                let health = client.health()?;
                println!(
                    "Remote '{}' is up: {}",
                    name,
                    serde_json::to_string(&health).unwrap_or_default()
                );
            }
            RemoteAction::Run { name, goal } => {
                let registry = dream_remote::RemoteRegistry::open(&data_dir)?;
                let Some(r) = registry.get(&name) else {
                    return Err(anyhow::anyhow!("no remote named '{}'", name));
                };
                let client = dream_remote::RemoteClient::new(r);
                println!("Running goal on remote '{}' …", name);
                let report = client.run_goal(&goal)?;
                println!(
                    "Remote run report (origin: remote '{}'):\n{}",
                    name,
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
            }
        },
        Commands::Analyze { file, out } => {
            let (md, _json) = dream_analysis::analyze_file(&file)?;
            let path = out.unwrap_or_else(|| {
                let stem = file
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "analysis".to_string());
                file.parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(format!("{}.analysis.md", stem))
            });
            std::fs::write(&path, &md)?;
            println!("{}", md);
            println!("Report written to {}", path.display());
        }
        Commands::Doctor { json } => {
            let token = std::env::var("DREAM_API_TOKEN").ok();
            let report = dream_doctor::run_doctor(&data_dir, token.as_deref());
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into())
                );
            } else {
                print!("{}", dream_doctor::format_report(&report));
            }
            if !report.healthy {
                std::process::exit(1);
            }
        }
        Commands::Benchmark { only, list, out } => {
            if list {
                println!("Dream Agent benchmark suite — fixed task set (Demo provider):");
                for task in dream_benchmarks::tasks() {
                    println!(
                        "  {:<16} [{}] {} — {}",
                        task.id,
                        task.method.as_str(),
                        task.name,
                        task.goal
                    );
                    println!("                   verify: {}", task.verification);
                }
                return Ok(());
            }
            let repo_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let date = dream_benchmarks::today_string();
            let run_root = data_dir.join("benchmarks").join(&date);
            let rustc_version = dream_doctor::run_capture("rustc", &["--version"])
                .unwrap_or_else(|| "unknown".into());
            println!(
                "Running the Dream Agent benchmark suite ({} task(s), Demo provider)…",
                dream_benchmarks::tasks().len()
            );
            let report = dream_benchmarks::run_suite(
                &run_root,
                &repo_root,
                "1.0.1",
                &rustc_version,
                only.as_deref(),
            )
            .await?;
            let out_path = out.unwrap_or_else(|| {
                dream_benchmarks::default_results_path(&repo_root, &report.date)
            });
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&out_path, report.to_json())?;
            for task in &report.tasks {
                println!(
                    "  [{}] {:<16} {:>6} ms, {} evidence — {}",
                    if task.success { "ok  " } else { "FAIL" },
                    task.id,
                    task.latency_ms,
                    task.evidence_count,
                    task.verification_detail
                );
                if let Some(e) = &task.error {
                    println!("         error: {}", e);
                }
            }
            println!("{}", report.summary_line());
            println!("Results written to {}", out_path.display());
            println!("Task workspaces kept under {}", run_root.display());
            if report.passed != report.total {
                std::process::exit(1);
            }
        }
        Commands::Eval { limit } => {
            let memory = MemoryStore::open(&data_dir.join("memory.db"))?;
            let rows = memory.list_evaluations(limit)?;
            if rows.is_empty() {
                println!("No runs recorded yet. Run `dream run \"<goal>\"` first.");
                return Ok(());
            }
            let total = rows.len() as f64;
            let ok = rows.iter().filter(|r| r.success).count() as f64;
            let avg_cost: f64 = rows.iter().map(|r| r.cost_usd).sum::<f64>() / total;
            let avg_lat: f64 = rows.iter().map(|r| r.latency_ms as f64).sum::<f64>() / total;
            println!("Evaluation Lab — last {} run(s)", rows.len());
            println!("  success rate: {:.0}%", ok / total * 100.0);
            println!("  avg cost: ${:.4} (estimate)", avg_cost);
            println!("  avg latency: {:.0} ms", avg_lat);
            let mut errors: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            let mut recovery: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            for r in &rows {
                if let Some(e) = &r.error_class {
                    *errors.entry(e.clone()).or_insert(0) += 1;
                }
                if let Some(rec) = &r.recovery {
                    *recovery.entry(rec.clone()).or_insert(0) += 1;
                }
            }
            if !errors.is_empty() {
                println!("  errors by class: {:?}", errors);
            }
            if !recovery.is_empty() {
                println!("  recovery outcomes: {:?}", recovery);
            }
            for r in &rows {
                println!(
                    "  [{}] {} | {} step(s) | {} evidence | ${:.4} | {} ms{}",
                    if r.success { "ok " } else { "FAIL" },
                    r.task.chars().take(60).collect::<String>(),
                    r.steps,
                    r.evidence_count,
                    r.cost_usd,
                    r.latency_ms,
                    r.recovery
                        .as_deref()
                        .map(|x| format!(" | recovered: {}", x))
                        .unwrap_or_default()
                );
            }
        }
        Commands::Sandbox { command } => {
            let (prog, args) = split_command(&command)?;
            let ws = config
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            let sandbox = dream_sandbox::Sandbox::new(dream_sandbox::SandboxConfig::new(ws));
            println!("sandbox backend: {}", sandbox.backend().name());
            for g in sandbox.backend().isolation_guarantees() {
                println!("  - {}", g);
            }
            let result = sandbox.run(&prog, &args).await?;
            print!("{}", result.stdout);
            if !result.stderr.is_empty() {
                eprint!("{}", result.stderr);
            }
            println!(
                "exit: {:?} | timed out: {} | success: {}",
                result.exit_code, result.timed_out, result.success
            );
            if !result.success {
                std::process::exit(1);
            }
        }
        Commands::Browser { action } => {
            // Tabs persist across CLI invocations via the saved
            // session (URLs + titles; pages are re-fetched).
            load_browser_session(&data_dir);
            let mut ws = config
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            // The user explicitly naming a local file on the CLI
            // confines browsing to that file's directory (the agent
            // tool path stays confined to the workspace).
            let cli_file = match &action {
                BrowserAction::Open { url } | BrowserAction::Test { url, .. } => {
                    url.strip_prefix("file://").map(|p| p.to_string())
                }
                _ => None,
            };
            if let Some(path) = cli_file {
                if let Some(parent) = std::path::Path::new(&path).parent() {
                    ws = parent.to_path_buf();
                }
            }
            let mut policy = Policy::with_mode(mode)
                .grant(Category::Browser)
                .grant(Category::FilesystemRead)
                .allow_path(ws.to_string_lossy().as_ref());
            for domain in &config.allowed_domains {
                policy = policy.allow_domain(domain);
            }
            let mut permissions = dream_permissions::PermissionEngine::new(policy);
            let ctx = ToolContext {
                workspace_root: ws,
                terminal_timeout_secs: 30,
                checkpoint_dir: Some(data_dir.join("checkpoints")),
                history_path: None,
                data_dir: Some(data_dir.clone()),
            };
            let (tool, args) = match action {
                BrowserAction::Open { url } => ("browser_open", serde_json::json!({"url": url})),
                BrowserAction::Click { selector } => {
                    ("browser_click", serde_json::json!({"selector": selector}))
                }
                BrowserAction::Type { selector, text } => (
                    "browser_type",
                    serde_json::json!({"selector": selector, "text": text}),
                ),
                BrowserAction::Shot { out } => (
                    "browser_shot",
                    serde_json::json!({"out": out.map(|p| p.display().to_string())}),
                ),
                BrowserAction::Test { url, expect } => (
                    "browser_test",
                    serde_json::json!({"url": url, "expects": expect}),
                ),
                BrowserAction::Tabs => ("browser_tabs", serde_json::json!({})),
                BrowserAction::Login {
                    url,
                    user_field,
                    pass_field,
                    user_env,
                    pass_env,
                } => (
                    "browser_login",
                    serde_json::json!({
                        "url": url,
                        "user_field": user_field,
                        "pass_field": pass_field,
                        "user_env": user_env,
                        "pass_env": pass_env,
                    }),
                ),
            };
            let r = ToolRegistry::execute(tool, &args, &ctx, &mut permissions).await;
            println!("{}", r.output);
            if !r.success {
                std::process::exit(1);
            }
        }
        Commands::Computer { action } => {
            let ws = config
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            let policy = Policy::with_mode(mode)
                .grant(Category::ComputerControl)
                .grant(Category::FilesystemRead)
                .allow_path(ws.to_string_lossy().as_ref());
            let mut permissions = dream_permissions::PermissionEngine::new(policy);
            let ctx = ToolContext {
                workspace_root: ws,
                terminal_timeout_secs: 30,
                checkpoint_dir: Some(data_dir.join("checkpoints")),
                history_path: None,
                data_dir: Some(data_dir.clone()),
            };
            match action {
                ComputerAction::Banner { action } => {
                    // The banner persists across CLI invocations in
                    // <data-dir>/computer/banner.json.
                    let banner_path = data_dir.join("computer").join("banner.json");
                    let mut computer = dream_computer::global_computer()
                        .lock()
                        .expect("computer lock");
                    if let Ok(text) = std::fs::read_to_string(&banner_path) {
                        if let Ok(banner) =
                            serde_json::from_str::<dream_computer::ControlBanner>(&text)
                        {
                            computer.banner = Some(banner);
                        }
                    }
                    match action.as_str() {
                        "show" => match &computer.banner {
                            Some(b) => println!("{}", b.line()),
                            None => println!("no control session — nothing is being controlled"),
                        },
                        "pause" => match computer.pause_control() {
                            Ok(line) => {
                                println!("{}", line);
                                save_banner(&data_dir, &computer);
                            }
                            Err(e) => {
                                println!("banner pause failed: {}", e);
                                std::process::exit(1);
                            }
                        },
                        "resume" => match computer.resume_control() {
                            Ok(line) => {
                                println!("{}", line);
                                save_banner(&data_dir, &computer);
                            }
                            Err(e) => {
                                println!("banner resume failed: {}", e);
                                std::process::exit(1);
                            }
                        },
                        other => {
                            println!(
                                "banner action must be show, pause or resume, not '{}'",
                                other
                            );
                            std::process::exit(1);
                        }
                    }
                }
                _ => {
                    let (tool, args) = match action {
                        ComputerAction::List => ("computer_list_windows", serde_json::json!({})),
                        ComputerAction::Focus { window } => {
                            ("computer_focus", serde_json::json!({"window": window}))
                        }
                        ComputerAction::Launch { app } => {
                            ("computer_launch", serde_json::json!({"app": app}))
                        }
                        ComputerAction::Shot { out } => (
                            "computer_shot",
                            serde_json::json!({"out": out.map(|p| p.display().to_string())}),
                        ),
                        ComputerAction::Clipboard { action, text } => (
                            "computer_clipboard",
                            serde_json::json!({"action": action, "text": text}),
                        ),
                        ComputerAction::Banner { .. } => unreachable!(),
                    };
                    let r = ToolRegistry::execute(tool, &args, &ctx, &mut permissions).await;
                    println!("{}", r.output);
                    // Persist the "Dream is controlling X" banner so a
                    // later `dream computer banner` can show/pause it.
                    if matches!(tool, "computer_launch" | "computer_focus") && r.success {
                        let computer = dream_computer::global_computer()
                            .lock()
                            .expect("computer lock");
                        save_banner(&data_dir, &computer);
                    }
                    if !r.success {
                        std::process::exit(1);
                    }
                }
            }
        }
        Commands::VerifyPage { file, expect } => {
            let ws = config
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            let policy = Policy::with_mode(mode)
                .grant(Category::Browser)
                .grant(Category::FilesystemRead)
                .allow_path(ws.to_string_lossy().as_ref());
            let mut permissions = dream_permissions::PermissionEngine::new(policy);
            let ctx = ToolContext {
                workspace_root: ws,
                terminal_timeout_secs: 30,
                checkpoint_dir: Some(data_dir.join("checkpoints")),
                history_path: None,
                data_dir: Some(data_dir.clone()),
            };
            let expects = if expect.is_empty() {
                vec!["h1".to_string()]
            } else {
                expect
            };
            let r = ToolRegistry::execute(
                "verify_page",
                &serde_json::json!({"path": file, "expects": expects}),
                &ctx,
                &mut permissions,
            )
            .await;
            println!("{}", r.output);
            if !r.success {
                std::process::exit(1);
            }
        }
        Commands::Test { action } => {
            let mut policy = Policy::with_mode(Mode::Autonomous)
                .grant(Category::Terminal)
                .grant(Category::FilesystemWrite)
                .grant(Category::FilesystemRead)
                .grant(Category::Git)
                .grant(Category::GitWrite);
            for cmd in ["cargo", "npm", "node", "python3", "pytest"] {
                policy = policy.allow_command(cmd);
            }
            let mut permissions = dream_permissions::PermissionEngine::new(policy);
            match action {
                TestAction::Run { workspace } => {
                    let ws = workspace
                        .or_else(|| config.workspace_root.clone())
                        .unwrap_or_else(|| std::env::current_dir().unwrap());
                    let ctx = ToolContext {
                        workspace_root: ws,
                        terminal_timeout_secs: 180,
                        checkpoint_dir: Some(data_dir.join("checkpoints")),
                        history_path: Some(data_dir.join("terminal-history.jsonl")),
                        data_dir: Some(data_dir.clone()),
                    };
                    let r = ToolRegistry::execute(
                        "test_run",
                        &serde_json::json!({}),
                        &ctx,
                        &mut permissions,
                    )
                    .await;
                    println!("{}", r.output);
                    if !r.success {
                        std::process::exit(1);
                    }
                }
                TestAction::Generate {
                    file,
                    function,
                    workspace,
                } => {
                    let ws = workspace
                        .or_else(|| config.workspace_root.clone())
                        .unwrap_or_else(|| std::env::current_dir().unwrap());
                    let ctx = ToolContext {
                        workspace_root: ws,
                        terminal_timeout_secs: 30,
                        checkpoint_dir: Some(data_dir.join("checkpoints")),
                        history_path: None,
                        data_dir: Some(data_dir.clone()),
                    };
                    let r = ToolRegistry::execute(
                        "test_generate",
                        &serde_json::json!({"file": file, "function": function}),
                        &ctx,
                        &mut permissions,
                    )
                    .await;
                    println!("{}", r.output);
                    if !r.success {
                        std::process::exit(1);
                    }
                }
                TestAction::Regression {
                    baseline,
                    workspace,
                } => {
                    let ws = workspace
                        .or_else(|| config.workspace_root.clone())
                        .unwrap_or_else(|| std::env::current_dir().unwrap());
                    let ctx = ToolContext {
                        workspace_root: ws,
                        terminal_timeout_secs: 180,
                        checkpoint_dir: Some(data_dir.join("checkpoints")),
                        history_path: Some(data_dir.join("terminal-history.jsonl")),
                        data_dir: Some(data_dir.clone()),
                    };
                    let baseline_json: serde_json::Value =
                        serde_json::from_str(&baseline).context("baseline must be valid JSON")?;
                    let r = ToolRegistry::execute(
                        "test_regression",
                        &serde_json::json!({"baseline": baseline_json}),
                        &ctx,
                        &mut permissions,
                    )
                    .await;
                    println!("{}", r.output);
                    if !r.success {
                        std::process::exit(1);
                    }
                }
            }
        }
    }
    Ok(())
}

/// Split a trailing command (`dream mcp list python3 server.py`)
/// into program + args. No shell is involved.
fn split_command(command: &[String]) -> Result<(String, Vec<String>)> {
    let Some((first, rest)) = command.split_first() else {
        return Err(anyhow::anyhow!("no command given"));
    };
    Ok((first.clone(), rest.to_vec()))
}

/// Load the persisted browser session (tab URLs + titles) into
/// the process-wide session, re-fetching the current tab. Failures
/// are ignored: a stale session never blocks a new command.
fn load_browser_session(data_dir: &Path) {
    let path = data_dir.join("browser").join("session.json");
    if !path.exists() {
        return;
    }
    let Ok(mut session) = dream_browser::BrowserSession::load(&path, data_dir.join("downloads"))
    else {
        return;
    };
    let _ = session.refresh_current();
    let mut global = dream_browser::global_session()
        .lock()
        .expect("browser session lock");
    *global = session;
}

/// Persist the "Dream is controlling X" banner (if any) so a later
/// `dream computer banner` invocation can show, pause or resume it.
fn save_banner(data_dir: &Path, computer: &dream_computer::Computer) {
    let Some(banner) = &computer.banner else {
        return;
    };
    let dir = data_dir.join("computer");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(text) = serde_json::to_string_pretty(banner) {
        let _ = std::fs::write(dir.join("banner.json"), text);
    }
}

/// Load stored Lab proposals from the data dir (empty vec when none).
/// Execute one schedule immediately (CLI + daemon share this):
/// a workflow via the Phase 6 runner, or a goal via the agent
/// runtime (Demo provider unless a key is configured). Updates
/// the schedule's last-run status and next run time. Returns a
/// short status string ("ok" or "failed: …").
async fn run_schedule_now(
    name: &str,
    data_dir: &Path,
    config: &Config,
    mode: Mode,
) -> Result<String> {
    let mut store = dream_cron::ScheduleStore::open(data_dir)?;
    let schedule = store
        .get(name)
        .ok_or_else(|| anyhow::anyhow!("no schedule named '{}'", name))?
        .clone();
    let ws = if schedule.workspace.is_empty() {
        config
            .workspace_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    } else {
        PathBuf::from(&schedule.workspace)
    };
    let mode = Mode::parse(&schedule.mode).unwrap_or(mode);
    let status = match schedule.kind {
        dream_cron::ScheduleKind::Workflow => {
            let wf = dream_workflows::Workflow::load(Path::new(&schedule.target))?;
            let runner = dream_workflows::WorkflowRunner::new(ws, data_dir.to_path_buf(), mode);
            let report = runner.run(&wf).await?;
            if report.success {
                "ok".to_string()
            } else {
                format!(
                    "failed: {} step(s) failed",
                    report.steps.iter().filter(|s| !s.success).count()
                )
            }
        }
        dream_cron::ScheduleKind::Goal => {
            let mut runtime = build_runtime(
                mode,
                ws,
                data_dir.to_path_buf(),
                config,
                build_providers(None),
                false,
            )?;
            let report = runtime.run(&schedule.target).await?;
            if report.status == dream_runtime::RunStatus::Completed {
                "ok".to_string()
            } else {
                format!("failed: status={:?}", report.status)
            }
        }
    };
    let now = dream_cron::now_unix();
    if let Some(s) = store.get_mut(name) {
        s.mark_run(now, &status);
    }
    store.save()?;
    Ok(status)
}

fn load_proposals(data_dir: &Path) -> Result<Vec<ImprovementProposal>> {
    let path = data_dir.join("lab").join("proposals.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(serde_json::from_str(&text).unwrap_or_default()),
        Err(_) => Ok(Vec::new()),
    }
}

fn save_proposals(data_dir: &Path, proposals: &[ImprovementProposal]) -> Result<()> {
    let dir = data_dir.join("lab");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("proposals.json"),
        serde_json::to_string_pretty(proposals)?,
    )?;
    Ok(())
}

/// Project name for continuity: `name:` from `dream-agent.yaml`
/// when present, else the workspace directory name, else "default".
fn project_name_for(ws: &Path) -> String {
    if let Ok(text) = std::fs::read_to_string(ws.join("dream-agent.yaml")) {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("name:") {
                let name = rest.trim().trim_matches('"').trim_matches('\'').to_string();
                if !name.is_empty() {
                    return name;
                }
            }
        }
    }
    ws.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "default".to_string())
}

/// Project continuity (Phase 3): register the workspace as a
/// project in memory so `dream resume <project>` can restore it
/// later, and record the goal as an open task (deduped). Failures
/// here must never fail the run itself.
fn register_project(data_dir: &Path, ws: &Path, goal: &str) {
    let name = project_name_for(ws);
    let Ok(memory) = MemoryStore::open(&data_dir.join("memory.db")) else {
        return;
    };
    let _ = memory.create_project(&name, &ws.to_string_lossy(), goal);
    if let Ok(tasks) = memory.list_project_tasks(&name) {
        if !tasks.iter().any(|t| t.status == "open" && t.title == goal) {
            let _ = memory.add_project_task(&name, goal);
        }
    }
}

/// Read a project's `dream-agent.yaml` (small subset: top-level
/// `name:`, `mode:`, `instructions:` — single line or `|` block —
/// and `allowed_tools:` list items). Returns a one-line summary.
fn load_project_config(project_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(project_dir.join("dream-agent.yaml")).ok()?;
    let mut summary: Vec<String> = Vec::new();
    let mut in_instructions = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("instructions:") {
            let rest = rest.trim().to_string();
            if rest == "|" {
                in_instructions = true;
            } else if !rest.is_empty() {
                summary.push(format!("instructions: {}", rest));
            }
            continue;
        }
        if in_instructions {
            if line.starts_with(' ') || line.starts_with('\t') {
                summary.push(format!("instructions: {}", line.trim()));
                in_instructions = false;
            } else {
                in_instructions = false;
            }
        }
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim();
            let value = value.trim();
            if matches!(key, "name" | "mode") && !value.is_empty() {
                summary.push(format!("{}: {}", key, value));
            }
        }
    }
    if summary.is_empty() {
        None
    } else {
        Some(summary.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_interactive_approver_denies_immediately() {
        let approver = StdinApprover::new(true);
        let start = std::time::Instant::now();
        assert!(!approver.approve(Category::Terminal, "test:echo hi"));
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "non-interactive approver blocked for {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn approval_timeout_parsing() {
        assert_eq!(
            StdinApprover::timeout_from(Some("60".to_string())),
            std::time::Duration::from_secs(60)
        );
        // Unparseable or non-positive values fall back to the default, never panic.
        assert_eq!(
            StdinApprover::timeout_from(Some("not-a-number".to_string())),
            std::time::Duration::from_secs(DEFAULT_APPROVAL_TIMEOUT_SECS)
        );
        assert_eq!(
            StdinApprover::timeout_from(Some("0".to_string())),
            std::time::Duration::from_secs(DEFAULT_APPROVAL_TIMEOUT_SECS)
        );
        assert_eq!(
            StdinApprover::timeout_from(None),
            std::time::Duration::from_secs(DEFAULT_APPROVAL_TIMEOUT_SECS)
        );
    }

    #[test]
    fn closed_stdin_approver_does_not_block() {
        // Bound the wait even if this test binary's stdin happens to be
        // a terminal (e.g. `cargo test` run interactively): with a 1s
        // timeout the prompt gives up instead of hanging.
        std::env::set_var("DREAM_APPROVAL_TIMEOUT_SECS", "1");
        let approver = StdinApprover::new(false);
        let start = std::time::Instant::now();
        let approved = approver.approve(Category::Terminal, "test:echo hi");
        std::env::remove_var("DREAM_APPROVAL_TIMEOUT_SECS");
        assert!(!approved);
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "approver blocked for {:?}",
            start.elapsed()
        );
    }
}
