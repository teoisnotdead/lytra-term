//! End-to-end check of the Bash integration through the real pseudo-terminal.
//! Starts a real shell (Git Bash on Windows), so it is ignored by default:
//! `cargo test -p lytra-term-terminal --test bash_blocks -- --ignored`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lytra_term_config::Theme;
use lytra_term_core::{BlockStatus, CellSize, GridSize, ScreenSnapshot, SessionId};
use lytra_term_terminal::{Session, SessionEvent, SessionObserver, ShellCommand, SpawnOptions};

/// Wide: the path of the temporary folder is long on a Mac.
const GRID: GridSize = GridSize { cols: 180, rows: 30 };

#[derive(Debug)]
struct Ignore;

impl SessionObserver for Ignore {
    fn on_event(&self, _: SessionId, _: SessionEvent) {}
}

struct Bash {
    session: Session,
    snapshot: ScreenSnapshot,
}

impl Bash {
    fn start(id: u64, folder: PathBuf) -> Self {
        let program = if cfg!(windows) { r"C:\Program Files\Git\bin\bash.exe" } else { "bash" };
        let shell = ShellCommand { program: program.into(), args: Vec::new() }.with_integration();
        let options = SpawnOptions {
            shell: Some(shell),
            working_directory: Some(folder),
            scrollback_lines: 100,
        };
        let cell = CellSize { width: 8.0, height: 16.0 };
        let session = Session::spawn(SessionId(id), &options, GRID, cell, Arc::new(Ignore));
        let mut bash = Self { session: session.expect("spawn"), snapshot: Default::default() };
        bash.wait(|bash| bash.waits_with(1));
        bash
    }

    fn rows(&self) -> Vec<String> {
        let rows = self.snapshot.cells().chunks(usize::from(GRID.cols));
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
        self.wait(|bash| bash.waits_with(blocks));
    }
}

fn temp_folder(name: &str) -> PathBuf {
    // The Mac's temporary folder is a link: Bash would show where it goes.
    let temp = std::env::temp_dir();
    let temp = if cfg!(windows) { temp } else { temp.canonicalize().expect("temp folder") };
    let dir = temp.join(format!("lytra-term-bash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder");
    dir
}

#[test]
#[ignore = "starts a real Bash"]
fn commands_make_blocks_with_their_result_and_time() {
    let mut bash = Bash::start(1, temp_folder("blocks"));
    bash.run("sleep 2", 2);
    bash.run("false", 3);
    bash.run("", 4);
    bash.run("echo hola", 5);
    let blocks = &bash.snapshot.blocks;
    let status: Vec<_> = blocks.iter().map(|b| b.status).collect();
    use BlockStatus::{Empty, Failed, Open, Succeeded};
    assert_eq!(status, [Succeeded, Failed, Empty, Succeeded, Open], "{:#?}", bash.rows());
    // Old versions only count whole seconds.
    let slept = blocks[0].duration_ms.expect("a time");
    assert!((1000..8000).contains(&slept), "slept {slept} ms");
    let rows = bash.rows();
    let top = blocks[3].top as usize;
    assert_eq!(&rows[top + 1..top + 4], ["echo hola", "hola", ""], "{rows:#?}");
}

#[test]
#[ignore = "starts a real Bash"]
fn the_header_names_the_folder_and_the_branch() {
    let dir = temp_folder("header");
    let sub = dir.join("a $HOME b");
    std::fs::create_dir_all(dir.join(".git")).expect("folder");
    std::fs::create_dir_all(&sub).expect("folder");
    std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/feat/x\n").expect("file");

    let mut bash = Bash::start(2, dir);
    bash.run("cd 'a $HOME b'", 2);
    let rows = bash.rows();
    let header = &rows[bash.snapshot.blocks[1].top as usize];
    let folder = header.strip_suffix(" git:(feat/x)").expect(header);
    // What the app does with it: find the folder.
    let folder = match folder.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os(HOME).expect("home")).join(rest),
        None => PathBuf::from(folder),
    };
    let same = |path: &PathBuf| path.canonicalize().expect("a folder");
    assert_eq!(same(&folder), same(&sub), "{rows:#?}");
}

const HOME: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

#[test]
#[ignore = "starts a real Bash"]
fn after_clear_the_header_is_on_the_first_row() {
    let mut bash = Bash::start(3, temp_folder("clear"));
    // The Bash of macOS starts with a notice about zsh, above the header.
    if !cfg!(target_os = "macos") {
        assert_eq!(bash.snapshot.blocks[0].top, 0, "{:#?}", bash.rows());
    }
    bash.run("echo uno", 2);
    bash.session.write(b"clear\r".to_vec());
    // On macOS `clear` keeps the history, with its blocks, above the screen.
    bash.wait(|bash| {
        let blocks = &bash.snapshot.blocks;
        blocks.last().is_some_and(|b| b.top == 0) && bash.waits_with(blocks.len())
    });
    assert!(!bash.rows().contains(&"uno".to_owned()), "{:#?}", bash.rows());
}
