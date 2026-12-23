//! The protocol on standard input and output, one message at a time.
//!
//! `lsp-server` has a transport of its own, whose reader stops at the first message it cannot
//! read: one malformed payload, or a header it does not know the shape of, ended the server
//! for the session. The framing is read here instead, so what cannot be read costs that
//! message alone (T-0870).

use std::io::{self, BufRead, Read};
use std::thread::{self, JoinHandle};

use lsp_server::{Connection, ErrorCode, Message, RequestId, Response};
use serde_json::Value;

/// A connection to the client on stdin and stdout, and the thread that writes to it, which
/// ends once the connection is dropped and everything sent is written.
pub fn connect() -> (Connection, JoinHandle<io::Result<()>>) {
    let (server, client) = Connection::memory();
    let Connection { sender, receiver } = client;
    let replies = server.sender.clone();
    let writer = thread::spawn(move || {
        let mut out = io::stdout().lock();
        receiver.into_iter().try_for_each(|m| m.write(&mut out))
    });
    // Not joined: it may wait on stdin for as long as the client keeps it open.
    thread::spawn(move || {
        read_all(&mut io::stdin().lock(), |read| match read {
            Incoming::Message(m) => sender.send(m).is_ok(),
            Incoming::Unreadable { why, id } => {
                eprintln!("dz lsp: a message was not understood and is skipped: {why}");
                match id {
                    Some(id) => {
                        let code = ErrorCode::InvalidRequest as i32;
                        replies.send(Response::new_err(id, code, why).into()).is_ok()
                    }
                    None => true,
                }
            }
        });
    });
    (server, writer)
}

/// One framed payload, read.
#[derive(Debug)]
enum Incoming {
    Message(Message),
    /// Not a message, and the id it asks to be answered under where it has one.
    Unreadable {
        why: String,
        id: Option<RequestId>,
    },
}

/// Hand `to` every payload of `from` in turn until the input ends, `exit` comes, or `to` says
/// to stop.
fn read_all(from: &mut dyn BufRead, mut to: impl FnMut(Incoming) -> bool) {
    while let Ok(Some(payload)) = next_payload(from) {
        let read = decode(&payload);
        let exit =
            matches!(&read, Incoming::Message(Message::Notification(n)) if n.method == "exit");
        if !to(read) || exit {
            return;
        }
    }
}

/// The bytes after the next header that says how many there are. A line that is no header is
/// skipped, so the next message is found whatever came before it.
fn next_payload(from: &mut dyn BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut length: Option<u64> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        // A header is short: a line that never ends is not read into memory whole.
        if (&mut *from).take(4096).read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if text.is_empty() {
            let Some(length) = length else { continue };
            let mut payload = Vec::new();
            let got = (&mut *from).take(length).read_to_end(&mut payload)?;
            return Ok((got as u64 == length).then_some(payload));
        }
        if let Some((name, value)) = text.split_once(':') {
            if name.trim().eq_ignore_ascii_case("Content-Length") {
                length = value.trim().parse().ok();
            }
        }
    }
}

fn decode(payload: &[u8]) -> Incoming {
    let value: Value = match serde_json::from_slice(payload) {
        Ok(v) => v,
        Err(e) => return Incoming::Unreadable { why: format!("not JSON: {e}"), id: None },
    };
    // Only a request is owed an answer.
    let asks = value.get("method").is_some();
    let id = value.get("id").filter(|_| asks).cloned();
    match serde_json::from_value(value) {
        // A request whose `method` is no text still reads as a response, by its id alone.
        Ok(Message::Response(_)) if asks => Incoming::Unreadable {
            why: "`method` is not text".to_owned(),
            id: id.and_then(|id| serde_json::from_value(id).ok()),
        },
        Ok(m) => Incoming::Message(m),
        Err(e) => Incoming::Unreadable {
            why: format!("not a message: {e}"),
            id: id.and_then(|id| serde_json::from_value(id).ok()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What cannot be read costs itself and nothing after it.
    #[test]
    fn a_malformed_message_does_not_end_the_input() {
        let framed = |s: &str| format!("Content-Length: {}\r\n\r\n{s}", s.len());
        let note = |m: &str| framed(&format!("{{\"jsonrpc\":\"2.0\",\"method\":\"{m}\"}}"));
        let mut input = String::new();
        input += &note("one");
        input += &framed("{ not json");
        input += "no header at all\r\n\r\n";
        input += "Content-Length: many\r\n\r\n";
        input += &framed("{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":3}");
        input += &note("two");
        input += &note("exit");
        input += &note("after");
        let mut seen = Vec::new();
        read_all(&mut io::Cursor::new(input), |r| {
            seen.push(match r {
                Incoming::Message(Message::Notification(n)) => n.method,
                Incoming::Unreadable { id: Some(id), .. } => format!("refused {id}"),
                Incoming::Unreadable { .. } => "skipped".to_owned(),
                other => format!("{other:?}"),
            });
            true
        });
        assert_eq!(seen, ["one", "skipped", "refused 7", "two", "exit"]);
    }
}
