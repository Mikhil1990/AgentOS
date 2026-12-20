//! A model behind `llama-server` (llama.cpp), over its OpenAI-style chat endpoint.
//!
//! The server applies the model's own chat template (`--jinja`). Roles: system text → `system`,
//! requests and approval answers → `user`, model turns → `assistant`, OS results → `tool`.
//! One request = one model turn = one call: temperature 0, fixed seed, generation stops at
//! `</call>` (the server drops the stop string, so it is added back) or at `<result>` (the model
//! started to write a result itself). HTTP/1.1 over std `TcpStream`; the reply is JSON, read
//! with serde-saphyr (JSON is YAML), so no other crate is needed (D49).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde::Deserialize;

use crate::parse;
use crate::play::{Model, Msg, Role};
use crate::render::{self, Format, json_str};
use crate::vocab::Vocab;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TURN_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_TOKENS: u32 = 512;
const SEED: u32 = 1;

pub struct Server {
    host: String,
    port: u16,
    /// Native reference run (D54): (action name, OpenAI tool schema) for every action in 01.
    native: Option<Vec<(String, String)>>,
}

#[derive(Deserialize)]
struct Reply {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<ToolCall>,
}

#[derive(Deserialize)]
struct ToolCall {
    function: Function,
}

#[derive(Deserialize)]
struct Function {
    name: String,
    #[serde(default)]
    arguments: String,
}

impl Server {
    /// `url` is `http://host:port` (no path, no TLS).
    pub fn new(url: &str) -> Result<Server, String> {
        let rest = url.strip_prefix("http://").ok_or(format!("server url must start with http://: {url}"))?;
        let rest = rest.trim_end_matches('/');
        let (host, port) = rest.rsplit_once(':').ok_or(format!("server url needs a port: {url}"))?;
        let port = port.parse().map_err(|_| format!("bad port in {url}"))?;
        Ok(Server { host: host.to_string(), port, native: None })
    }

    /// The native reference run (02, D54): tools in the API `tools` field, native tool calls back.
    pub fn native(url: &str, vocab: &Vocab) -> Result<Server, String> {
        let schemas = vocab.actions.keys().filter_map(|n| render::tool_schema(n, vocab).map(|s| (n.clone(), s))).collect();
        Ok(Server { native: Some(schemas), ..Server::new(url)? })
    }

    /// POSTs `body` (JSON) to `path` and returns the response body. Non-200 is an error.
    fn post(&self, path: &str, body: &str) -> Result<String, String> {
        let addr = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|e| format!("{}:{}: {e}", self.host, self.port))?
            .next()
            .ok_or(format!("{}: no address", self.host))?;
        let mut tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| format!("connect {addr}: {e}"))?;
        tcp.set_read_timeout(Some(TURN_TIMEOUT)).map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(CONNECT_TIMEOUT)).map_err(|e| e.to_string())?;
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.host,
            self.port,
            body.len()
        );
        tcp.write_all(head.as_bytes()).and_then(|_| tcp.write_all(body.as_bytes())).map_err(|e| format!("send: {e}"))?;
        let mut raw = Vec::new();
        tcp.read_to_end(&mut raw).map_err(|e| format!("read (timeout {}s): {e}", TURN_TIMEOUT.as_secs()))?;
        let raw = String::from_utf8(raw).map_err(|_| "reply is not UTF-8".to_string())?;
        let (head, body) = raw.split_once("\r\n\r\n").ok_or("reply has no header end")?;
        let status = head.split_whitespace().nth(1).unwrap_or("");
        let chunked = head.lines().any(|l| {
            let l = l.to_ascii_lowercase();
            l.starts_with("transfer-encoding:") && l.contains("chunked")
        });
        let body = if chunked { dechunk(body)? } else { body.to_string() };
        if status != "200" {
            return Err(format!("{path}: HTTP {status}: {}", body.trim()));
        }
        Ok(body)
    }
}

/// Decodes a `Transfer-Encoding: chunked` body.
fn dechunk(mut s: &str) -> Result<String, String> {
    let mut out = String::new();
    loop {
        let (size, rest) = s.split_once("\r\n").ok_or("bad chunk")?;
        let n = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16).map_err(|_| format!("bad chunk size {size:?}"))?;
        if n == 0 {
            return Ok(out);
        }
        let chunk = rest.get(..n).ok_or("chunk cut short")?;
        out += chunk;
        s = rest.get(n..).and_then(|r| r.strip_prefix("\r\n")).ok_or("chunk has no end")?;
    }
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::System => "system",
        Role::User => "user",
        Role::Model => "assistant",
        Role::Os => "tool",
    }
}

impl Model for Server {
    fn turn(&mut self, conversation: &[Msg]) -> Result<String, String> {
        if let Some(schemas) = &self.native {
            return self.native_turn(conversation, schemas);
        }
        let msgs: Vec<String> = conversation
            .iter()
            .map(|m| format!("{{\"role\":\"{}\",\"content\":{}}}", role_name(m.role), json_str(&m.text)))
            .collect();
        let body = format!(
            "{{\"messages\":[{}],\"temperature\":0,\"seed\":{SEED},\"max_tokens\":{MAX_TOKENS},\"stop\":[\"</call>\",\"<result>\"],\"cache_prompt\":true}}",
            msgs.join(",")
        );
        let reply: Reply = serde_saphyr::from_str(&self.post("/v1/chat/completions", &body)?).map_err(|e| format!("reply JSON: {e}"))?;
        let choice = reply.choices.into_iter().next().ok_or("reply has no choice")?;
        let mut text = choice.message.content.unwrap_or_default();
        // Only a turn that ended at a stop string gets `</call>` back; one cut at MAX_TOKENS stays cut.
        if choice.finish_reason.as_deref() == Some("stop") && text.contains("<call>") && !text.contains("</call>") {
            text += "</call>";
        }
        Ok(text)
    }
}

impl Server {
    fn native_turn(&self, conversation: &[Msg], schemas: &[(String, String)]) -> Result<String, String> {
        let (msgs, tools) = native_messages(conversation, schemas);
        let body = format!(
            "{{\"messages\":[{}],\"tools\":[{}],\"parallel_tool_calls\":false,\"temperature\":0,\"seed\":{SEED},\"max_tokens\":{MAX_TOKENS},\"cache_prompt\":true}}",
            msgs.join(","),
            tools.join(",")
        );
        self.native_reply(&body)
    }
}

/// The chat messages and tool schemas the native run sends for a conversation (D54); also the
/// training-data shape (D57). Tools: those named in the TOOLS block or in a tools.find result (plain or escaped JSON).
pub fn native_messages<'a>(conversation: &[Msg], schemas: &'a [(String, String)]) -> (Vec<String>, Vec<&'a str>) {
    let seen: Vec<&str> = conversation.iter().enumerate().filter(|(i, m)| *i == 1 || m.role == Role::Os).map(|(_, m)| m.text.as_str()).collect();
    let tools: Vec<&str> = schemas
        .iter()
        .filter(|(n, _)| {
            let plain = format!("\"name\":{}", json_str(n));
            let escaped = format!("\\\"name\\\":\\\"{n}\\\"");
            seen.iter().any(|t| t.contains(&plain) || t.contains(&escaped))
        })
        .map(|(_, s)| s.as_str())
        .collect();
    let mut msgs: Vec<String> = Vec::new();
    let mut open_call: Option<String> = None; // id of the last native call that waits for its result
    for (i, m) in conversation.iter().enumerate() {
        let msg = match m.role {
            Role::System => format!("{{\"role\":\"system\",\"content\":{}}}", json_str(render::SYSTEM_TEXT_NATIVE)),
            Role::User if i == 1 => {
                let t = &m.text;
                let text = match (t.find("\n\nTOOLS\n"), t.find("\n\nREQUEST\n")) {
                    (Some(a), Some(b)) if a < b => format!("{}{}", &t[..a], &t[b..]),
                    _ => t.clone(),
                };
                format!("{{\"role\":\"user\",\"content\":{}}}", json_str(&text))
            }
            Role::User => format!("{{\"role\":\"user\",\"content\":{}}}", json_str(&m.text)),
            Role::Model => match parse::parse(&m.text, Format::B) {
                Some(call) => {
                    let id = format!("call_{i}");
                    let args: Vec<String> = call.args.iter().map(|(k, v)| format!("{}:{}", json_str(k), json_str(v))).collect();
                    let arguments = format!("{{{}}}", args.join(","));
                    let tc = format!(
                        "{{\"id\":{},\"type\":\"function\",\"function\":{{\"name\":{},\"arguments\":{}}}}}",
                        json_str(&id),
                        json_str(&call.action),
                        json_str(&arguments)
                    );
                    open_call = Some(id);
                    format!("{{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{tc}]}}")
                }
                None => {
                    open_call = None;
                    format!("{{\"role\":\"assistant\",\"content\":{}}}", json_str(&m.text))
                }
            },
            Role::Os => match open_call.take() {
                Some(id) => format!("{{\"role\":\"tool\",\"tool_call_id\":{},\"content\":{}}}", json_str(&id), json_str(&m.text)),
                None => format!("{{\"role\":\"user\",\"content\":{}}}", json_str(&m.text)),
            },
        };
        msgs.push(msg);
    }
    (msgs, tools)
}

impl Server {
    fn native_reply(&self, body: &str) -> Result<String, String> {
        let reply: Reply = serde_saphyr::from_str(&self.post("/v1/chat/completions", body)?).map_err(|e| format!("reply JSON: {e}"))?;
        let choice = reply.choices.into_iter().next().ok_or("reply has no choice")?;
        if choice.message.tool_calls.len() > 1 {
            eprintln!("native: {} tool calls in one turn, first kept", choice.message.tool_calls.len());
        }
        if let Some(tc) = choice.message.tool_calls.into_iter().next() {
            let args = if tc.function.arguments.trim().is_empty() { "{}".to_string() } else { tc.function.arguments };
            return Ok(format!("<call>{{\"action\":{},\"args\":{args}}}</call>", json_str(&tc.function.name)));
        }
        let text = choice.message.content.unwrap_or_default();
        if text.trim().is_empty() {
            return Ok(String::new());
        }
        eprintln!("native: prose → reply");
        Ok(format!("<call>{{\"action\":\"reply\",\"args\":{{\"text\":{}}}}}</call>", json_str(text.trim())))
    }
}
