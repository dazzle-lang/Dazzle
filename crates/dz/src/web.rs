//! What a web build needs beyond the C build (T-0501): Emscripten's `emcc` found, the folder
//! the page goes in, and `dz run --target web`'s server, which serves that folder on localhost
//! and opens it in a browser.
//!
//! A page is not opened from a `file://` URL: a browser refuses to fetch the `.wasm` a page
//! loads from one, so even a page on the machine it was built on needs a server.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

/// Emscripten's C compiler, found as the header importer finds it
/// ([`dz_project::find_emcc`]). `dz` does not ship Emscripten, as it does TCC: it is large,
/// and has its own installer.
pub fn find_emcc() -> Option<PathBuf> {
    dz_project::find_emcc()
}

/// What a web build says when there is no Emscripten.
pub const NO_EMCC: &str = "error: a web build needs Emscripten, and `emcc` is neither on the \
     PATH nor in the SDK `EMSDK` names\n  = help: install the Emscripten SDK \
     (https://emscripten.org/docs/getting_started/downloads.html): `git clone \
     https://github.com/emscripten-core/emsdk`, then in it `emsdk install latest` and `emsdk \
     activate latest`, and run its `emsdk_env` script in the shell that runs `dz`; or name the \
     compiler with `--cc`\n  = help: `dz check --target web` and `dz c --target web` need no \
     Emscripten";

/// The folder a web build's page goes in: `build/web/` where its C is in `build/c/web/`, and
/// `build/web/profile/` for `build/c/web/profile/`. It holds the page and nothing else, so it
/// is what is served and what is copied to put the game online.
pub fn page_dir(c_dir: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut dir = c_dir;
    while dir.file_name().is_some_and(|n| n != "c") {
        rest.push(dir.file_name().unwrap_or_default().to_owned());
        dir = dir.parent().unwrap_or(Path::new(""));
    }
    let mut page = dir.parent().unwrap_or(Path::new("")).to_path_buf();
    page.extend(rest.iter().rev());
    page
}

/// `dz run --target web`: serves the folder `page` is in on localhost and opens `page` in the
/// system's browser, until the user stops it. Only on `127.0.0.1`: a build is no one else's.
pub fn serve(page: &Path) -> ExitCode {
    let Some(dir) = page.parent() else {
        eprintln!("error: {} is not in a folder", page.display());
        return ExitCode::FAILURE;
    };
    let listener = match bind() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("error: cannot listen on localhost: {e}");
            return ExitCode::FAILURE;
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let name = page.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let url = format!("http://127.0.0.1:{port}/{name}");
    println!("serving {} at {url}\npress Ctrl-C to stop", dir.display());
    open_browser(&url);
    let dir = dir.to_path_buf();
    for stream in listener.incoming().flatten() {
        let dir = dir.clone();
        // A browser opens several connections at once and keeps them alive: one thread each,
        // so one waiting for its next request holds up no other.
        std::thread::spawn(move || answer(stream, &dir));
    }
    ExitCode::SUCCESS
}

/// The first free port from 8000, so a page reloaded after a rebuild is at the same address;
/// any port if all twenty are taken.
fn bind() -> std::io::Result<TcpListener> {
    (8000..8020)
        .find_map(|port| TcpListener::bind(("127.0.0.1", port)).ok())
        .map_or_else(|| TcpListener::bind(("127.0.0.1", 0)), Ok)
}

/// Opens `url` in the system's browser; where that fails, the address printed is enough.
fn open_browser(url: &str) {
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    c.arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if c.spawn().is_err() {
        eprintln!("note: could not open a browser: open {url} in one");
    }
}

/// Answers every request on one connection, until the browser closes it.
fn answer(stream: TcpStream, dir: &Path) {
    let Ok(mut out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    loop {
        let mut request = String::new();
        match reader.read_line(&mut request) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        // The headers say nothing a static page needs: read past them.
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) if line.trim().is_empty() => break,
                Ok(_) => {}
            }
        }
        let mut parts = request.split_whitespace();
        let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
        let response = respond(dir, method, target);
        if out.write_all(&response).is_err() {
            return;
        }
    }
}

/// The whole response to one request for `target` in `dir`: the file, or why there is none.
fn respond(dir: &Path, method: &str, target: &str) -> Vec<u8> {
    if method != "GET" && method != "HEAD" {
        return reply(405, "text/plain", b"only GET and HEAD\n".to_vec(), false);
    }
    let Some(path) = file_for(dir, target) else {
        return reply(404, "text/plain", b"not found\n".to_vec(), false);
    };
    match std::fs::read(&path) {
        Ok(body) => reply(200, content_type(&path), body, method == "HEAD"),
        Err(_) => reply(404, "text/plain", b"not found\n".to_vec(), false),
    }
}

/// The file in `dir` a request's path names: decoded, its query dropped, and never outside
/// `dir`. `/` is the folder's one page, when it has exactly one.
fn file_for(dir: &Path, target: &str) -> Option<PathBuf> {
    let path = target.split(['?', '#']).next().unwrap_or("");
    let decoded = percent_decode(path)?;
    let relative = Path::new(decoded.trim_start_matches('/'));
    if relative.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    if relative.as_os_str().is_empty() {
        let mut pages = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "html"));
        let page = pages.next()?;
        return pages.next().is_none().then_some(page);
    }
    let file = dir.join(relative);
    file.is_file().then_some(file)
}

/// `%xx` decoded; `None` for an escape that is not two hex digits or text that is not UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// What a browser needs told: `application/wasm` above all, without which it will not
/// compile the module as it streams in.
fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// A response: never cached, so a page reloaded after a rebuild is the new one. Isolated
/// across origins (`Cross-Origin-Opener-Policy` and `-Embedder-Policy`), which a page needs
/// for `SharedArrayBuffer`, and so for threads through Web Workers (T-0503); a page that
/// loads only its own files loses nothing by it.
fn reply(status: u16, kind: &str, body: Vec<u8>, head: bool) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Method Not Allowed",
    };
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nCross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Embedder-Policy: require-corp\r\n\r\n",
        body.len()
    )
    .into_bytes();
    if !head {
        out.extend(body);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_web_builds_page_goes_beside_its_c_not_in_it() {
        let root = Path::new("project").join("build");
        assert_eq!(page_dir(&root.join("c").join("web")), root.join("web"));
        assert_eq!(
            page_dir(&root.join("c").join("web").join("profile")),
            root.join("web").join("profile")
        );
    }

    fn served(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dz-web-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("game.html"), "<html></html>").unwrap();
        std::fs::write(dir.join("game.wasm"), [0u8, 0x61, 0x73, 0x6d]).unwrap();
        std::fs::write(dir.join("assets").join("a b.txt"), "spaced").unwrap();
        dir
    }

    fn head_of(response: &[u8]) -> String {
        let text = String::from_utf8_lossy(response);
        text.split("\r\n\r\n").next().unwrap_or("").to_owned()
    }

    #[test]
    fn the_server_gives_a_page_its_files_with_the_types_a_browser_needs() {
        let dir = served("files");
        let wasm = respond(&dir, "GET", "/game.wasm");
        assert!(head_of(&wasm).starts_with("HTTP/1.1 200 OK"));
        assert!(head_of(&wasm).contains("Content-Type: application/wasm"));
        assert!(wasm.ends_with(&[0u8, 0x61, 0x73, 0x6d]));
        // The one page, at `/`; a query string is not part of the file's name.
        assert!(String::from_utf8_lossy(&respond(&dir, "GET", "/")).ends_with("<html></html>"));
        assert!(head_of(&respond(&dir, "GET", "/game.html?v=2")).contains("text/html"));
        assert!(
            String::from_utf8_lossy(&respond(&dir, "GET", "/assets/a%20b.txt")).ends_with("spaced")
        );
        // HEAD says how long the file is and sends none of it.
        let head = respond(&dir, "HEAD", "/game.wasm");
        assert!(head_of(&head).contains("Content-Length: 4"));
        assert!(!head.ends_with(&[0x6d]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_server_gives_nothing_outside_the_pages_folder() {
        let dir = served("outside");
        for target in ["/../secret", "/assets/../../x", "/%2e%2e/x", "/missing.js", "/%zz"] {
            assert!(head_of(&respond(&dir, "GET", target)).starts_with("HTTP/1.1 404"), "{target}");
        }
        assert!(head_of(&respond(&dir, "POST", "/game.html")).starts_with("HTTP/1.1 405"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_connection_is_answered_request_after_request() {
        let dir = served("connection");
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let served_dir = dir.clone();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            answer(stream, &served_dir);
        });
        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .write_all(
                b"GET /game.html HTTP/1.1\r\nHost: x\r\n\r\nHEAD /game.wasm HTTP/1.1\r\n\r\n",
            )
            .unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut all = Vec::new();
        std::io::Read::read_to_end(&mut client, &mut all).unwrap();
        let text = String::from_utf8_lossy(&all);
        assert_eq!(text.matches("HTTP/1.1 200 OK").count(), 2, "{text}");
        assert!(text.contains("application/wasm"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
