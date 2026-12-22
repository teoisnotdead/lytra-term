//! Handing a folder to a window that is already open, for `--new-tab`.
//!
//! Each window is its own process and listens on a named pipe with its
//! process id in the name. A new process sends the folder to the window used
//! last (`%APPDATA%\lytra-term\last-window` has its id) or, if that one is
//! gone, to any other. Only Windows has the Explorer menu that needs this:
//! elsewhere nobody answers and `--new-tab` opens a window.

use std::path::{Path, PathBuf};

fn last_window_file() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("lytra-term").join("last-window"))
}

/// Notes that this window is the one in use.
pub fn remember_window() {
    if !cfg!(windows) {
        return;
    }
    if let Some(path) = last_window_file()
        && let Err(err) = std::fs::write(&path, std::process::id().to_string())
    {
        log::debug!("could not write {}: {err}", path.display());
    }
}

/// Asks an open window for a tab in `folder` (`None`: wherever it opens new
/// ones). Returns whether one took it.
pub fn send(folder: Option<&Path>) -> bool {
    // Sent as a line of text; a folder that is not text gets a new window.
    let Some(folder) = folder.map_or(Some(""), Path::to_str) else { return false };
    let last = last_window_file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| text.trim().parse().ok());
    last_first(pipe::windows(), last).into_iter().any(|window| match pipe::send(window, folder) {
        Ok(()) => true,
        Err(err) => {
            log::warn!("window {window} did not take the tab: {err}");
            false
        }
    })
}

/// Calls `on_folder` (from a background thread) for each tab that another
/// process asks this window for.
pub fn listen(on_folder: impl Fn(Option<PathBuf>) + Send + 'static) {
    let on_line = move |line: &str| {
        on_folder((!line.is_empty()).then(|| PathBuf::from(line)));
    };
    if let Err(err) = pipe::listen(std::process::id(), on_line) {
        log::warn!("\"open in a new tab\" will not find this window: {err}");
    }
}

fn last_first(mut windows: Vec<u32>, last: Option<u32>) -> Vec<u32> {
    windows.sort_by_key(|&window| Some(window) != last);
    windows
}

#[cfg(windows)]
mod pipe {
    use std::fs::OpenOptions;
    use std::io::{self, BufRead, BufReader, Read, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;
    use std::time::Duration;

    use interprocess::os::windows::named_pipe::{PipeListenerOptions, pipe_mode};

    const FOLDER: &str = r"\\.\pipe\";
    const PREFIX: &str = "lytra-term-";
    /// Longer than any path Windows accepts, in UTF-8.
    const MAX_LINE: u64 = 128 * 1024;
    /// The answer to a line that arrived.
    const TAKEN: u8 = b'!';
    const ERROR_PIPE_BUSY: i32 = 231;

    fn name(window: u32) -> String {
        format!("{FOLDER}{PREFIX}{window}")
    }

    /// The process ids of the windows that listen.
    pub fn windows() -> Vec<u32> {
        let Ok(pipes) = std::fs::read_dir(FOLDER) else { return Vec::new() };
        pipes
            .flatten()
            .filter_map(|pipe| pipe.file_name().to_str()?.strip_prefix(PREFIX)?.parse().ok())
            .collect()
    }

    pub fn send(window: u32, line: &str) -> io::Result<()> {
        let mut attempts = 0;
        let mut pipe = loop {
            // No flags: whoever owns the pipe cannot act in our name.
            let opened =
                OpenOptions::new().read(true).write(true).security_qos_flags(0).open(name(window));
            match opened {
                // Busy for a moment with another tab.
                Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempts < 20 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
                opened => break opened?,
            }
        };
        pipe.write_all(format!("{line}\n").as_bytes())?;
        let mut answer = [0];
        pipe.read_exact(&mut answer)?;
        if answer == [TAKEN] { Ok(()) } else { Err(io::ErrorKind::InvalidData.into()) }
    }

    pub fn listen(window: u32, on_line: impl Fn(&str) + Send + 'static) -> io::Result<()> {
        // By default only this user can write to it, and only from this PC.
        let listener = PipeListenerOptions::new()
            .path(Path::new(&name(window)))
            .create_duplex::<pipe_mode::Bytes>()?;
        std::thread::Builder::new().name("handoff".into()).spawn(move || {
            for connection in listener.incoming() {
                let taken = connection.and_then(|mut connection| {
                    let mut line = String::new();
                    BufReader::new((&mut connection).take(MAX_LINE)).read_line(&mut line)?;
                    let Some(line) = line.strip_suffix('\n') else {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    };
                    on_line(line);
                    connection.write_all(&[TAKEN])
                });
                if let Err(err) = taken {
                    log::warn!("a request for a tab failed: {err}");
                    // If it is the pipe that fails, don't spin.
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        })?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod pipe {
    use std::io;

    pub fn windows() -> Vec<u32> {
        Vec::new()
    }

    pub fn send(_window: u32, _line: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn listen(_window: u32, _on_line: impl Fn(&str) + Send + 'static) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_used_window_goes_first() {
        assert_eq!(last_first(vec![5, 7, 9], Some(7)), [7, 5, 9]);
        assert_eq!(last_first(vec![5, 9], Some(7)), [5, 9], "it was closed");
        assert_eq!(last_first(vec![5, 9], None), [5, 9]);
    }

    #[cfg(windows)]
    #[test]
    fn folders_arrive_through_the_pipe() {
        // Not a process id Windows gives (they are multiples of 4).
        let window = std::process::id() + 1;
        let (tx, rx) = std::sync::mpsc::channel();
        pipe::listen(window, move |line| tx.send(line.to_owned()).expect("send")).expect("listen");
        assert!(pipe::windows().contains(&window));
        for folder in [r"C:\Users\Ñandú\日本", "", r"C:\"] {
            pipe::send(window, folder).expect("send");
            assert_eq!(rx.recv().expect("receive"), folder);
        }
        assert!(pipe::send(window + 1, "x").is_err(), "nobody there");
    }
}
