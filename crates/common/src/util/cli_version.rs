//! Reading and comparing the versions that agent CLIs report.

/// A `major.minor.patch` version.
pub type Version = (u64, u64, u64);

/// The oldest OpenCode whose shared service Sebenza can use.
pub const MIN_OPENCODE_VERSION: Version = (2, 7, 0);

/// Best-effort `<path> --version`: its first non-empty line, capped.
///
/// Any `agy` command can replace the installed binary with a newer one, so the
/// updater is switched off. It honours only the exact value `true`.
pub fn tool_version(path: &str) -> Option<String> {
    let mut command = std::process::Command::new(path);
    command.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
    reported_version(command)
}

/// The first non-empty line `command --version` prints, capped.
pub(crate) fn reported_version(mut command: std::process::Command) -> Option<String> {
    let out = command.arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(60).collect())
}

/// `2.1.358 (Claude Code)` as numbers.
pub fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.split_whitespace().next()?.split('.');
    let version = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

/// OpenCode's own output as numbers: `opencode v2.7.0`, or `1.18.18` before 2.x.
pub fn parse_opencode_version(reported: &str) -> Option<Version> {
    let number = reported.trim();
    parse_version(number.strip_prefix("opencode v").unwrap_or(number))
}

/// Why this OpenCode cannot be used, or `None` when it can. `reported` is what
/// `opencode --version` printed, or `None` when it could not be read.
pub fn opencode_version_problem(reported: Option<&str>) -> Option<String> {
    let (major, minor, patch) = MIN_OPENCODE_VERSION;
    let needed = format!("Sebenza needs OpenCode {major}.{minor}.{patch} or later");
    match reported.and_then(parse_opencode_version) {
        Some(version) if version >= MIN_OPENCODE_VERSION => None,
        Some((a, b, c)) => Some(format!("{needed}; found {a}.{b}.{c}")),
        None => Some(format!("{needed}; its version could not be read")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(body: &str) -> (std::path::PathBuf, String) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "sebenza-version-{}",
            crate::util::id::random_ulid()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tool");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let shown = path.to_string_lossy().to_string();
        (dir, shown)
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(parse_version("2.1.358 (Claude Code)"), Some((2, 1, 358)));
        assert!(parse_version("2.10.0") > parse_version("2.9.9"));
        for bad in ["", "claude", "2.1", "2.1.x", "2.1.3.4"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn opencode_versions_are_read_in_both_printed_formats() {
        assert_eq!(parse_opencode_version("opencode v2.7.0"), Some((2, 7, 0)));
        assert_eq!(parse_opencode_version("1.18.18"), Some((1, 18, 18)));
        for bad in [
            "",
            "opencode",
            "opencode v2.7",
            "2.7.0-beta.1",
            "error 2.7.0",
        ] {
            assert_eq!(parse_opencode_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_opencode_2_7_0_and_later_is_usable() {
        for good in ["opencode v2.7.0", "opencode v2.7.1", "opencode v3.0.0"] {
            assert_eq!(opencode_version_problem(Some(good)), None, "{good}");
        }
        let old = opencode_version_problem(Some("1.18.18")).unwrap();
        assert!(old.contains("2.7.0") && old.contains("1.18.18"), "{old}");
        assert!(opencode_version_problem(Some("opencode v2.6.9")).is_some());
        for unreadable in [None, Some("garbage")] {
            let problem = opencode_version_problem(unreadable).unwrap();
            assert!(problem.contains("2.7.0"), "{problem}");
            assert!(!problem.contains("garbage"), "{problem}");
        }
    }

    #[test]
    fn a_tool_reports_its_first_non_empty_line() {
        let (dir, tool) = script("printf '\\n  1.6.7  \\nmore\\n'");
        assert_eq!(tool_version(&tool).as_deref(), Some("1.6.7"));
        let _ = std::fs::remove_dir_all(dir);

        let (dir, tool) = script("echo 1.0.0; exit 3");
        assert_eq!(tool_version(&tool), None);
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(tool_version("/no/such/tool"), None);
    }

    #[test]
    fn asking_for_a_version_never_lets_agy_update_itself() {
        let (dir, tool) = script("echo \"$AGY_CLI_DISABLE_AUTO_UPDATE\"");
        assert_eq!(tool_version(&tool).as_deref(), Some("true"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
