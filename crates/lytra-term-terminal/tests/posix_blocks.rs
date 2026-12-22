//! End-to-end check of the Bash and Zsh integrations through the real
//! pseudo-terminal. Starts real shells, so it is ignored by default:
//! `cargo test -p lytra-term-terminal --test posix_blocks -- --ignored bash`
//! (Git Bash on Windows), and the same with `zsh` (`LYTRA_TERM_TEST_ZSH` says
//! where it is if it is not in the PATH).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lytra_term_config::Theme;
use lytra_term_core::{BlockStatus, CellSize, GridSize, ScreenSnapshot, SessionId};
use lytra_term_terminal::{Session, SessionEvent, SessionObserver, ShellCommand, SpawnOptions};

/// Wide: the path of the temporary folder is long on a Mac.
const GRID: GridSize = GridSize { cols: 180, rows: 30 };

const CELL: CellSize = CellSize { width: 8.0, height: 16.0 };

#[derive(Debug)]
struct Ignore;

impl SessionObserver for Ignore {
    fn on_event(&self, _: SessionId, _: SessionEvent) {}
}

struct Shell {
    session: Session,
    grid: GridSize,
    snapshot: ScreenSnapshot,
}

impl Shell {
    fn bash(id: u64, folder: PathBuf) -> Self {
        let program = if cfg!(windows) { r"C:\Program Files\Git\bin\bash.exe" } else { "bash" };
        Self::start(id, ShellCommand::new(program, Vec::new()).with_integration(), folder)
    }

    /// With `zshrc` as the user's file.
    fn zsh(id: u64, folder: PathBuf, zshrc: &str) -> Self {
        let program = std::env::var("LYTRA_TERM_TEST_ZSH").unwrap_or("zsh".into());
        let mut shell = ShellCommand::new(program, Vec::new()).with_integration();
        let user = temp_folder(&format!("zdotdir-{id}"));
        std::fs::write(user.join(".zshrc"), zshrc).expect("file");
        // Ubuntu's own zshrc sets up completion, which stops to ask about the
        // folders anyone can write to in GitHub's machines.
        std::fs::write(user.join(".zshenv"), "skip_global_compinit=1\n").expect("file");
        let user = user.to_str().expect("UTF-8 path").replace('\\', "/");
        shell.env.push(("LYTRA_TERM_ZDOTDIR".into(), user));
        Self::start(id, shell, folder)
    }

    fn start(id: u64, shell: ShellCommand, folder: PathBuf) -> Self {
        let options = SpawnOptions {
            shell: Some(shell),
            working_directory: Some(folder),
            scrollback_lines: 100,
        };
        let session = Session::spawn(SessionId(id), &options, GRID, CELL, Arc::new(Ignore));
        let mut shell =
            Self { session: session.expect("spawn"), grid: GRID, snapshot: Default::default() };
        shell.wait(|shell| shell.waits_with(1));
        shell
    }

    fn resize(&mut self, cols: u16) {
        self.grid = GridSize { cols, ..GRID };
        self.session.resize(self.grid, CELL);
    }

    fn rows(&self) -> Vec<String> {
        let rows = self.snapshot.cells().chunks(usize::from(self.grid.cols));
        rows.map(|row| row.iter().map(|c| c.ch).collect::<String>().trim_end().to_owned()).collect()
    }

    /// `blocks` blocks, the last one a prompt that waits for a command.
    fn waits_with(&self, blocks: usize) -> bool {
        let (all, cursor) = (&self.snapshot.blocks, self.snapshot.cursor);
        all.len() == blocks
            && all.last().zip(cursor).is_some_and(|(block, cursor)| {
                block.status == BlockStatus::Open
                    && (cursor.col, i32::from(cursor.row)) == (0, block.top + 1)
            })
    }

    fn wait(&mut self, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.session.snapshot(&Theme::default(), &mut self.snapshot);
            if done(self) {
                return;
            }
            let seen = (&self.snapshot.blocks, self.snapshot.cursor, self.rows());
            assert!(Instant::now() < deadline, "screen: {seen:#?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn run(&mut self, command: &str, blocks: usize) {
        self.session.write(format!("{command}\r").into_bytes());
        self.wait(|shell| shell.waits_with(blocks));
    }
}

fn temp_folder(name: &str) -> PathBuf {
    // The Mac's temporary folder is a link: the shell would show where it goes.
    let temp = std::env::temp_dir();
    let temp = if cfg!(windows) { temp } else { temp.canonicalize().expect("temp folder") };
    let dir = temp.join(format!("lytra-term-posix-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder");
    dir
}

fn commands_make_blocks_with_their_result_and_time(mut shell: Shell) {
    shell.run("sleep 2", 2);
    shell.run("false", 3);
    shell.run("", 4);
    shell.run("echo hola", 5);
    let blocks = &shell.snapshot.blocks;
    let status: Vec<_> = blocks.iter().map(|b| b.status).collect();
    use BlockStatus::{Empty, Failed, Open, Succeeded};
    assert_eq!(status, [Succeeded, Failed, Empty, Succeeded, Open], "{:#?}", shell.rows());
    // Old versions of Bash only count whole seconds.
    let slept = blocks[0].duration_ms.expect("a time");
    assert!((1000..8000).contains(&slept), "slept {slept} ms");
    let rows = shell.rows();
    let top = blocks[3].top as usize;
    assert_eq!(&rows[top + 1..top + 4], ["echo hola", "hola", ""], "{rows:#?}");
}

/// A folder in a repository whose name the shell must not interpret.
const ODD_FOLDER: &str = "a $HOME %n b";

fn repository(name: &str) -> PathBuf {
    let dir = temp_folder(name);
    std::fs::create_dir_all(dir.join(".git")).expect("folder");
    std::fs::create_dir_all(dir.join(ODD_FOLDER)).expect("folder");
    std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/feat/x\n").expect("file");
    dir
}

fn the_header_names_the_folder_and_the_branch(mut shell: Shell, dir: PathBuf) {
    shell.run(&format!("cd '{ODD_FOLDER}'"), 2);
    let rows = shell.rows();
    let header = &rows[shell.snapshot.blocks[1].top as usize];
    let folder = header.strip_suffix(" git:(feat/x)").expect(header);
    // What the app does with it: find the folder.
    let folder = match folder.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os(HOME).expect("home")).join(rest),
        None => PathBuf::from(folder),
    };
    let same = |path: &PathBuf| path.canonicalize().expect("a folder");
    assert_eq!(same(&folder), same(&dir.join(ODD_FOLDER)), "{rows:#?}");
}

const HOME: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

fn after_clear_the_header_is_on_the_first_row(mut shell: Shell) {
    shell.run("echo uno", 2);
    shell.session.write(b"clear\r".to_vec());
    // On macOS `clear` keeps the history, with its blocks, above the screen.
    shell.wait(|shell| {
        let blocks = &shell.snapshot.blocks;
        blocks.last().is_some_and(|b| b.top == 0) && shell.waits_with(blocks.len())
    });
    assert!(!shell.rows().contains(&"uno".to_owned()), "{:#?}", shell.rows());
}

#[test]
#[ignore = "starts a real Bash"]
fn bash_commands_make_blocks() {
    commands_make_blocks_with_their_result_and_time(Shell::bash(1, temp_folder("blocks")));
}

#[test]
#[ignore = "starts a real Bash"]
fn bash_header() {
    let dir = repository("header");
    the_header_names_the_folder_and_the_branch(Shell::bash(2, dir.clone()), dir);
}

#[test]
#[ignore = "starts a real Bash"]
fn bash_clear() {
    let shell = Shell::bash(3, temp_folder("clear"));
    // The Bash of macOS starts with a notice about zsh, above the header.
    if !cfg!(target_os = "macos") {
        assert_eq!(shell.snapshot.blocks[0].top, 0, "{:#?}", shell.rows());
    }
    after_clear_the_header_is_on_the_first_row(shell);
}

/// What themes and frameworks do: their own prompt set before each one, on
/// both sides, by hooks that also come later; options and aliases that change
/// how scripts read.
const THEME: &str = r#"
theme() { false; PROMPT='theme %~> ' RPROMPT='right' }
late() { precmd_functions+=(theme) }
precmd_functions+=(late theme)
setopt no_prompt_subst prompt_bang nounset ksh_arrays sh_word_split
alias local=false typeset=false print=false unset=false
"#;

#[test]
#[ignore = "starts a real Zsh"]
fn zsh_commands_make_blocks() {
    let shell = Shell::zsh(11, temp_folder("zsh-blocks"), "");
    assert_eq!(shell.snapshot.blocks[0].top, 0, "{:#?}", shell.rows());
    commands_make_blocks_with_their_result_and_time(shell);
}

#[test]
#[ignore = "starts a real Zsh"]
fn zsh_commands_make_blocks_under_a_theme() {
    let shell = Shell::zsh(12, temp_folder("zsh-theme"), THEME);
    commands_make_blocks_with_their_result_and_time(shell);
}

#[test]
#[ignore = "starts a real Zsh"]
fn zsh_header() {
    let dir = repository("zsh-header");
    the_header_names_the_folder_and_the_branch(Shell::zsh(13, dir.clone(), THEME), dir);
}

#[test]
#[ignore = "starts a real Zsh"]
fn zsh_clear() {
    after_clear_the_header_is_on_the_first_row(Shell::zsh(14, temp_folder("zsh-clear"), ""));
}

#[test]
#[ignore = "starts a real Zsh"]
fn zsh_gets_its_own_files_back() {
    let mut shell = Shell::zsh(15, temp_folder("zsh-files"), "mine=yes");
    // Also what a program started from the shell sees, and where the Mac's
    // /etc/zshrc puts the history.
    shell.run("echo \"$mine $ZDOTDIR\"; sh -c 'echo \"$ZDOTDIR\"'; echo \"<$HISTFILE>\"", 2);
    let rows = shell.rows();
    let top = shell.snapshot.blocks[0].top as usize;
    let output = &rows[top + 2..top + 5];
    assert!(output[0].starts_with("yes ") && output[0].contains("zdotdir-15"), "{rows:#?}");
    assert_eq!(output[0].strip_prefix("yes "), Some(output[1].as_str()), "{rows:#?}");
    assert!(output[2] == "<>" || output[2].contains("zdotdir-15"), "{rows:#?}");
}

#[test]
#[ignore = "starts a real Zsh"]
fn zsh_keeps_its_blocks_when_the_width_changes() {
    // On Windows ConPTY wraps the header on its own, and there Zsh does erase
    // the text above. Elsewhere, long enough to wrap in most of these widths.
    let long = if cfg!(windows) { 0 } else { 40 };
    let folder = repository(&format!("zsh-resize{}", "x".repeat(long)));
    let mut shell = Shell::zsh(16, folder, "");
    shell.run("echo hola", 2);
    // Zsh prints its prompt again each time.
    for cols in [40, 100, 25, GRID.cols] {
        shell.resize(cols);
        std::thread::sleep(Duration::from_millis(400));
    }
    shell.run("echo chao", 3);
    let status: Vec<_> = shell.snapshot.blocks.iter().map(|b| b.status).collect();
    use BlockStatus::{Open, Succeeded};
    let rows = shell.rows();
    assert_eq!(status, [Succeeded, Succeeded, Open], "{rows:#?}");
    for text in ["hola", "chao"].iter().filter(|_| !cfg!(windows)) {
        assert_eq!(rows.iter().filter(|row| *row == text).count(), 1, "{rows:#?}");
    }
}
