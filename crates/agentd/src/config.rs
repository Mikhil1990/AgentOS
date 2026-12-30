//! The settings file, `~/.config/agentos/config.yaml`. No model is named in the code.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The llama-server program and the folders of its libraries.
    pub server: String,
    #[serde(default)]
    pub library_folders: Vec<String>,
    pub model: String,
    #[serde(default)]
    pub adapter: Option<String>,
    /// JSON for `--chat-template-kwargs`.
    #[serde(default)]
    pub template_options: Option<String>,
    /// More llama-server arguments.
    #[serde(default)]
    pub server_args: Vec<String>,
    #[serde(default = "port")]
    pub port: u16,
    /// Unload the model after this many minutes without a request. 0 = never.
    #[serde(default = "idle")]
    pub unload_after_minutes: u64,
    /// Free memory the model needs before it is loaded, in MiB: graphics card and main memory.
    /// Without a number that memory is not checked.
    #[serde(default)]
    pub needs_gpu_mib: Option<u64>,
    #[serde(default)]
    pub needs_ram_mib: Option<u64>,
    /// The longest a request may work, in seconds, without the wait and the loading.
    #[serde(default = "seconds")]
    pub max_seconds: u64,
    /// The folders the assistant may read from the start. The user adds and removes others in the windows (D90).
    pub folders: Vec<String>,
    /// The folders where files may be changed, each inside one of `folders`, from the start.
    #[serde(default)]
    pub change_folders: Vec<String>,
    /// The folder that `scripts/build-converters.sh` made. Default: `converters` in our data folder.
    #[serde(default)]
    pub converters: Option<String>,
    /// More file names to refuse (parts of a name).
    #[serde(default)]
    pub secret_names: Vec<String>,
    /// Folders a search does not go into.
    #[serde(default)]
    pub skip_folders: Vec<String>,
    /// The agent-browser program. None = no browser actions.
    #[serde(default)]
    pub browser: Option<String>,
    /// How Firefox is started; `{profile}` is the folder of our own profile.
    #[serde(default = "firefox")]
    pub firefox: Vec<String>,
    /// The search page of `web.find`; the words are put behind it. Its results must look like those of DuckDuckGo.
    #[serde(default = "search")]
    pub search: String,
    /// The container image of SearXNG. With it `web.find` asks that instead of the search page.
    #[serde(default)]
    pub searxng: Option<String>,
    #[serde(default = "searxng_port")]
    pub searxng_port: u16,
    /// Opens an address, which is put behind it, in the user's own browser.
    #[serde(default = "own_browser")]
    pub own_browser: Vec<String>,
    /// Email and calendar use only IPv4: where IPv6 is announced but dead, they wait for each address.
    #[serde(default)]
    pub ipv4_only: bool,
    /// The Himalaya program (email) and its settings file. None = no email actions.
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_settings: Option<String>,
    /// Everything is recorded (D63), mail text too. Email stays off until the user agrees here.
    #[serde(default)]
    pub record_mail: bool,
    /// The Calendula program (calendar) and its settings file. None = no calendar actions.
    #[serde(default)]
    pub calendar: Option<String>,
    #[serde(default)]
    pub calendar_settings: Option<String>,
    /// The `claude` program (Claude Code), signed in by the user. With it the window offers "Ask Claude" (D85).
    #[serde(default)]
    pub claude: Option<String>,
    /// None = the usual model of that program.
    #[serde(default)]
    pub claude_model: Option<String>,
    /// The local model may read what Claude did in AgentOS and in Claude Code.
    #[serde(default)]
    pub claude_logs: bool,
    #[serde(default = "steps")]
    pub max_steps: u32,
    /// The same two limits for a request that Claude does: a new workflow, as an application form, is longer.
    #[serde(default = "claude_steps")]
    pub claude_steps: u32,
    #[serde(default = "claude_seconds")]
    pub claude_seconds: u64,
    /// Above this prompt size, old results are taken out of the prompt (not out of the record).
    #[serde(default = "clear")]
    pub clear_above_tokens: i64,
}

fn port() -> u16 {
    8090
}
fn idle() -> u64 {
    15
}
// A form of 5 pages took the local model 37 steps and 6 minutes.
fn seconds() -> u64 {
    900
}
/// The Flatpak, which may see nothing of ours but the profile. It ends when the service does.
fn firefox() -> Vec<String> {
    ["flatpak", "run", "--die-with-parent", "--filesystem={profile}", "org.mozilla.firefox"].map(String::from).to_vec()
}
fn searxng_port() -> u16 {
    18889
}
fn search() -> String {
    "https://duckduckgo.com/?q=".into()
}
/// Not started by us directly: a browser that it starts must not end when the service does.
fn own_browser() -> Vec<String> {
    ["systemd-run", "--user", "--collect", "--quiet", "-p", "KillMode=process", "xdg-open"].map(String::from).to_vec()
}
fn steps() -> u32 {
    50
}
fn claude_steps() -> u32 {
    40
}
fn claude_seconds() -> u64 {
    900
}
fn clear() -> i64 {
    12000
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()))
}

/// `$VAR` if it is set and absolute, else a folder in the home folder.
pub fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var(var).ok().map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(fallback)).join("agentos")
}

pub fn tilde(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(r) => home().join(r),
        None => PathBuf::from(p),
    }
}

/// The settings and their text (the text goes into the record).
pub fn load(path: &Path) -> Result<(Config, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let c: Config = serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((c, text))
}
