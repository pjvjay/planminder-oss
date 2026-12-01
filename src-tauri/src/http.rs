//! One small way to make an HTTPS request, shared by sign-in (oauth.rs) and
//! calendar sync (calendars.rs).
//!
//! Requests go through the system's `curl`, which follows the system's
//! certificates and proxy settings. The whole request, including any key or
//! token in its headers or body, is written to curl's standard input as a
//! config file, so nothing secret is visible in the process list and nothing
//! touches the disk.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

const TIMEOUT_SECONDS: u32 = 45;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

/// Sends one request. Behind a trait so the tests need no network.
pub trait Transport: Send + Sync {
    fn send(&self, method: Method, url: &str, headers: &[(&str, String)], body: Option<&str>) -> Result<Reply, String>;

    fn post(&self, url: &str, headers: &[(&str, String)], body: &str) -> Result<Reply, String> {
        self.send(Method::Post, url, headers, Some(body))
    }

    fn get(&self, url: &str, headers: &[(&str, String)]) -> Result<Reply, String> {
        self.send(Method::Get, url, headers, None)
    }
}

/// Requests through the system's curl, each allowed 45 seconds.
pub struct Curl;

impl Curl {
    /// A value in curl's config-file syntax.
    pub(crate) fn quoted(value: &str) -> String {
        let mut out = String::with_capacity(value.len() + 2);
        out.push('"');
        for c in value.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    pub(crate) fn config(
        method: Method,
        url: &str,
        headers: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<String, String> {
        if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1:")) {
            // Plain http is only ever a test server on this computer.
            return Err("only https addresses are requested".into());
        }
        let body_len = body.map_or(0, str::len);
        let mut config = String::with_capacity(body_len + body_len / 8 + 512);
        config.push_str(&format!("url = {}\n", Self::quoted(url)));
        config.push_str(match method {
            Method::Get => "request = \"GET\"\n",
            Method::Post => "request = \"POST\"\n",
        });
        config.push_str("silent\nshow-error\n");
        config.push_str(&format!("max-time = {TIMEOUT_SECONDS}\n"));
        // Without this curl waits a second for "100 Continue" before a large body.
        config.push_str("header = \"Expect:\"\n");
        for (name, value) in headers {
            if value.chars().any(char::is_control) || name.chars().any(|c| c.is_control() || c == ':') {
                return Err("a request header holds a character that is not allowed".into());
            }
            config.push_str(&format!("header = {}\n", Self::quoted(&format!("{name}: {value}"))));
        }
        if let Some(body) = body {
            config.push_str(&format!("data-binary = {}\n", Self::quoted(body)));
        }
        // The status code follows the response body on a line of its own.
        config.push_str("write-out = \"\\n%{http_code}\"\n");
        Ok(config)
    }
}

impl Transport for Curl {
    fn send(&self, method: Method, url: &str, headers: &[(&str, String)], body: Option<&str>) -> Result<Reply, String> {
        run_curl(Curl::config(method, url, headers, body)?)
    }
}

/// Runs curl with a whole request on its standard input.
fn run_curl(config: String) -> Result<Reply, String> {
    let program = if cfg!(target_os = "macos") { "/usr/bin/curl" } else { "curl" };
    // -q first: the user's ~/.curlrc must not add options to this request.
    let mut child = Command::new(program)
        .args(["-q", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl could not be started ({e})"))?;
    let mut stdin = child.stdin.take().ok_or("curl has no input")?;
    let writer = std::thread::spawn(move || stdin.write_all(config.as_bytes()));
    let mut stderr = child.stderr.take().ok_or("curl has no error output")?;
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let mut output = Vec::new();
    child
        .stdout
        .take()
        .ok_or("curl has no output")?
        .read_to_end(&mut output)
        .map_err(|e| format!("curl's answer could not be read ({e})"))?;
    let status = child.wait().map_err(|e| format!("curl failed ({e})"))?;
    let _ = writer.join();
    let error_text = errors.join().unwrap_or_default();
    if !status.success() {
        let first_line = error_text.lines().next().unwrap_or("no details").trim().to_string();
        return Err(format!("the request did not get through ({first_line})"));
    }
    let split = output.iter().rposition(|b| *b == b'\n').ok_or("curl's answer had no status line")?;
    let code = std::str::from_utf8(&output[split + 1..])
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .ok_or("curl's answer had no status code")?;
    output.truncate(split);
    Ok(Reply { status: code, body: output })
}

#[cfg(test)]
pub mod testing {
    //! A stand-in HTTP server on a local port, and a transport that answers
    //! from a closure, for tests in this and other modules.
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Debug)]
    pub struct Seen {
        pub method: Method,
        pub url: String,
        pub headers: Vec<(String, String)>,
        pub body: String,
    }

    impl Seen {
        pub fn header(&self, name: &str) -> Option<&str> {
            self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
        }
    }

    type Handler = dyn Fn(&Seen) -> (u16, String) + Send + Sync;

    /// Answers every request from `handler` and records what was sent.
    pub struct Scripted {
        handler: Box<Handler>,
        pub seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Scripted {
        pub fn new(handler: impl Fn(&Seen) -> (u16, String) + Send + Sync + 'static) -> Scripted {
            Scripted { handler: Box::new(handler), seen: Arc::default() }
        }
    }

    impl Transport for Scripted {
        fn send(&self, method: Method, url: &str, headers: &[(&str, String)], body: Option<&str>) -> Result<Reply, String> {
            let seen = Seen {
                method,
                url: url.to_string(),
                headers: headers.iter().map(|(n, v)| (n.to_string(), v.clone())).collect(),
                body: body.unwrap_or("").to_string(),
            };
            let (status, body) = (self.handler)(&seen);
            self.seen.lock().unwrap().push(seen);
            Ok(Reply { status, body: body.into_bytes() })
        }
    }

    /// A one-request HTTP server on a free local port. Returns its URL and a
    /// handle that yields the request it received (head, body).
    pub fn local_server(
        status_line: &'static str,
        reply: &'static str,
    ) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut data = Vec::new();
            let mut buffer = [0u8; 65536];
            let (head_end, length) = loop {
                let n = stream.read(&mut buffer).unwrap();
                assert!(n > 0, "connection closed before the request head");
                data.extend_from_slice(&buffer[..n]);
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).to_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .map(|v| v.trim().parse().unwrap())
                        .unwrap_or(0);
                    break (end, length);
                }
            };
            while data.len() < head_end + 4 + length {
                let n = stream.read(&mut buffer).unwrap();
                assert!(n > 0, "connection closed before the whole body");
                data.extend_from_slice(&buffer[..n]);
            }
            let head = String::from_utf8_lossy(&data[..head_end]).to_string();
            let body = data[head_end + 4..].to_vec();
            let response = format!(
                "HTTP/1.1 {status_line}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            (head, body)
        });
        (url, handle)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::local_server;
    use super::*;
    use serde_json::{json, Value};

    const FAKE_KEY: &str = "sk-test-not-a-real-key";

    #[test]
    fn config_values_are_escaped() {
        assert_eq!(Curl::quoted(r#"a "b" \ c"#), r#""a \"b\" \\ c""#);
        assert_eq!(Curl::quoted("line\nbreak\ttab"), r#""line\nbreak\ttab""#);
        // A key with a line break could add a header of its own; it is refused.
        assert!(Curl::config(Method::Post, "https://x", &[("x-api-key", "abc\nx-evil: 1".into())], Some("{}")).is_err());
        let config = Curl::config(Method::Post, "https://x", &[("x-api-key", "abc".into())], Some("{}")).unwrap();
        assert!(config.contains("header = \"x-api-key: abc\"\n"));
        assert!(config.contains("data-binary = \"{}\"\n"));
        let get = Curl::config(Method::Get, "https://x/y?z=1", &[], None).unwrap();
        assert!(get.contains("request = \"GET\"\n") && !get.contains("data-binary"));
    }

    #[test]
    fn only_https_or_a_local_test_server_is_ever_requested() {
        for bad in ["http://example.com/x", "file:///etc/passwd", "ftp://x", "http://localhost.evil.com/", "http://127.0.0.1.evil.com/"] {
            assert!(Curl::config(Method::Get, bad, &[], None).is_err(), "{bad}");
        }
        assert!(Curl::config(Method::Get, "http://127.0.0.1:8080/x", &[], None).is_ok());
        assert!(Curl::config(Method::Get, "https://graph.microsoft.com/v1.0/me", &[], None).is_ok());
    }

    #[test]
    fn a_large_request_arrives_intact_and_the_status_is_reported() {
        // Quotes, backslashes, line breaks and non-ASCII text, plus 600 kB.
        let tricky = "He said \"hi\" \\ C:\\path\nnew line\ttab é 日本 🙂";
        let body = json!({ "note": tricky, "data": "A".repeat(600_000) }).to_string();
        let (url, server) = local_server("200 OK", r#"{"ok":true,"text":"line1\nline2"}"#);
        let headers = [("content-type", "application/json".to_string()), ("x-api-key", FAKE_KEY.to_string())];
        let reply = Curl.post(&format!("{url}/v1/messages"), &headers, &body).unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(String::from_utf8(reply.body).unwrap(), r#"{"ok":true,"text":"line1\nline2"}"#);

        let (head, received) = server.join().unwrap();
        assert!(head.starts_with("POST /v1/messages"), "{head}");
        assert!(head.to_lowercase().contains(&format!("x-api-key: {FAKE_KEY}")), "{head}");
        assert!(!head.to_lowercase().contains("expect:"), "{head}");
        let received: Value = serde_json::from_slice(&received).unwrap();
        assert_eq!(received["note"], tricky);
        assert_eq!(received["data"].as_str().unwrap().len(), 600_000);
    }

    #[test]
    fn a_get_carries_its_query_and_headers() {
        let (url, server) = local_server("200 OK", r#"{"items":[]}"#);
        let reply = Curl
            .get(&format!("{url}/calendar/v3/events?timeMin=2026-11-24T00%3A00%3A00Z&x=a%20b"), &[("authorization", "Bearer abc".into())])
            .unwrap();
        assert!(reply.ok());
        assert_eq!(reply.json()["items"], json!([]));
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("GET /calendar/v3/events?timeMin=2026-11-24T00%3A00%3A00Z&x=a%20b "), "{head}");
        assert!(head.to_lowercase().contains("authorization: bearer abc"));
        assert!(body.is_empty());
    }

    #[test]
    fn an_error_status_and_an_unreachable_server_are_told_apart() {
        let (url, server) = local_server("401 Unauthorized", r#"{"error":"invalid_client"}"#);
        let reply = Curl.post(&url, &[], "{}").unwrap();
        server.join().unwrap();
        assert_eq!(reply.status, 401);
        assert!(!reply.ok());

        // Nothing listens on this port.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let error = Curl.post(&format!("http://{closed}/x"), &[], "{}").err().unwrap();
        assert!(error.starts_with("the request did not get through"), "{error}");
    }
}
