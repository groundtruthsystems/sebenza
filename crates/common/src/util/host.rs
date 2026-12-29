//! The name of the machine this process runs on.

use std::process::Command;

/// The machine's hostname, or an empty string when it cannot be read.
pub fn machine_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(hostname_command)
        .map(|name| name.trim().to_string())
        .unwrap_or_default()
}

/// macOS has no `/etc/hostname`.
fn hostname_command() -> Option<String> {
    let output = Command::new("hostname").output().ok()?;
    String::from_utf8(output.stdout).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_has_a_one_line_name() {
        let name = machine_name();
        assert!(!name.is_empty());
        assert_eq!(name.lines().count(), 1);
    }
    #[test]
    fn the_hostname_command_gives_a_one_line_name() {
        let name = hostname_command().expect("the hostname command runs");
        assert!(!name.trim().is_empty());
        assert_eq!(name.lines().count(), 1);
    }
}
