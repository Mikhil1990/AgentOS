//! A streamed model turn from `llama-server`, with cancel. Used by the agent service; the harness
//! keeps the blocking client in `server`.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::render::json_str;

const POLL: Duration = Duration::from_millis(100);
/// No byte for this long: the server hangs.
const SILENCE: Duration = Duration::from_secs(120);

#[derive(Debug, PartialEq, Eq)]
pub enum StreamError {
    Cancelled,
    Failed(String),
}

fn failed(e: impl ToString) -> StreamError {
    StreamError::Failed(e.to_string())
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Timings {
    pub cache_n: i64,
    pub prompt_n: i64,
    pub prompt_ms: f64,
    pub predicted_n: i64,
    pub predicted_ms: f64,
}

/// One model turn, put together from its pieces. `raw` is the event stream as it came.
#[derive(Debug, Default, Clone)]
pub struct Turn {
    pub raw: String,
    pub reasoning: String,
    pub content: String,
    pub calls: Vec<(String, String)>,
    pub finish: String,
    pub timings: Timings,
}

impl Turn {
    /// The turn as one `<call>` in format B; plain text counts as `reply` (D54).
    pub fn call_text(&self) -> String {
        if let Some((name, args)) = self.calls.first() {
            let args = if args.trim().is_empty() { "{}" } else { args.trim() };
            return format!("<call>{{\"action\":{},\"args\":{args}}}</call>", json_str(name));
        }
        match self.content.trim() {
            "" => String::new(),
            t => format!("<call>{{\"action\":\"reply\",\"args\":{{\"text\":{}}}}}</call>", json_str(t)),
        }
    }
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    timings: Option<Timings>,
    #[serde(default)]
    error: Option<ServerError>,
}
#[derive(Deserialize)]
struct ServerError {
    #[serde(default)]
    message: String,
}
#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    #[serde(default)]
    finish_reason: Option<String>,
}
#[derive(Deserialize, Default)]
struct Delta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<CallPiece>>,
}
#[derive(Deserialize)]
struct CallPiece {
    #[serde(default)]
    index: usize,
    #[serde(default)]
    function: Option<FnPiece>,
}
#[derive(Deserialize)]
struct FnPiece {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
}

/// Sends `body` (it must ask for `"stream":true`) and calls `on_piece` after every event.
/// On cancel the connection closes, and the server stops generating. `turn` keeps what came so far,
/// also after an error.
pub fn chat(addr: SocketAddr, body: &str, cancel: &AtomicBool, turn: &mut Turn, mut on_piece: impl FnMut(&Turn)) -> Result<(), StreamError> {
    let mut tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(failed)?;
    tcp.set_read_timeout(Some(POLL)).map_err(failed)?;
    let head = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    tcp.write_all(head.as_bytes()).and_then(|_| tcp.write_all(body.as_bytes())).map_err(failed)?;

    let mut http = Http::default();
    let mut lines: Vec<u8> = Vec::new();
    let (mut buf, mut last) = ([0u8; 16384], Instant::now());
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(StreamError::Cancelled);
        }
        let n = match tcp.read(&mut buf) {
            Ok(n) => n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                if last.elapsed() > SILENCE {
                    return Err(failed("the model server does not answer"));
                }
                continue;
            }
            Err(e) => return Err(failed(e)),
        };
        last = Instant::now();
        if n > 0 {
            lines.extend(http.feed(&buf[..n]).map_err(StreamError::Failed)?);
        }
        let end = n == 0 || http.done;
        if http.status.is_some_and(|s| s != 200) {
            if end {
                return Err(StreamError::Failed(format!("HTTP {}: {}", http.status.unwrap_or(0), String::from_utf8_lossy(&lines).trim())));
            }
            continue;
        }
        while let Some(i) = lines.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = lines.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line).into_owned();
            turn.raw += &line;
            let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" {
                return Ok(());
            }
            take(turn, data).map_err(StreamError::Failed)?;
            on_piece(turn);
        }
        if end {
            return if turn.finish.is_empty() { Err(failed("the reply was cut off")) } else { Ok(()) };
        }
    }
}

fn take(turn: &mut Turn, data: &str) -> Result<(), String> {
    let c: Chunk = serde_saphyr::from_str(data).map_err(|e| format!("reply JSON: {e}"))?;
    if let Some(e) = c.error {
        return Err(e.message);
    }
    if let Some(t) = c.timings {
        turn.timings = t;
    }
    for ch in c.choices {
        turn.content += ch.delta.content.as_deref().unwrap_or("");
        turn.reasoning += ch.delta.reasoning_content.as_deref().unwrap_or("");
        for p in ch.delta.tool_calls.into_iter().flatten() {
            while turn.calls.len() <= p.index.min(8) {
                turn.calls.push(Default::default());
            }
            if let (Some(call), Some(f)) = (turn.calls.get_mut(p.index), p.function) {
                call.0 += f.name.as_deref().unwrap_or("");
                call.1 += f.arguments.as_deref().unwrap_or("");
            }
        }
        if let Some(f) = ch.finish_reason {
            turn.finish = f;
        }
    }
    Ok(())
}

/// Takes the HTTP head and chunk sizes off a response that comes in pieces.
#[derive(Default)]
struct Http {
    raw: Vec<u8>,
    status: Option<u16>,
    chunked: bool,
    done: bool,
}

impl Http {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.raw.extend_from_slice(bytes);
        if self.status.is_none() {
            let Some(i) = self.raw.windows(4).position(|w| w == b"\r\n\r\n") else { return Ok(vec![]) };
            let head = String::from_utf8_lossy(&self.raw[..i]).to_lowercase();
            self.status = Some(head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or("bad HTTP reply")?);
            self.chunked = head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked"));
            self.raw.drain(..i + 4);
        }
        if !self.chunked {
            return Ok(std::mem::take(&mut self.raw));
        }
        let mut out = Vec::new();
        while let Some(i) = self.raw.windows(2).position(|w| w == b"\r\n") {
            let size = String::from_utf8_lossy(&self.raw[..i]).split(';').next().unwrap_or("").trim().to_string();
            let n = usize::from_str_radix(&size, 16).map_err(|_| "bad chunk size")?;
            if n == 0 {
                self.done = true;
                break;
            }
            if self.raw.len() < i + 2 + n + 2 {
                break;
            }
            out.extend_from_slice(&self.raw[i + 2..i + 2 + n]);
            self.raw.drain(..i + 2 + n + 2);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_split_anywhere() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"é\"}}]}\n\n";
        let wire = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len());
        let (mut h, mut out) = (Http::default(), Vec::new());
        for b in wire.as_bytes() {
            out.extend(h.feed(&[*b]).unwrap());
        }
        assert!(h.done && String::from_utf8(out).unwrap() == body);
    }

    #[test]
    fn pieces_make_a_call() {
        let mut t = Turn::default();
        for d in [
            r#"{"choices":[{"delta":{"role":"assistant","content":null}}]}"#,
            r#"{"choices":[{"delta":{"reasoning_content":"look: \"x\" \u00e9\n"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","type":"function","function":{"name":"files.find","arguments":"{"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"query\":\"a b\"}"}}]}}]}"#,
            r#"{"choices":[{"finish_reason":"tool_calls","index":0,"delta":{}}],"timings":{"cache_n":5,"prompt_n":7,"prompt_ms":1.5,"predicted_n":9,"predicted_ms":2,"other":1}}"#,
        ] {
            take(&mut t, d).unwrap();
        }
        assert_eq!(t.reasoning, "look: \"x\" é\n");
        assert_eq!(t.call_text(), r#"<call>{"action":"files.find","args":{"query":"a b"}}</call>"#);
        assert_eq!((t.finish.as_str(), t.timings.cache_n, t.timings.predicted_n), ("tool_calls", 5, 9));
    }
}
