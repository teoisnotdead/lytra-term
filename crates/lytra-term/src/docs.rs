//! The documentation, which the app carries inside and shows in the browser.
//!
//! It is the site in `docs/site`, as it was when the app was built, so it
//! always tells what this version does and needs no internet. A small web
//! server hands it out, from the first time it is asked for until the window
//! closes. It listens on this computer only, and answers only to its own
//! address: not to a web page that gets here through a name of its own.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

/// A file: its path in the site and what is in it.
type File = (&'static str, &'static [u8]);

/// Written by `build.rs`; empty if the documentation was not built.
const FILES: &[File] = include!(concat!(env!("OUT_DIR"), "/docs.rs"));

/// The first port tried, and how many after it, if other windows have them.
/// Always the same ones: the browser keeps by address whether the person
/// chose light or dark.
const FIRST_PORT: u16 = 47750;
const PORTS: u16 = 10;

/// What the browser opens: it goes on to the language the browser is in.
const START: &str = "/start";

/// Browsers open connections in advance that may never ask for anything.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The most a request may take. It has the cookies of everything else that
/// runs on this computer, which can be many.
const MAX_REQUEST: usize = 64 * 1024;

/// Whether this build has the documentation.
pub fn available() -> bool {
    !FILES.is_empty()
}

/// Shows the documentation in the default browser.
pub fn open() -> io::Result<()> {
    static PORT: OnceLock<u16> = OnceLock::new();
    let port = match PORT.get() {
        Some(port) => *port,
        None => {
            let port = serve(FILES)?;
            *PORT.get_or_init(|| port)
        }
    };
    crate::settings::open_url(&format!("http://127.0.0.1:{port}{START}"));
    Ok(())
}

/// Starts handing out `files`, and returns in which port.
fn serve(files: &'static [File]) -> io::Result<u16> {
    let bind = |port| TcpListener::bind((Ipv4Addr::LOCALHOST, port));
    let listener = (FIRST_PORT..FIRST_PORT + PORTS)
        .find_map(|port| bind(port).ok())
        // Any that is free.
        .map_or_else(|| bind(0), Ok)?;
    let port = listener.local_addr()?.port();
    std::thread::Builder::new().name("docs".into()).spawn(move || {
        for stream in listener.incoming() {
            // One each: a connection that asks for nothing holds up no other.
            let answered = stream.and_then(|stream| {
                std::thread::Builder::new().name("docs-answer".into()).spawn(move || {
                    if let Err(err) = answer(stream, files, port) {
                        log::debug!("documentation: {err}");
                    }
                })
            });
            if let Err(err) = answered {
                log::warn!("documentation: {err}");
                // Not to spin if it keeps failing.
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    })?;
    Ok(port)
}

fn answer(mut stream: TcpStream, files: &[File], port: u16) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut request = Vec::new();
    let mut chunk = [0; 4096];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = stream.read(&mut chunk)?;
        if read == 0 || request.len() + read > MAX_REQUEST {
            return Ok(());
        }
        request.extend_from_slice(&chunk[..read]);
    }
    let reply = reply(&String::from_utf8_lossy(&request), files, port);
    let mut head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
         Cache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        reply.status,
        reply.kind,
        reply.body.len(),
    );
    if let Some(location) = reply.location {
        // Another browser may be in another language.
        head += &format!("Location: {location}\r\nVary: Accept-Language\r\n");
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    stream.write_all(reply.body)
}

#[derive(Debug, PartialEq)]
struct Reply {
    status: &'static str,
    kind: &'static str,
    location: Option<&'static str>,
    body: &'static [u8],
}

/// What to answer to `request`, the head of an HTTP request.
fn reply(request: &str, files: &[File], port: u16) -> Reply {
    let plain = |status, body: &'static str| Reply {
        status,
        kind: "text/plain; charset=utf-8",
        location: None,
        body: body.as_bytes(),
    };
    let mut lines = request.lines();
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let headers: Vec<_> = lines.filter_map(|line| line.split_once(':')).collect();
    let header = |name: &str| {
        headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.trim())
    };

    let host = header("Host");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return plain("403 Forbidden", "Not for this address");
    }
    if method != "GET" {
        return plain("405 Method Not Allowed", "Only GET");
    }
    let path = target.split(['?', '#']).next().unwrap_or_default();
    if path == START {
        let home = home(header("Accept-Language"));
        return Reply { location: Some(home), ..plain("302 Found", "") };
    }
    let page = |(name, body): &File, status| Reply {
        status,
        kind: content_type(name),
        location: None,
        body,
    };
    if let Some(file) = find(files, path) {
        page(file, "200 OK")
    } else if let Some(file) = find(files, "/404.html") {
        page(file, "404 Not Found")
    } else {
        plain("404 Not Found", "Not found")
    }
}

/// The home page for someone whose browser asks for `languages`: Spanish if
/// it comes before English, which is the one at the root.
fn home(languages: &str) -> &'static str {
    let first = languages
        .split(',')
        .filter_map(|tag| tag.trim().get(..2))
        .find(|tag| tag.eq_ignore_ascii_case("es") || tag.eq_ignore_ascii_case("en"));
    if first.is_some_and(|tag| tag.eq_ignore_ascii_case("es")) { "/es/" } else { "/" }
}

/// The file at `path`, or the page of the folder there. Only names in the
/// list are found, so no path leads out of the site.
fn find<'a>(files: &'a [File], path: &str) -> Option<&'a File> {
    let path = path.trim_matches('/');
    let index =
        if path.is_empty() { "index.html".to_owned() } else { format!("{path}/index.html") };
    files.iter().find(|(name, _)| *name == path || *name == index)
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        // Those of the search, which reads them itself.
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &[File] = &[
        ("404.html", b"lost"),
        ("_astro/a.css", b"css"),
        ("es/index.html", b"inicio"),
        ("index.html", b"home"),
        ("themes/index.html", b"themes"),
    ];

    fn get(path: &str, more: &str) -> Reply {
        reply(&format!("GET {path} HTTP/1.1\r\nhost: 127.0.0.1:80\r\n{more}\r\n"), SITE, 80)
    }

    #[test]
    fn hands_out_pages_and_files() {
        for (path, body) in [
            ("/", "home"),
            ("/es/", "inicio"),
            ("/themes/", "themes"),
            ("/themes?a=b", "themes"),
            ("/_astro/a.css", "css"),
        ] {
            let reply = get(path, "");
            assert_eq!((reply.status, reply.body), ("200 OK", body.as_bytes()), "{path}");
        }
        assert_eq!(get("/_astro/a.css", "").kind, "text/css; charset=utf-8");
        for path in ["/nothing", "/../Cargo.toml", "/_astro"] {
            let reply = get(path, "");
            assert_eq!((reply.status, reply.body), ("404 Not Found", &b"lost"[..]), "{path}");
        }
    }

    #[test]
    fn answers_only_to_its_own_address() {
        for host in ["evil.example", "127.0.0.1:81", "127.0.0.1:80.evil.example", ""] {
            let reply = reply(&format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n"), SITE, 80);
            assert_eq!(reply.status, "403 Forbidden", "{host}");
        }
        assert_eq!(reply("", SITE, 80).status, "403 Forbidden");
        let post = reply("POST / HTTP/1.1\r\nHost: localhost:80\r\n\r\n", SITE, 80);
        assert_eq!(post.status, "405 Method Not Allowed");
    }

    #[test]
    fn starts_in_the_language_of_the_browser() {
        for (languages, home) in [
            ("es-CL,es;q=0.9,en;q=0.8", "/es/"),
            ("ca, ES;q=0.9, en;q=0.8", "/es/"),
            ("en-US,en;q=0.9,es;q=0.8", "/"),
            ("de-DE,de;q=0.9", "/"),
            ("", "/"),
        ] {
            let reply = get(START, &format!("Accept-Language: {languages}\r\n"));
            assert_eq!((reply.status, reply.location), ("302 Found", Some(home)), "{languages}");
        }
    }

    #[test]
    fn serves_over_a_real_connection() {
        let port = serve(SITE).expect("a port");
        // One that says nothing does not hold up the next.
        let _idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connects");
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connects");
        write!(stream, "GET /themes/ HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n").expect("sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("an answer");
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(answer.contains("Content-Length: 6\r\n"), "{answer}");
        assert!(answer.ends_with("\r\n\r\nthemes"), "{answer}");
    }

    /// With the documentation built, it has what the app counts on.
    #[test]
    fn the_real_one_is_whole() {
        if available() {
            for path in ["/", "/es/", "/404.html"] {
                assert!(find(FILES, path).is_some(), "{path}");
            }
            let unknown = FILES.iter().find(|(name, _)| {
                content_type(name) == "application/octet-stream" && !name.starts_with("pagefind/")
            });
            assert_eq!(unknown.map(|(name, _)| name), None, "no content type");
        }
    }
}
