//! Claude Code, Anthropic's program.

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
    ],
    markers: &["CLAUDE.md", "CLAUDE.local.md", ".claude", ".mcp.json"],
    own_folders: &[".claude"],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_version_is_read_and_another_programs_is_not() {
        assert_eq!((SPEC.version)("2.1.299 (Claude Code)\n"), Some(SPEC.oldest));
        for other in ["2.1.299", "2.1.299 (Claude Codex)", "", "(Claude Code)"] {
            assert_eq!((SPEC.version)(other), None, "{other}");
        }
    }
}
