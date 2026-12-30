//! Minimal line-delimited JSON-RPC 2.0 stdio interface for automation and scripting.

use flashshot_core::{json_escape, PixelRegion};
use std::io::{BufRead, Write};

const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Clone, Debug, PartialEq)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            JsonValue::Number(n) if n.is_finite() && n.fract() == 0.0 => Some(*n as i64),
            _ => None,
        }
    }

    fn to_raw_json(&self) -> String {
        match self {
            JsonValue::Null => "null".into(),
            JsonValue::Bool(true) => "true".into(),
            JsonValue::Bool(false) => "false".into(),
            JsonValue::Number(n) if n.is_finite() => {
                if n.fract() == 0.0 && *n >= (i64::MIN as f64) && *n <= (i64::MAX as f64) {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            JsonValue::Number(_) => "0".into(),
            JsonValue::String(s) => format!("\"{}\"", json_escape(s)),
            JsonValue::Array(items) => {
                let parts: Vec<String> = items.iter().map(JsonValue::to_raw_json).collect();
                format!("[{}]", parts.join(","))
            }
            JsonValue::Object(entries) => {
                let parts: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| format!("\"{}\":{}", json_escape(k), v.to_raw_json()))
                    .collect();
                format!("{{{}}}", parts.join(","))
            }
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn parse(mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        let value = self.parse_value()?;
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err("unexpected trailing characters in JSON".into());
        }
        Ok(value)
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b't') => self.expect_literal(b"true", JsonValue::Bool(true)),
            Some(b'f') => self.expect_literal(b"false", JsonValue::Bool(false)),
            Some(b'n') => self.expect_literal(b"null", JsonValue::Null),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            _ => Err("invalid JSON value".into()),
        }
    }

    fn expect_literal(&mut self, literal: &[u8], value: JsonValue) -> Result<JsonValue, String> {
        if self.bytes.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            Ok(value)
        } else {
            Err("invalid JSON literal".into())
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.next(); // '{'
        self.skip_ws();
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.next();
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err("expected string key in JSON object".into());
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next() != Some(b':') {
                return Err("expected ':' after JSON object key".into());
            }
            let val = self.parse_value()?;
            entries.push((key, val));
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err("expected ',' or '}' in JSON object".into()),
            }
        }
        Ok(JsonValue::Object(entries))
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.next(); // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.next();
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err("expected ',' or ']' in JSON array".into()),
            }
        }
        Ok(JsonValue::Array(items))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.next(); // '"'
        let mut out = String::new();
        while let Some(b) = self.next() {
            match b {
                b'"' => return Ok(out),
                b'\\' => match self.next() {
                    Some(b'"') => out.push('"'),
                    Some(b'\\') => out.push('\\'),
                    Some(b'/') => out.push('/'),
                    Some(b'b') => out.push('\u{08}'),
                    Some(b'f') => out.push('\u{0c}'),
                    Some(b'n') => out.push('\n'),
                    Some(b'r') => out.push('\r'),
                    Some(b't') => out.push('\t'),
                    Some(b'u') => {
                        let code = self.parse_hex4()?;
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        } else {
                            return Err("invalid unicode escape in JSON string".into());
                        }
                    }
                    _ => return Err("invalid escape sequence in JSON string".into()),
                },
                c if c < 0x80 => out.push(c as char),
                _ => {
                    // Preserve multi-byte UTF-8 sequence.
                    let start = self.pos - 1;
                    let width = if b & 0xE0 == 0xC0 {
                        2
                    } else if b & 0xF0 == 0xE0 {
                        3
                    } else if b & 0xF8 == 0xF0 {
                        4
                    } else {
                        return Err("invalid UTF-8 byte in JSON string".into());
                    };
                    let end = start + width;
                    let slice = self
                        .bytes
                        .get(start..end)
                        .ok_or_else(|| "truncated UTF-8 sequence in JSON string".to_string())?;
                    let s = std::str::from_utf8(slice)
                        .map_err(|_| "invalid UTF-8 sequence in JSON string".to_string())?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_hex4(&mut self) -> Result<u32, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "truncated unicode escape".to_string())?;
        let s = std::str::from_utf8(slice).map_err(|_| "invalid unicode escape".to_string())?;
        self.pos += 4;
        u32::from_str_radix(s, 16).map_err(|_| "invalid hex digits in unicode escape".to_string())
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.next();
        }
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.next();
        }
        if self.peek() == Some(b'.') {
            self.next();
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.next();
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.next();
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.next();
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.next();
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid JSON number".to_string())?;
        let n = s
            .parse::<f64>()
            .map_err(|_| "invalid JSON number".to_string())?;
        Ok(JsonValue::Number(n))
    }
}

pub enum ToolRequest<'a> {
    CaptureFull {
        output: Option<&'a str>,
        clipboard: bool,
    },
    CaptureRegion {
        region: PixelRegion,
        output: Option<&'a str>,
        clipboard: bool,
    },
    ListMonitors,
}

fn json_rpc_result(id_raw: &str, result_json: &str) -> String {
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"result\":{result_json}}}")
}

fn json_rpc_error(id_raw: &str, code: i32, message: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"error\":{{\"code\":{code},\"message\":\"{}\"}}}}",
        json_escape(message)
    )
}

fn tools_list_json() -> &'static str {
    concat!(
        "{\"tools\":[",
        "{\"name\":\"capture_full\",\"description\":\"Capture the full desktop as PNG\",\"inputSchema\":{\"type\":\"object\",\"properties\":{\"output\":{\"type\":\"string\",\"description\":\"Optional output PNG path\"},\"clipboard\":{\"type\":\"boolean\",\"description\":\"Copy image to clipboard\"}}}},",
        "{\"name\":\"capture_region\",\"description\":\"Capture a pixel region as PNG\",\"inputSchema\":{\"type\":\"object\",\"required\":[\"x\",\"y\",\"w\",\"h\"],\"properties\":{\"x\":{\"type\":\"integer\"},\"y\":{\"type\":\"integer\"},\"w\":{\"type\":\"integer\",\"minimum\":1},\"h\":{\"type\":\"integer\",\"minimum\":1},\"output\":{\"type\":\"string\",\"description\":\"Optional output PNG path\"},\"clipboard\":{\"type\":\"boolean\",\"description\":\"Copy image to clipboard\"}}}},",
        "{\"name\":\"list_monitors\",\"description\":\"List connected displays with logical and physical dimensions\",\"inputSchema\":{\"type\":\"object\",\"properties\":{}}}",
        "]}"
    )
}

fn tool_call_result(text: &str, is_error: bool) -> String {
    format!(
        "{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}],\"isError\":{is_error}}}",
        json_escape(text)
    )
}

/// Processes a single line-delimited JSON-RPC 2.0 request.
///
/// Returns `None` for notifications (requests without an `id`) or blank lines.
pub fn handle_request_line<F>(line: &str, dispatch: &mut F) -> Option<String>
where
    F: FnMut(ToolRequest<'_>) -> Result<String, String>,
{
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let doc = match JsonParser::new(trimmed).parse() {
        Ok(value) => value,
        Err(err) => return Some(json_rpc_error("null", -32700, &err)),
    };

    let id_raw = doc.get("id").map(JsonValue::to_raw_json);
    let Some(method) = doc.get("method").and_then(JsonValue::as_str) else {
        return id_raw.map(|id| json_rpc_error(&id, -32600, "missing method"));
    };

    // Notifications carry no `id` and expect no response.
    let id_raw = id_raw?;

    let result = match method {
        "initialize" => format!(
            "{{\"protocolVersion\":\"{PROTOCOL_VERSION}\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"flashshot\",\"version\":\"{}\"}}}}",
            env!("CARGO_PKG_VERSION")
        ),
        "ping" => "{}".into(),
        "tools/list" => tools_list_json().into(),
        "tools/call" => {
            let Some(params) = doc.get("params") else {
                return Some(json_rpc_error(&id_raw, -32602, "missing params"));
            };
            let Some(name) = params.get("name").and_then(JsonValue::as_str) else {
                return Some(json_rpc_error(&id_raw, -32602, "missing tool name"));
            };
            let args = params.get("arguments");
            let request = match name {
                "capture_full" => ToolRequest::CaptureFull {
                    output: args.and_then(|a| a.get("output")).and_then(JsonValue::as_str),
                    clipboard: args
                        .and_then(|a| a.get("clipboard"))
                        .and_then(JsonValue::as_bool)
                        .unwrap_or(false),
                },
                "capture_region" => {
                    let Some(args) = args else {
                        return Some(json_rpc_error(
                            &id_raw,
                            -32602,
                            "capture_region requires arguments x, y, w, h",
                        ));
                    };
                    let (Some(x), Some(y), Some(w), Some(h)) = (
                        args.get("x").and_then(JsonValue::as_i64),
                        args.get("y").and_then(JsonValue::as_i64),
                        args.get("w").and_then(JsonValue::as_i64),
                        args.get("h").and_then(JsonValue::as_i64),
                    ) else {
                        return Some(json_rpc_error(
                            &id_raw,
                            -32602,
                            "capture_region requires integer arguments x, y, w, h",
                        ));
                    };
                    if w <= 0 || h <= 0 || x < i32::MIN as i64 || x > i32::MAX as i64 || y < i32::MIN as i64 || y > i32::MAX as i64 || w > u32::MAX as i64 || h > u32::MAX as i64 {
                        return Some(json_rpc_error(
                            &id_raw,
                            -32602,
                            "capture_region coordinates out of range",
                        ));
                    }
                    ToolRequest::CaptureRegion {
                        region: PixelRegion {
                            x: x as i32,
                            y: y as i32,
                            width: w as u32,
                            height: h as u32,
                        },
                        output: args.get("output").and_then(JsonValue::as_str),
                        clipboard: args
                            .get("clipboard")
                            .and_then(JsonValue::as_bool)
                            .unwrap_or(false),
                    }
                }
                "list_monitors" => ToolRequest::ListMonitors,
                other => {
                    return Some(json_rpc_error(
                        &id_raw,
                        -32601,
                        &format!("unknown tool: {other}"),
                    ));
                }
            };

            match dispatch(request) {
                Ok(text) => tool_call_result(&text, false),
                Err(err) => tool_call_result(&err, true),
            }
        }
        other => {
            return Some(json_rpc_error(
                &id_raw,
                -32601,
                &format!("method not found: {other}"),
            ));
        }
    };

    Some(json_rpc_result(&id_raw, &result))
}

/// Runs the stdio JSON-RPC 2.0 loop until `stdin` reaches EOF.
pub fn run_stdio<F>(mut dispatch: F) -> Result<(), String>
where
    F: FnMut(ToolRequest<'_>) -> Result<String, String>,
{
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if let Some(response) = handle_request_line(&line, &mut dispatch) {
            writeln!(out, "{response}").map_err(|error| error.to_string())?;
            out.flush().map_err(|error| error.to_string())?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_dispatch(req: ToolRequest<'_>) -> Result<String, String> {
        match req {
            ToolRequest::ListMonitors => Ok("[{\"id\":\"eDP-1\"}]".into()),
            ToolRequest::CaptureFull { output, clipboard } => Ok(format!(
                "full:{:?}:{clipboard}",
                output.unwrap_or("default")
            )),
            ToolRequest::CaptureRegion {
                region,
                output,
                clipboard,
            } => Ok(format!(
                "region:{},{},{},{}:{}:{clipboard}",
                region.x,
                region.y,
                region.width,
                region.height,
                output.unwrap_or("default")
            )),
        }
    }

    #[test]
    fn handles_initialize_ping_and_notification() {
        let mut d = mock_dispatch;
        let init = handle_request_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            &mut d,
        )
        .expect("init response");
        assert!(init.contains("\"protocolVersion\":\"2024-11-05\""));
        assert!(init.contains("\"name\":\"flashshot\""));

        let ping = handle_request_line(r#"{"jsonrpc":"2.0","id":"abc","method":"ping"}"#, &mut d)
            .expect("ping response");
        assert_eq!(ping, r#"{"jsonrpc":"2.0","id":"abc","result":{}}"#);

        assert_eq!(
            handle_request_line(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                &mut d
            ),
            None
        );
    }

    #[test]
    fn lists_tools_and_dispatches_tool_calls() {
        let mut d = mock_dispatch;
        let list = handle_request_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &mut d)
            .expect("tools/list response");
        assert!(list.contains("\"name\":\"capture_full\""));
        assert!(list.contains("\"name\":\"capture_region\""));
        assert!(list.contains("\"name\":\"list_monitors\""));

        let monitors = handle_request_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_monitors","arguments":{}}}"#,
            &mut d,
        )
        .expect("list_monitors response");
        assert!(monitors.contains("eDP-1"));
        assert!(monitors.contains("\"isError\":false"));

        let region = handle_request_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"capture_region","arguments":{"x":10,"y":20,"w":300,"h":200,"clipboard":true}}}"#,
            &mut d,
        )
        .expect("capture_region response");
        assert!(region.contains("region:10,20,300,200:default:true"));
    }

    #[test]
    fn returns_errors_for_invalid_json_and_unknown_methods() {
        let mut d = mock_dispatch;
        let parse_err = handle_request_line("{not-json", &mut d).expect("parse error");
        assert!(parse_err.contains("-32700"));

        let unknown = handle_request_line(r#"{"jsonrpc":"2.0","id":9,"method":"bogus"}"#, &mut d)
            .expect("unknown method");
        assert!(unknown.contains("-32601"));

        let bad_region = handle_request_line(
            r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"capture_region","arguments":{"x":0,"y":0,"w":0,"h":10}}}"#,
            &mut d,
        )
        .expect("invalid region");
        assert!(bad_region.contains("-32602"));
    }
}
