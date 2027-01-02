//! Claude Code, Anthropic's program: what OpenAlgo knows of it, what it is
//! started with (`launch`), and its stream (`stream`, `words`).

mod launch;
mod stream;
mod words;

use super::managed::Managed;
use super::sign_in::{self, Asks};
use super::spec::{Spec, Version};

pub static SPEC: Spec = Spec {
    kind: "claude_code",
    title: "Claude Code",
    names: &["claude"],
    folders_unix: &["~/.local/bin"],
    folders_windows: &["%APPDATA%/npm", "~/.local/bin"],
    version: |text| Version::read(text.trim().strip_suffix("(Claude Code)")?),
    oldest: Version(2, 1, 299),
    home_env: Some("CLAUDE_CONFIG_DIR"),
    // A key or another account's address would bill the trader in another way
    // than the sign-in the page shows; the rest tells a program that it was
    // started from inside Claude Code.
    keeps_out: &[
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
    ],
    switches: &[
        ("DISABLE_AUTOUPDATER", "1"),
        ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
        ("CLAUDE_CODE_DISABLE_CRON", "1"),
        // An `@path` in a question would be read into it.
        ("CLAUDE_CODE_DISABLE_FILE_MENTIONS", "1"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
        ("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL", "1"),
        // OpenAlgo's tools are listed whole; there is no tool to look for
        // one.
        ("ENABLE_TOOL_SEARCH", "false"),
        // Milliseconds for one tool call. Its own limit is shorter than a
        // slow answer of a broker.
        ("MCP_TOOL_TIMEOUT", "540000"),
    ],
    markers: &["CLAUDE.md", "CLAUDE.local.md", ".claude", ".mcp.json"],
    own_folders: &[".claude"],
    speaks: &launch::Claude,
    sign_in: "auth login",
    sign_out: "auth logout",
    asks: Asks {
        args: &["auth", "status", "--json"],
        read: sign_in::of_claude,
    },
    managed: Managed {
        files: MANAGED,
        policies: &[("ClaudeCode", "Settings")],
    },
    install: "npm install -g @anthropic-ai/claude-code",
    about: "https://claude.com/claude-code",
};

/// Where its documentation tells administrators to put its settings.
#[cfg(target_os = "macos")]
const MANAGED: &[&str] = &[
    "Library/Application Support/ClaudeCode/managed-settings.json",
    "Library/Application Support/ClaudeCode/managed-settings.d",
    "Library/Application Support/ClaudeCode/managed-mcp.json",
    "Library/Managed Preferences/com.anthropic.claudecode.plist",
    "Library/Managed Preferences/*/com.anthropic.claudecode.plist",
];
#[cfg(windows)]
const MANAGED: &[&str] = &[
    "Program Files/ClaudeCode/managed-settings.json",
    "Program Files/ClaudeCode/managed-settings.d",
    "Program Files/ClaudeCode/managed-mcp.json",
];
#[cfg(not(any(target_os = "macos", windows)))]
const MANAGED: &[&str] = &[
    "etc/claude-code/managed-settings.json",
    "etc/claude-code/managed-settings.d",
    "etc/claude-code/managed-mcp.json",
];

#[cfg(test)]
mod tests;
