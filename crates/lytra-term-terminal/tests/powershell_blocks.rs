//! End-to-end check of the PowerShell integration through the real
//! pseudo-terminal (ConPTY): the first prompt must show up as a block.
//! Starts a real shell, so it is ignored by default:
//! `cargo test -p lytra-term-terminal --test powershell_blocks -- --ignored`

#![cfg(windows)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use lytra_term_terminal::{Session, SessionEvent, SessionObserver, ShellCommand, SpawnOptions};
use lytra_ui_core::{BlockStatus, CellSize, GridSize, ScreenSnapshot, SessionId};
use lytra_ui_theme::Theme;

#[derive(Debug)]
struct Ignore;

impl SessionObserver for Ignore {
    fn on_event(&self, _: SessionId, _: SessionEvent) {}
}

/// A folder in a repository of its own, on `branch`: what the header says does
/// not depend on where these tests run.
fn folder_on_branch(name: &str, branch: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(folder.join(".git")).expect("folder");
    let head = format!("ref: refs/heads/{branch}\n");
    std::fs::write(folder.join(".git/HEAD"), head).expect("branch");
    folder
}

#[test]
#[ignore = "starts a real PowerShell"]
fn failed_command_makes_a_failed_block() {
    let shell = ShellCommand::new("powershell.exe", vec!["-NoLogo".into(), "-NoProfile".into()])
        .with_integration();
    let options = SpawnOptions {
        shell: Some(shell),
        working_directory: Some(folder_on_branch("header-1", "main")),
        scrollback_lines: 100,
    };
    let session = Session::spawn(
        SessionId(1),
        &options,
        GridSize { cols: 80, rows: 24 },
        CellSize { width: 8.0, height: 16.0 },
        Arc::new(Ignore),
    )
    .expect("spawn powershell");

    let theme = Theme::default();
    let mut snapshot = ScreenSnapshot::default();
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        session.snapshot(&theme, &mut snapshot);
        if !snapshot.blocks.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(snapshot.blocks.len(), 1, "the first prompt is a block");
    assert_eq!((snapshot.blocks[0].top, snapshot.blocks[0].status), (0, BlockStatus::Open));
    assert_eq!(snapshot.blocks[0].header_rows, 1, "the header fits in 80 columns");

    // Run a failing command; its block must close as failed, with a time.
    session.write(b"Get-Item C:\\no-existe\r".to_vec());
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline && snapshot.blocks.len() < 2 {
        std::thread::sleep(Duration::from_millis(100));
        session.snapshot(&theme, &mut snapshot);
    }
    let rows: Vec<String> = snapshot
        .cells()
        .chunks(80)
        .map(|row| row.iter().map(|c| c.ch).collect::<String>().trim_end().to_owned())
        .filter(|row| !row.is_empty())
        .collect();
    assert_eq!(snapshot.blocks.len(), 2, "screen: {rows:#?}");
    assert_eq!(snapshot.blocks[0].status, BlockStatus::Failed, "screen: {rows:#?}");
    assert!(snapshot.blocks[0].duration_ms.is_some());
    assert_eq!(snapshot.blocks[1].status, BlockStatus::Open);
}

#[test]
#[ignore = "starts a real PowerShell"]
fn after_cls_the_header_is_on_the_first_row() {
    let shell = ShellCommand::new("powershell.exe", vec!["-NoLogo".into(), "-NoProfile".into()])
        .with_integration();
    let options = SpawnOptions {
        shell: Some(shell),
        working_directory: Some(folder_on_branch("header-1", "main")),
        scrollback_lines: 100,
    };
    let grid = GridSize { cols: 80, rows: 24 };
    let cell = CellSize { width: 8.0, height: 16.0 };
    let session =
        Session::spawn(SessionId(2), &options, grid, cell, Arc::new(Ignore)).expect("spawn");
    let theme = Theme::default();
    let mut snapshot = ScreenSnapshot::default();
    let wait_for = |snapshot: &mut ScreenSnapshot, done: &dyn Fn(&ScreenSnapshot) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            session.snapshot(&theme, snapshot);
            if done(snapshot) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    wait_for(&mut snapshot, &|s| !s.blocks.is_empty());
    session.write(b"'uno'\r".to_vec());
    wait_for(&mut snapshot, &|s| s.blocks.len() >= 2);
    session.write(b"cls\r".to_vec());
    wait_for(&mut snapshot, &|s| s.blocks.len() == 1 && s.blocks[0].top == 0);
    let first_row: String = snapshot.cells()[..80].iter().map(|c| c.ch).collect();
    assert_eq!(snapshot.blocks.len(), 1, "first row: {first_row:?}");
    assert_eq!(snapshot.blocks[0].top, 0, "no blank line above the header: {first_row:?}");
}

#[test]
#[ignore = "starts a real PowerShell"]
fn a_header_wrapped_in_a_narrow_pane_is_one_block() {
    let shell = ShellCommand::new("powershell.exe", vec!["-NoLogo".into(), "-NoProfile".into()])
        .with_integration();
    // Its header is longer than 12 characters.
    let folder = folder_on_branch("header-1", "main");
    let options =
        SpawnOptions { shell: Some(shell), working_directory: Some(folder), scrollback_lines: 100 };
    let grid = GridSize { cols: 12, rows: 24 };
    let cell = CellSize { width: 8.0, height: 16.0 };
    let session =
        Session::spawn(SessionId(3), &options, grid, cell, Arc::new(Ignore)).expect("spawn");
    let theme = Theme::default();
    let mut snapshot = ScreenSnapshot::default();
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        session.snapshot(&theme, &mut snapshot);
        // Wait for the cursor to reach the input line under the header.
        if snapshot.blocks.first().is_some_and(|b| b.header_rows > 1)
            && snapshot.cursor.is_some_and(|c| c.col == 0 && c.row > 1)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let rows: Vec<String> =
        snapshot.cells().chunks(12).map(|row| row.iter().map(|c| c.ch).collect()).collect();
    assert_eq!(snapshot.blocks.len(), 1, "one header, however many rows: {rows:#?}");
    let block = snapshot.blocks[0];
    assert!(block.header_rows > 1, "it wraps: {rows:#?}");
    let cursor = snapshot.cursor.expect("cursor shown");
    assert_eq!(
        (cursor.col, i32::from(cursor.row)),
        (0, block.top + i32::from(block.header_rows)),
        "the input line is right below the whole header: {rows:#?}"
    );
}

#[test]
#[ignore = "starts a real PowerShell"]
fn a_header_that_wraps_after_a_resize_is_one_block() {
    wraps_after_a_resize(SessionId(4), &folder_on_branch("header-1", "main"));
}

#[test]
#[ignore = "starts a real PowerShell"]
fn a_long_header_that_wraps_after_a_resize_is_one_block() {
    let folder = folder_on_branch("header-2", "feature/a-branch-with-a-long-name");
    wraps_after_a_resize(SessionId(5), &folder);
}

fn wraps_after_a_resize(id: SessionId, folder: &std::path::Path) {
    let shell = ShellCommand::new("powershell.exe", vec!["-NoLogo".into(), "-NoProfile".into()])
        .with_integration();
    let options = SpawnOptions {
        shell: Some(shell),
        working_directory: Some(folder.into()),
        scrollback_lines: 100,
    };
    let cell = CellSize { width: 8.0, height: 16.0 };
    let mut session =
        Session::spawn(id, &options, GridSize { cols: 200, rows: 24 }, cell, Arc::new(Ignore))
            .expect("spawn");
    let theme = Theme::default();
    let mut snapshot = ScreenSnapshot::default();
    let wait_for = |session: &Session,
                    snapshot: &mut ScreenSnapshot,
                    done: &dyn Fn(&ScreenSnapshot) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            session.snapshot(&theme, snapshot);
            if done(snapshot) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    wait_for(&session, &mut snapshot, &|s| {
        !s.blocks.is_empty() && s.cursor.is_some_and(|c| c.row == 1)
    });

    let header: String = snapshot.cells()[..200].iter().map(|c| c.ch).collect();
    let header_rows = header.trim_end().chars().count().div_ceil(12);
    assert!(header_rows > 1, "it will wrap: {header:?}");

    // Like splitting the pane: the same shell, now 12 columns wide.
    session.resize(GridSize { cols: 12, rows: 24 }, cell);
    wait_for(&session, &mut snapshot, &|s| {
        s.size().cols == 12 && s.blocks.first().is_some_and(|b| b.header_rows > 1)
    });
    std::thread::sleep(Duration::from_millis(500)); // let ConPTY repaint
    session.snapshot(&theme, &mut snapshot);

    let rows: Vec<String> =
        snapshot.cells().chunks(12).map(|row| row.iter().map(|c| c.ch).collect()).collect();
    // ConPTY's repaint leaves the old copy of the header in the scrollback
    // (an earlier block); the open one is the copy on the screen.
    let block = *snapshot.blocks.last().expect("a block");
    assert_eq!(block.status, BlockStatus::Open, "{:?}", snapshot.blocks);
    assert_eq!(
        (block.top, usize::from(block.header_rows)),
        (0, header_rows),
        "{:?}\n{rows:#?}",
        snapshot.blocks
    );
    let cursor = snapshot.cursor.expect("cursor shown");
    assert_eq!(
        (cursor.col, i32::from(cursor.row)),
        (0, block.top + i32::from(block.header_rows)),
        "the input line is right below the whole header: {rows:#?}"
    );
}

#[test]
#[ignore = "starts a real PowerShell"]
fn after_a_full_screen_program_the_prompt_comes_back() {
    let shell = ShellCommand::new("powershell.exe", vec!["-NoLogo".into(), "-NoProfile".into()])
        .with_integration();
    let options = SpawnOptions {
        shell: Some(shell),
        working_directory: Some(folder_on_branch("header-1", "main")),
        scrollback_lines: 100,
    };
    let grid = GridSize { cols: 80, rows: 24 };
    let cell = CellSize { width: 8.0, height: 16.0 };
    let session =
        Session::spawn(SessionId(9), &options, grid, cell, Arc::new(Ignore)).expect("spawn");
    let theme = Theme::default();
    let mut snapshot = ScreenSnapshot::default();
    let mut wait_for = |session: &Session, done: &dyn Fn(&Session, &ScreenSnapshot) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            session.snapshot(&theme, &mut snapshot);
            let rows: Vec<String> = snapshot
                .cells()
                .chunks(80)
                .map(|row| row.iter().map(|c| c.ch).collect::<String>().trim_end().to_owned())
                .collect();
            if done(session, &snapshot) {
                return rows;
            }
            assert!(Instant::now() < deadline, "screen: {rows:#?}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    wait_for(&session, &|_, s| !s.blocks.is_empty());

    // Like Claude Code, vim or less: the alternate screen.
    let script = "$e=[char]27; [Console]::Write(\"$e[?1049h$e[HTOP\"); \
                  Start-Sleep 3; [Console]::Write(\"$e[?1049l\")\r";
    session.write(script.as_bytes().to_vec());
    wait_for(&session, &|s, _| s.full_screen());
    wait_for(&session, &|s, _| !s.full_screen());
    // The shell is back at a prompt the input box recognizes: the last
    // header, with the cursor at the start of the line under it.
    let rows = wait_for(&session, &|_, s| {
        s.blocks.len() == 2
            && s.blocks.last().zip(s.cursor).is_some_and(|(block, cursor)| {
                block.status == BlockStatus::Open
                    && (cursor.col, i32::from(cursor.row)) == (0, block.top + 1)
            })
    });
    assert!(!rows.iter().any(|row| row.starts_with("TOP")), "screen: {rows:#?}");
}
