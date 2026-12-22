//! The git branch a pane's box shows, kept up to date while a program runs.
//!
//! The shell says the branch in the header of each prompt, but no prompt is
//! printed while a program like Claude Code is open, and it may change the
//! branch many times. So the branch is read from the repository itself, the
//! way the shell's integration does: without running git.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::complete::expand_home;
use crate::input_box::Prompt;

/// How long a branch is trusted before it is read again.
const EVERY: Duration = Duration::from_secs(1);
/// Reading takes at most one part in this many of the time, so a slow
/// network folder does not hold the window again and again.
const REST: u32 = 50;

/// The branch of the folder of one pane.
#[derive(Debug, Default)]
pub struct GitBranch {
    last: Option<Reading>,
    /// Something was drawn after the last reading: it is worth another one.
    /// Without this an idle window would wake up every second.
    stale: bool,
}

#[derive(Debug)]
struct Reading {
    prompt: Prompt,
    waiting: bool,
    branch: Option<String>,
    /// Not before this is it read again.
    next: Instant,
}

impl GitBranch {
    /// Called on each frame with the prompt whose folder is shown, and
    /// whether the shell waits at it. A new prompt is read at once.
    pub fn update(&mut self, prompt: Option<&Prompt>, waiting: bool, now: Instant) {
        let Some(prompt) = prompt else {
            *self = Self::default();
            return;
        };
        match &self.last {
            Some(last) if last.prompt == *prompt && last.waiting == waiting && now < last.next => {
                self.stale = true;
            }
            _ => self.read(prompt.clone(), waiting, now),
        }
    }

    /// When to call [`Self::check`], if something was drawn since the last
    /// reading.
    pub fn next_check(&self) -> Option<Instant> {
        self.last.as_ref().filter(|_| self.stale).map(|last| last.next)
    }

    /// Reads the branch again if it is time. Returns whether it changed.
    pub fn check(&mut self, now: Instant) -> bool {
        if self.next_check().is_none_or(|at| now < at) {
            return false;
        }
        let Some(last) = self.last.take() else { return false };
        self.read(last.prompt, last.waiting, now);
        self.name() != last.branch.as_deref()
    }

    pub fn name(&self) -> Option<&str> {
        self.last.as_ref()?.branch.as_deref()
    }

    fn read(&mut self, prompt: Prompt, waiting: bool, now: Instant) {
        let started = Instant::now();
        // What is not a folder (`HKCU:\`) keeps what the header says.
        let branch = match expand_home(&prompt.path) {
            Some(folder) if folder.is_absolute() && folder.is_dir() => branch_of(&folder),
            _ => prompt.branch.clone(),
        };
        let next = now + EVERY.max(started.elapsed() * REST);
        self.last = Some(Reading { prompt, waiting, branch, next });
        self.stale = false;
    }
}

/// The branch `folder` is on, or the start of the commit when it is on none.
fn branch_of(folder: &Path) -> Option<String> {
    let (root, git) =
        folder.ancestors().map(|dir| (dir, dir.join(".git"))).find(|(_, git)| git.exists())?;
    let git = if git.is_dir() {
        git
    } else {
        // Worktree or submodule: ".git" is a file "gitdir: <path>".
        let text = std::fs::read_to_string(git).ok()?;
        root.join(text.strip_prefix("gitdir:")?.trim())
    };
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => branch.to_owned(),
        None => head.chars().take(7).collect(),
    })
    .filter(|branch| !branch.is_empty())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    /// An empty folder of its own for a test.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("lytra-term-git-branch-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("folder");
        dir
    }

    fn switch(repo: &Path, head: &str) {
        fs::create_dir_all(repo.join(".git")).expect("folder");
        fs::write(repo.join(".git/HEAD"), format!("{head}\n")).expect("HEAD");
    }

    fn prompt(folder: &Path, branch: &str) -> Prompt {
        Prompt { path: folder.display().to_string(), branch: Some(branch.to_owned()) }
    }

    #[test]
    fn finds_the_branch_from_a_folder_inside() {
        let repo = folder("inside");
        switch(&repo, "ref: refs/heads/feat/x");
        let inside = repo.join("src/deep");
        fs::create_dir_all(&inside).expect("folder");
        assert_eq!(branch_of(&inside).as_deref(), Some("feat/x"));
        switch(&repo, "0a21b4d5e6f708192a3b4c5d6e7f8091a2b3c4d5");
        assert_eq!(branch_of(&inside).as_deref(), Some("0a21b4d"), "on no branch");
    }

    #[test]
    fn follows_the_file_of_a_worktree() {
        let dir = folder("worktree");
        let git = dir.join("main/.git/worktrees/other");
        fs::create_dir_all(&git).expect("folder");
        fs::write(git.join("HEAD"), "ref: refs/heads/other\n").expect("HEAD");
        let tree = dir.join("other");
        fs::create_dir_all(&tree).expect("folder");
        for target in ["../main/.git/worktrees/other".to_owned(), git.display().to_string()] {
            fs::write(tree.join(".git"), format!("gitdir: {target}\n")).expect("file");
            assert_eq!(branch_of(&tree).as_deref(), Some("other"), "{target}");
        }
    }

    #[test]
    fn a_branch_changed_by_a_program_shows_without_a_new_prompt() {
        let repo = folder("program");
        switch(&repo, "ref: refs/heads/phase-2");
        let (prompt, start) = (prompt(&repo, "phase-2"), Instant::now());
        let mut git = GitBranch::default();
        git.update(Some(&prompt), false, start);
        assert_eq!(git.name(), Some("phase-2"));
        assert_eq!(git.next_check(), None, "an idle window does not wake up");

        switch(&repo, "ref: refs/heads/phase-3c");
        git.update(Some(&prompt), false, start + Duration::from_millis(10));
        assert_eq!(git.name(), Some("phase-2"), "not read on every frame");
        let at = git.next_check().expect("read again later");
        assert!(!git.check(start + Duration::from_millis(20)));
        assert!(git.check(at));
        assert_eq!(git.name(), Some("phase-3c"));
        assert_eq!(git.next_check(), None);
    }

    #[test]
    fn a_new_prompt_is_read_at_once() {
        let repo = folder("prompt");
        switch(&repo, "ref: refs/heads/one");
        let now = Instant::now();
        let mut git = GitBranch::default();
        git.update(Some(&prompt(&repo, "one")), true, now);
        switch(&repo, "ref: refs/heads/two");
        git.update(Some(&prompt(&repo, "two")), true, now);
        assert_eq!(git.name(), Some("two"));
        // Back at the same prompt after a command.
        git.update(Some(&prompt(&repo, "two")), false, now);
        switch(&repo, "ref: refs/heads/three");
        git.update(Some(&prompt(&repo, "two")), true, now);
        assert_eq!(git.name(), Some("three"));
    }

    #[test]
    fn what_is_not_a_folder_keeps_the_header() {
        let mut git = GitBranch::default();
        git.update(Some(&prompt(Path::new(r"HKCU:\"), "main")), true, Instant::now());
        assert_eq!(git.name(), Some("main"));
        git.update(None, false, Instant::now());
        assert_eq!(git.name(), None);
    }
}
