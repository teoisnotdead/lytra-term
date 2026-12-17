use std::path::{Path, PathBuf};

/// A program to run in a session, with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub program: String,
    pub args: Vec<String>,
}

impl ShellCommand {
    /// Human-friendly name, e.g. `C:\...\pwsh.exe` -> `PowerShell`.
    pub fn display_name(&self) -> String {
        // Both separators, whatever the OS: a config written on Windows
        // still names its shell correctly elsewhere.
        let file = self.program.rsplit(['/', '\\']).next().unwrap_or(&self.program);
        let stem = Path::new(file)
            .file_stem()
            .map_or_else(|| file.to_owned(), |s| s.to_string_lossy().into_owned());
        match stem.to_ascii_lowercase().as_str() {
            "pwsh" | "powershell" => "PowerShell".into(),
            "cmd" => "Command Prompt".into(),
            "bash" => "Bash".into(),
            "zsh" => "Zsh".into(),
            "fish" => "Fish".into(),
            "wsl" => "WSL".into(),
            _ => stem,
        }
    }
}

/// Shell to launch when the config does not name one.
///
/// On Windows: PowerShell 7 (`pwsh.exe`) if installed, otherwise Windows
/// PowerShell, both without the startup banner. On Unix: `$SHELL`, or
/// `None` to let the PTY layer use the login shell.
pub fn default_shell() -> Option<ShellCommand> {
    if cfg!(windows) {
        let program = find_in_path("pwsh.exe")
            .map_or_else(|| "powershell.exe".to_owned(), |p| p.to_string_lossy().into_owned());
        Some(ShellCommand { program, args: vec!["-NoLogo".into()] })
    } else {
        std::env::var("SHELL").ok().map(|program| ShellCommand { program, args: Vec::new() })
    }
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(program)).find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(program: &str) -> ShellCommand {
        ShellCommand { program: program.into(), args: Vec::new() }
    }

    #[test]
    fn display_names() {
        assert_eq!(cmd(r"C:\Program Files\PowerShell\7\pwsh.exe").display_name(), "PowerShell");
        assert_eq!(cmd("powershell.exe").display_name(), "PowerShell");
        assert_eq!(cmd("/bin/zsh").display_name(), "Zsh");
        assert_eq!(cmd("/usr/bin/nu").display_name(), "nu");
    }
}
