use std::path::{Path, PathBuf};

/// A program to run in a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Environment variables added to the ones it inherits.
    pub env: Vec<(String, String)>,
}

/// How a shell reads a command line: what paths look like and how they are
/// quoted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Syntax {
    #[default]
    PowerShell,
    /// Bash, Zsh and the like. On Windows too their paths go with `/`: `\\`
    /// is not a separator for them.
    Posix,
}

impl ShellCommand {
    pub fn new(program: impl Into<String>, args: Vec<String>) -> Self {
        Self { program: program.into(), args, env: Vec::new() }
    }

    /// Whether both run the same program. One may name it by its path and the
    /// other only by its name.
    pub fn same_program(&self, other: &Self) -> bool {
        let normal = |program: &str| {
            let program = program.replace('\\', "/").to_ascii_lowercase();
            program.strip_suffix(".exe").map(str::to_owned).unwrap_or(program)
        };
        let (a, b) = (normal(&self.program), normal(&other.program));
        let file = |program: &str| program.rsplit('/').next().map(str::to_owned);
        a == b || (!(a.contains('/') && b.contains('/')) && file(&a) == file(&b))
    }

    pub fn syntax(&self) -> Syntax {
        match self.display_name().as_str() {
            "Bash" | "Zsh" | "Fish" | "sh" | "dash" | "ksh" => Syntax::Posix,
            _ => Syntax::PowerShell,
        }
    }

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
        Some(ShellCommand::new(program, vec!["-NoLogo".into()]))
    } else {
        std::env::var("SHELL").ok().map(|program| ShellCommand::new(program, Vec::new()))
    }
}

/// A shell to pick from in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledShell {
    /// Tells apart what `display_name` does not: "PowerShell 7".
    pub name: String,
    pub command: ShellCommand,
}

/// The shells found on this system.
#[cfg(windows)]
pub fn installed_shells() -> Vec<InstalledShell> {
    let shell = |name: &str, program: String, args: &[&str]| InstalledShell {
        name: name.into(),
        command: ShellCommand::new(program, args.iter().map(|&arg| arg.into()).collect()),
    };
    let mut shells = Vec::new();
    // By name, not path: updates of PowerShell 7 may move it.
    for (name, program, args) in [
        ("PowerShell 7", "pwsh.exe", &["-NoLogo"][..]),
        ("Windows PowerShell", "powershell.exe", &["-NoLogo"]),
        ("Command Prompt", "cmd.exe", &[]),
    ] {
        if find_in_path(program).is_some() {
            shells.push(shell(name, program.to_owned(), args));
        }
    }
    if let Some(bash) = git_bash() {
        shells.push(shell("Git Bash", bash.to_string_lossy().into_owned(), &[]));
    }
    shells
}

/// Git for Windows' Bash: next to the `git` in the PATH, or where its
/// installer puts it.
#[cfg(windows)]
fn git_bash() -> Option<PathBuf> {
    let beside_git = find_in_path("git.exe").and_then(|git| Some(git.parent()?.parent()?.into()));
    let folder = |var: &str, rest: &str| Some(PathBuf::from(std::env::var_os(var)?).join(rest));
    [beside_git, folder("ProgramFiles", "Git"), folder("LOCALAPPDATA", r"Programs\Git")]
        .into_iter()
        .flatten()
        .map(|git: PathBuf| git.join("bin").join("bash.exe"))
        .find(|bash| bash.is_file())
}

/// The shells found on this system.
#[cfg(not(windows))]
pub fn installed_shells() -> Vec<InstalledShell> {
    let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    shells_in(&listed, |program| Path::new(program).is_file())
}

/// The shells for people in the text of `/etc/shells`, each one once.
#[cfg(any(test, not(windows)))]
fn shells_in(listed: &str, exists: impl Fn(&str) -> bool) -> Vec<InstalledShell> {
    let mut shells: Vec<InstalledShell> = Vec::new();
    for program in listed.lines().map(str::trim).filter(|line| line.starts_with('/')) {
        let command = ShellCommand::new(program, Vec::new());
        let name = command.display_name();
        let for_scripts = matches!(
            name.as_str(),
            "sh" | "dash"
                | "rbash"
                | "rzsh"
                | "git-shell"
                | "nologin"
                | "false"
                | "tmux"
                | "screen"
        );
        if !for_scripts && !shells.iter().any(|shell| shell.name == name) && exists(program) {
            shells.push(InstalledShell { name, command });
        }
    }
    shells
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(program)).find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(program: &str) -> ShellCommand {
        ShellCommand::new(program, Vec::new())
    }

    #[test]
    fn syntax_follows_the_shell() {
        assert_eq!(cmd(r"C:\Program Files\Git\bin\bash.exe").syntax(), Syntax::Posix);
        assert_eq!(cmd("/bin/zsh").syntax(), Syntax::Posix);
        assert_eq!(cmd("pwsh").syntax(), Syntax::PowerShell);
    }

    #[test]
    fn the_same_program_by_name_or_path() {
        let pwsh = cmd(r"C:\Program Files\PowerShell\7\pwsh.exe");
        assert!(pwsh.same_program(&cmd("pwsh")));
        assert!(!pwsh.same_program(&cmd("powershell.exe")));
        let bash = cmd(r"C:\Program Files\Git\bin\bash.exe");
        assert!(bash.same_program(&cmd("c:/program files/git/bin/bash.exe")));
        assert!(!bash.same_program(&cmd(r"C:\msys64\usr\bin\bash.exe")));
    }

    #[test]
    fn shells_listed_by_the_system() {
        let listed = "# comment\n/bin/sh\n/bin/bash\n/usr/bin/bash\n/usr/bin/zsh\n/bin/fish\n";
        let shells = shells_in(listed, |program| program != "/bin/fish");
        let programs: Vec<&str> = shells.iter().map(|s| s.command.program.as_str()).collect();
        assert_eq!(programs, ["/bin/bash", "/usr/bin/zsh"]);
    }

    #[test]
    fn display_names() {
        assert_eq!(cmd(r"C:\Program Files\PowerShell\7\pwsh.exe").display_name(), "PowerShell");
        assert_eq!(cmd("powershell.exe").display_name(), "PowerShell");
        assert_eq!(cmd("/bin/zsh").display_name(), "Zsh");
        assert_eq!(cmd("/usr/bin/nu").display_name(), "nu");
    }
}
