//! Signing in to Google and Microsoft, the way a desktop app should
//! (OAuth 2.0 authorization code with PKCE, RFC 8252):
//!
//! 1. PlanMinder opens the provider's own sign-in page in the user's browser.
//!    The user signs in there; PlanMinder never sees a password.
//! 2. The browser comes back to a listener on this computer
//!    (`http://127.0.0.1:<port>` for Google, `http://localhost:<port>` for
//!    Microsoft) with a one-time code.
//! 3. The code is exchanged for tokens. The refresh token goes straight into
//!    the keychain; access tokens are kept in memory only.
//!
//! The app registrations are the user's own: a Google "Desktop app" client
//! and a Microsoft Entra app with a "Mobile and desktop applications" redirect
//! of `http://localhost`. Only read access to calendars is asked for.

use crate::http::Transport;
use crate::model::Provider;
use crate::secrets::{Secrets, GOOGLE_CLIENT_SECRET};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};
use url::Url;

const GOOGLE_SCOPES: &str = "openid email \
https://www.googleapis.com/auth/calendar.calendarlist.readonly \
https://www.googleapis.com/auth/calendar.events.readonly";
const MICROSOFT_SCOPES: &str = "openid email offline_access Calendars.Read";

/// The keychain item that holds a provider's refresh token.
pub fn refresh_token_item(provider: Provider) -> &'static str {
    match provider {
        Provider::Google => "google-refresh-token",
        Provider::Microsoft => "microsoft-refresh-token",
    }
}

/// The user's app registration with one provider.
#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    pub provider: Provider,
    pub client_id: String,
    /// Microsoft only: the directory (tenant) ID, or `common`.
    pub tenant: String,
}

/// A provider's sign-in page and token service. Tests point these at a
/// stand-in on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
}

impl Client {
    pub fn endpoints(&self) -> Endpoints {
        match self.provider {
            Provider::Google => Endpoints {
                authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token: "https://oauth2.googleapis.com/token".into(),
            },
            Provider::Microsoft => {
                let base = format!("https://login.microsoftonline.com/{}/oauth2/v2.0", self.tenant);
                Endpoints { authorize: format!("{base}/authorize"), token: format!("{base}/token") }
            }
        }
    }

    fn scopes(&self) -> &'static str {
        match self.provider {
            Provider::Google => GOOGLE_SCOPES,
            Provider::Microsoft => MICROSOFT_SCOPES,
        }
    }

    /// Where the browser is sent back to. Google asks for the loopback IP
    /// address; Microsoft's portal only registers `http://localhost`, and
    /// ignores the port when matching it.
    fn redirect_uri(&self, port: u16) -> String {
        match self.provider {
            Provider::Google => format!("http://127.0.0.1:{port}"),
            Provider::Microsoft => format!("http://localhost:{port}"),
        }
    }

    /// The sign-in page address for one attempt.
    pub fn authorization_url(&self, endpoints: &Endpoints, redirect_uri: &str, state: &str, challenge: &str) -> Result<String, String> {
        let mut url = Url::parse(&endpoints.authorize).map_err(|_| "the sign-in address is not valid".to_string())?;
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("client_id", &self.client_id)
                .append_pair("response_type", "code")
                .append_pair("redirect_uri", redirect_uri)
                .append_pair("scope", self.scopes())
                .append_pair("state", state)
                .append_pair("code_challenge", challenge)
                .append_pair("code_challenge_method", "S256");
            match self.provider {
                // Makes sure a refresh token comes back even on a second sign-in.
                Provider::Google => query.append_pair("prompt", "consent"),
                Provider::Microsoft => query.append_pair("response_mode", "query").append_pair("prompt", "select_account"),
            };
        }
        Ok(url.into())
    }
}

fn base64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// An unguessable value for the `state` parameter and the PKCE verifier.
pub fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers are available ({e})"))?;
    Ok(base64url(&bytes))
}

/// The PKCE challenge that goes with a verifier (method S256).
pub fn challenge_for(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// Listens on this computer for the browser's return.
pub struct Listener {
    sockets: Vec<TcpListener>,
    pub port: u16,
}

impl Listener {
    /// A free port on the loopback addresses. `localhost` can mean either the
    /// IPv4 or the IPv6 one to a browser, so both are listened on when possible.
    pub fn bind() -> Result<Listener, String> {
        let v4 = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("could not listen for the browser's return ({e})"))?;
        let port = v4.local_addr().map_err(|e| e.to_string())?.port();
        let mut sockets = vec![v4];
        if let Ok(v6) = TcpListener::bind(("::1", port)) {
            sockets.push(v6);
        }
        for socket in &sockets {
            socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        }
        Ok(Listener { sockets, port })
    }

    /// Waits for the request that carries `state` and returns its code.
    /// Other requests (a favicon, a stray or forged one with another state)
    /// are answered and ignored, so they cannot end a real sign-in.
    pub fn wait_for_code(&self, state: &str, timeout: Duration) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            for socket in &self.sockets {
                let Ok((stream, _)) = socket.accept() else {
                    continue;
                };
                if let Some(outcome) = Self::answer(stream, state) {
                    return outcome;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("Sign-in was not finished in the browser in time.".into())
    }

    /// Reads one request. `Some` ends the wait: the code, or the provider's error.
    fn answer(mut stream: TcpStream, state: &str) -> Option<Result<String, String>> {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buffer = [0u8; 8192];
        let mut request = Vec::new();
        while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 16384 {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => request.extend_from_slice(&buffer[..n]),
            }
        }
        let text = String::from_utf8_lossy(&request);
        let target = text.lines().next().and_then(|line| line.split_whitespace().nth(1)).unwrap_or("/");
        let params: Vec<(String, String)> = Url::parse(&format!("http://localhost{target}"))
            .map(|url| url.query_pairs().into_owned().collect())
            .unwrap_or_default();
        let get = |name: &str| params.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());

        let (status, page, outcome) = if get("state").as_deref() != Some(state) {
            ("404 Not Found", "Nothing to see here.".to_string(), None)
        } else if let Some(error) = get("error") {
            let detail = get("error_description").unwrap_or_default();
            let message = format!("The sign-in was not completed ({error}). {detail}").trim().to_string();
            ("200 OK", format!("PlanMinder was not connected. {}", escape_html(&message)), Some(Err(message)))
        } else if let Some(code) = get("code").filter(|c| !c.is_empty()) {
            ("200 OK", "PlanMinder is connected. You can close this tab.".to_string(), Some(Ok(code)))
        } else {
            ("400 Bad Request", "This address is only for finishing a sign-in.".to_string(), None)
        };
        let body = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>PlanMinder</title>\
             <body style=\"font: 16px -apple-system, sans-serif; margin: 15vh auto; max-width: 30em; text-align: center\">\
             <p>{page}</p></body>"
        );
        let _ = stream.write_all(
            format!(
                "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        );
        outcome
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// What a token request gives back.
#[derive(Clone, PartialEq)]
pub struct Tokens {
    pub access_token: String,
    /// Seconds the access token is good for.
    pub expires_in: i64,
    /// Present on sign-in; on a refresh only when the provider replaces it.
    pub refresh_token: Option<String>,
    /// The signed-in account, from the identity token, for display.
    pub email: Option<String>,
}

// Written by hand so that a token can never end up in a log line.
impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens")
            .field("expires_in", &self.expires_in)
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("email", &self.email)
            .finish()
    }
}

#[derive(Debug, PartialEq)]
pub enum TokenError {
    /// The stored sign-in is no longer accepted; the user has to connect again.
    SignInAgain(String),
    Other(String),
}

impl TokenError {
    pub fn message(&self) -> &str {
        match self {
            TokenError::SignInAgain(message) | TokenError::Other(message) => message,
        }
    }
}

/// The e-mail address in an identity token. The token came straight from the
/// provider over TLS and is used only as a label, so its signature is not checked.
fn email_from(id_token: &str) -> Option<String> {
    let payload = id_token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    ["email", "preferred_username", "upn"]
        .iter()
        .find_map(|claim| claims[*claim].as_str())
        .map(|email| email.chars().filter(|c| !c.is_control()).take(200).collect())
}

fn token_request(
    transport: &dyn Transport,
    endpoints: &Endpoints,
    client: &Client,
    secrets: &dyn Secrets,
    fields: &[(&str, &str)],
) -> Result<Tokens, TokenError> {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("client_id", &client.client_id);
    for (name, value) in fields {
        form.append_pair(name, value);
    }
    match client.provider {
        // A Google "Desktop app" client comes with a secret. Google does not
        // treat it as confidential, and sends it along when one is stored.
        Provider::Google => {
            if let Some(secret) = secrets.read(GOOGLE_CLIENT_SECRET) {
                form.append_pair("client_secret", &secret);
            }
        }
        // A desktop app is a public client for Microsoft: no secret.
        Provider::Microsoft => {
            form.append_pair("scope", client.scopes());
        }
    }
    let body = form.finish();
    let headers = [("content-type", "application/x-www-form-urlencoded".to_string())];
    let reply = transport.post(&endpoints.token, &headers, &body).map_err(TokenError::Other)?;
    let json = reply.json();
    if !reply.ok() {
        let code = json["error"].as_str().unwrap_or("");
        let detail: String = json["error_description"].as_str().unwrap_or("").lines().next().unwrap_or("").chars().take(200).collect();
        let who = client.provider.label();
        return Err(match code {
            "invalid_grant" => TokenError::SignInAgain(format!("{who} no longer accepts the saved sign-in. Connect again.")),
            "invalid_client" | "unauthorized_client" => TokenError::Other(
                match client.provider {
                    Provider::Google => format!(
                        "{who} did not accept the client. Check the client ID, and that the client secret is in the keychain. {detail}"
                    ),
                    Provider::Microsoft => format!(
                        "{who} did not accept the app registration. Check the client ID and tenant, and that the redirect is under \"Mobile and desktop applications\". {detail}"
                    ),
                }
                .trim()
                .to_string(),
            ),
            _ => {
                let mut message = format!("{who} answered with error {}", reply.status);
                if !code.is_empty() {
                    message.push_str(&format!(" ({code})"));
                }
                message.push('.');
                if !detail.is_empty() {
                    message.push(' ');
                    message.push_str(&detail);
                }
                TokenError::Other(message)
            }
        });
    }
    let access_token = json["access_token"].as_str().unwrap_or("").to_string();
    if access_token.is_empty() {
        return Err(TokenError::Other(format!("{} sent no access token.", client.provider.label())));
    }
    Ok(Tokens {
        access_token,
        expires_in: json["expires_in"].as_i64().unwrap_or(3000),
        refresh_token: json["refresh_token"].as_str().filter(|t| !t.is_empty()).map(str::to_string),
        email: json["id_token"].as_str().and_then(email_from),
    })
}

/// What a sign-in or a token refresh needs from outside.
pub struct Deps<'a> {
    pub transport: &'a dyn Transport,
    pub secrets: &'a dyn Secrets,
}

/// Runs one sign-in from start to finish. `open_browser` is given the sign-in
/// page's address. On success the refresh token is in the keychain and the
/// account's e-mail address (possibly empty) is returned with the tokens.
pub fn sign_in(
    client: &Client,
    endpoints: &Endpoints,
    deps: &Deps,
    open_browser: &dyn Fn(&str) -> Result<(), String>,
    timeout: Duration,
) -> Result<Tokens, String> {
    if client.client_id.is_empty() {
        return Err(format!("Enter the {} client ID first.", client.provider.label()));
    }
    let listener = Listener::bind()?;
    let redirect_uri = client.redirect_uri(listener.port);
    let state = random_token()?;
    let verifier = random_token()?;
    let url = client.authorization_url(endpoints, &redirect_uri, &state, &challenge_for(&verifier))?;
    open_browser(&url)?;
    let code = listener.wait_for_code(&state, timeout)?;
    let tokens = token_request(
        deps.transport,
        endpoints,
        client,
        deps.secrets,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", &verifier),
        ],
    )
    .map_err(|e| e.message().to_string())?;
    let refresh = tokens
        .refresh_token
        .as_deref()
        .ok_or_else(|| format!("{} sent no long-lived sign-in. Remove PlanMinder's access in your account and connect again.", client.provider.label()))?;
    deps.secrets.write(refresh_token_item(client.provider), refresh)?;
    Ok(tokens)
}

/// A fresh access token from the refresh token in the keychain. If the
/// provider hands out a new refresh token, it replaces the old one.
pub fn refresh(client: &Client, endpoints: &Endpoints, deps: &Deps) -> Result<Tokens, TokenError> {
    let item = refresh_token_item(client.provider);
    let stored = deps
        .secrets
        .read(item)
        .ok_or_else(|| TokenError::SignInAgain(format!("{} is not connected.", client.provider.label())))?;
    let tokens = token_request(
        deps.transport,
        endpoints,
        client,
        deps.secrets,
        &[("grant_type", "refresh_token"), ("refresh_token", &stored)],
    )?;
    if let Some(replacement) = tokens.refresh_token.as_deref().filter(|t| *t != stored) {
        deps.secrets.write(item, replacement).map_err(TokenError::Other)?;
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::Scripted;
    use crate::http::Method;
    use crate::secrets::testing::InMemory;
    use serde_json::json;
    use std::collections::HashMap;

    fn google() -> Client {
        Client { provider: Provider::Google, client_id: "1234-abc.apps.googleusercontent.com".into(), tenant: String::new() }
    }

    fn microsoft() -> Client {
        Client {
            provider: Provider::Microsoft,
            client_id: "00000000-1111-2222-3333-444444444444".into(),
            tenant: "5555aaaa-0000-0000-0000-000000000000".into(),
        }
    }

    fn query(url: &str) -> HashMap<String, String> {
        Url::parse(url).unwrap().query_pairs().into_owned().collect()
    }

    fn form(body: &str) -> HashMap<String, String> {
        url::form_urlencoded::parse(body.as_bytes()).into_owned().collect()
    }

    /// An identity token whose payload carries `claims` (unsigned; a label only).
    fn id_token(claims: serde_json::Value) -> String {
        format!("e30.{}.sig", base64url(claims.to_string().as_bytes()))
    }

    /// Plays the browser: "signs in" and calls the return address with `reply`.
    fn browser(reply: impl Fn(&HashMap<String, String>) -> String + Send + Sync + 'static) -> impl Fn(&str) -> Result<(), String> {
        move |url: &str| {
            let asked = query(url);
            let target = format!("{}/?{}", asked["redirect_uri"], reply(&asked));
            std::thread::spawn(move || {
                let url = Url::parse(&target).unwrap();
                let mut stream = TcpStream::connect(("127.0.0.1", url.port().unwrap())).unwrap();
                let path = format!("{}?{}", url.path(), url.query().unwrap_or(""));
                stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n\r\n").as_bytes()).unwrap();
                let mut page = String::new();
                let _ = stream.read_to_string(&mut page);
            });
            Ok(())
        }
    }

    #[test]
    fn the_pkce_challenge_matches_the_published_example() {
        // RFC 7636, appendix B.
        assert_eq!(challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let (a, b) = (random_token().unwrap(), random_token().unwrap());
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn the_google_sign_in_page_is_asked_for_read_only_calendar_access() {
        let client = google();
        let endpoints = client.endpoints();
        assert_eq!(endpoints.token, "https://oauth2.googleapis.com/token");
        let url = client.authorization_url(&endpoints, "http://127.0.0.1:53124", "st4te", "ch4llenge").unwrap();
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        let q = query(&url);
        assert_eq!(q["client_id"], "1234-abc.apps.googleusercontent.com");
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:53124");
        assert_eq!(q["state"], "st4te");
        assert_eq!(q["code_challenge"], "ch4llenge");
        assert_eq!(q["code_challenge_method"], "S256");
        let scopes: Vec<&str> = q["scope"].split(' ').collect();
        assert_eq!(
            scopes,
            [
                "openid",
                "email",
                "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
                "https://www.googleapis.com/auth/calendar.events.readonly"
            ]
        );
        assert!(!url.contains("client_secret"));
    }

    #[test]
    fn the_microsoft_sign_in_page_uses_the_tenant_and_localhost() {
        let client = microsoft();
        let endpoints = client.endpoints();
        assert_eq!(endpoints.token, "https://login.microsoftonline.com/5555aaaa-0000-0000-0000-000000000000/oauth2/v2.0/token");
        let url = client.authorization_url(&endpoints, &client.redirect_uri(40123), "s", "c").unwrap();
        assert!(url.starts_with("https://login.microsoftonline.com/5555aaaa-0000-0000-0000-000000000000/oauth2/v2.0/authorize?"));
        let q = query(&url);
        assert_eq!(q["redirect_uri"], "http://localhost:40123");
        assert_eq!(q["scope"], "openid email offline_access Calendars.Read");
        assert_eq!(q["response_mode"], "query");
        assert_eq!(q["code_challenge_method"], "S256");
    }

    #[test]
    fn a_whole_google_sign_in_ends_with_the_token_in_the_keychain() {
        let client = google();
        let endpoints = Endpoints { authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(), token: "https://token.test/token".into() };
        let secrets = InMemory::with(&[(GOOGLE_CLIENT_SECRET, "desktop-secret")]);
        let challenge_seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let transport = {
            let challenge_seen = challenge_seen.clone();
            Scripted::new(move |seen| {
                let f = form(&seen.body);
                // The service checks the verifier against the challenge from the sign-in page.
                if challenge_for(&f["code_verifier"]) != *challenge_seen.lock().unwrap() {
                    return (400, json!({ "error": "invalid_grant" }).to_string());
                }
                (
                    200,
                    json!({
                        "access_token": "access-1", "expires_in": 3599, "token_type": "Bearer",
                        "refresh_token": "refresh-1", "id_token": id_token(json!({ "email": "pat@example.com" }))
                    })
                    .to_string(),
                )
            })
        };
        let open = {
            let challenge_seen = challenge_seen.clone();
            browser(move |asked| {
                *challenge_seen.lock().unwrap() = asked["code_challenge"].clone();
                format!("state={}&code=one-time-code", asked["state"])
            })
        };

        let deps = Deps { transport: &transport, secrets: &secrets };
        let tokens = sign_in(&client, &endpoints, &deps, &open, Duration::from_secs(10)).unwrap();
        assert_eq!(tokens.email.as_deref(), Some("pat@example.com"));
        assert_eq!(tokens.access_token, "access-1");
        assert_eq!(secrets.read("google-refresh-token").as_deref(), Some("refresh-1"));

        let seen = transport.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].method, Method::Post);
        assert_eq!(seen[0].url, "https://token.test/token");
        assert_eq!(seen[0].header("content-type"), Some("application/x-www-form-urlencoded"));
        let f = form(&seen[0].body);
        assert_eq!(f["grant_type"], "authorization_code");
        assert_eq!(f["code"], "one-time-code");
        assert_eq!(f["client_id"], "1234-abc.apps.googleusercontent.com");
        assert_eq!(f["client_secret"], "desktop-secret");
        assert!(f["redirect_uri"].starts_with("http://127.0.0.1:"));
        // Nothing secret is in the debug form of the result.
        let debug = format!("{tokens:?}");
        assert!(!debug.contains("access-1") && !debug.contains("refresh-1"), "{debug}");
    }

    #[test]
    fn a_microsoft_sign_in_sends_no_secret_and_reads_the_account_name() {
        let client = microsoft();
        let endpoints = Endpoints { authorize: "https://login.test/authorize".into(), token: "https://login.test/token".into() };
        let secrets = InMemory::with(&[(GOOGLE_CLIENT_SECRET, "must-not-be-sent-to-microsoft")]);
        let transport = Scripted::new(|_| {
            (
                200,
                json!({
                    "access_token": "ms-access", "expires_in": 3599, "refresh_token": "ms-refresh",
                    "id_token": id_token(json!({ "preferred_username": "pat@contoso.com" }))
                })
                .to_string(),
            )
        });
        let open = browser(|asked| format!("code=abc&state={}", asked["state"]));
        let tokens = sign_in(&client, &endpoints, &Deps { transport: &transport, secrets: &secrets }, &open, Duration::from_secs(10)).unwrap();
        assert_eq!(tokens.email.as_deref(), Some("pat@contoso.com"));
        assert_eq!(secrets.read("microsoft-refresh-token").as_deref(), Some("ms-refresh"));
        let seen = transport.seen.lock().unwrap();
        let f = form(&seen[0].body);
        assert!(!f.contains_key("client_secret"));
        assert_eq!(f["scope"], "openid email offline_access Calendars.Read");
        assert!(f["redirect_uri"].starts_with("http://localhost:"));
    }

    #[test]
    fn a_request_with_the_wrong_state_cannot_finish_a_sign_in() {
        let listener = Listener::bind().unwrap();
        let port = listener.port;
        let caller = std::thread::spawn(move || {
            let call = |path: &str| {
                let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n\r\n").as_bytes()).unwrap();
                let mut page = String::new();
                let _ = stream.read_to_string(&mut page);
                page
            };
            let forged = call("/?code=attacker-code&state=guess");
            let favicon = call("/favicon.ico");
            let real = call("/?state=real-state&code=real-code");
            (forged, favicon, real)
        });
        let code = listener.wait_for_code("real-state", Duration::from_secs(10)).unwrap();
        assert_eq!(code, "real-code");
        let (forged, favicon, real) = caller.join().unwrap();
        assert!(forged.starts_with("HTTP/1.1 404"), "{forged}");
        assert!(favicon.starts_with("HTTP/1.1 404"), "{favicon}");
        assert!(real.starts_with("HTTP/1.1 200") && real.contains("PlanMinder is connected"), "{real}");
    }

    #[test]
    fn a_refused_or_abandoned_sign_in_is_reported() {
        let client = microsoft();
        let endpoints = Endpoints { authorize: "https://login.test/authorize".into(), token: "https://login.test/token".into() };
        let secrets = InMemory::default();
        let transport = Scripted::new(|_| (500, String::new()));
        let deps = Deps { transport: &transport, secrets: &secrets };

        let refused = browser(|asked| format!("state={}&error=access_denied&error_description=The+user+%3Cb%3Edeclined%3C%2Fb%3E", asked["state"]));
        let error = sign_in(&client, &endpoints, &deps, &refused, Duration::from_secs(10)).unwrap_err();
        assert!(error.contains("access_denied") && error.contains("declined"), "{error}");

        let never_returns = |_: &str| Ok::<(), String>(());
        let error = sign_in(&client, &endpoints, &deps, &never_returns, Duration::from_millis(300)).unwrap_err();
        assert!(error.contains("not finished in the browser"), "{error}");

        let no_browser = |_: &str| Err("The browser could not be opened.".to_string());
        assert_eq!(sign_in(&client, &endpoints, &deps, &no_browser, Duration::from_secs(1)).unwrap_err(), "The browser could not be opened.");

        let mut unset = client.clone();
        unset.client_id.clear();
        assert!(sign_in(&unset, &endpoints, &deps, &never_returns, Duration::from_secs(1)).unwrap_err().contains("client ID"));
        assert!(transport.seen.lock().unwrap().is_empty());
        assert!(secrets.read("microsoft-refresh-token").is_none());
    }

    #[test]
    fn the_error_page_cannot_carry_markup() {
        assert_eq!(escape_html("<script>alert(\"x\")</script> & more"), "&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; more");
    }

    #[test]
    fn refreshing_uses_the_stored_token_and_keeps_a_replacement() {
        let client = microsoft();
        let endpoints = client.endpoints();
        let secrets = InMemory::with(&[("microsoft-refresh-token", "old-refresh")]);
        let transport = Scripted::new(|seen| {
            let f = form(&seen.body);
            assert_eq!(f["grant_type"], "refresh_token");
            assert_eq!(f["refresh_token"], "old-refresh");
            (200, json!({ "access_token": "a2", "expires_in": 3599, "refresh_token": "new-refresh" }).to_string())
        });
        let tokens = refresh(&client, &endpoints, &Deps { transport: &transport, secrets: &secrets }).unwrap();
        assert_eq!(tokens.access_token, "a2");
        assert_eq!(secrets.read("microsoft-refresh-token").as_deref(), Some("new-refresh"));

        // Google usually sends no new refresh token: the stored one stays.
        let client = google();
        let secrets = InMemory::with(&[("google-refresh-token", "g-refresh")]);
        let transport = Scripted::new(|_| (200, json!({ "access_token": "g2", "expires_in": 3599 }).to_string()));
        refresh(&client, &client.endpoints(), &Deps { transport: &transport, secrets: &secrets }).unwrap();
        assert_eq!(secrets.read("google-refresh-token").as_deref(), Some("g-refresh"));
        assert!(!form(&transport.seen.lock().unwrap()[0].body).contains_key("client_secret"));
    }

    #[test]
    fn token_errors_say_what_to_do() {
        let client = google();
        let endpoints = client.endpoints();
        let none = InMemory::default();
        let transport = Scripted::new(|_| (500, String::new()));
        let not_connected = refresh(&client, &endpoints, &Deps { transport: &transport, secrets: &none }).unwrap_err();
        assert_eq!(not_connected, TokenError::SignInAgain("Google is not connected.".into()));
        assert!(transport.seen.lock().unwrap().is_empty());

        let secrets = InMemory::with(&[("google-refresh-token", "revoked")]);
        let revoked = Scripted::new(|_| (400, json!({ "error": "invalid_grant", "error_description": "Token has been expired or revoked." }).to_string()));
        let error = refresh(&client, &endpoints, &Deps { transport: &revoked, secrets: &secrets }).unwrap_err();
        assert!(matches!(error, TokenError::SignInAgain(_)), "{error:?}");

        let bad_client = Scripted::new(|_| (401, json!({ "error": "invalid_client", "error_description": "client_secret is missing." }).to_string()));
        let error = refresh(&client, &endpoints, &Deps { transport: &bad_client, secrets: &secrets }).unwrap_err();
        assert!(error.message().contains("client secret is in the keychain") && error.message().contains("client_secret is missing"), "{error:?}");

        let down = Scripted::new(|_| (503, "<html>busy</html>".to_string()));
        let error = refresh(&client, &endpoints, &Deps { transport: &down, secrets: &secrets }).unwrap_err();
        assert_eq!(error, TokenError::Other("Google answered with error 503.".into()));
        // The saved sign-in is kept through a passing failure.
        assert_eq!(secrets.read("google-refresh-token").as_deref(), Some("revoked"));
    }

    #[test]
    fn the_account_name_comes_from_the_identity_token() {
        assert_eq!(email_from(&id_token(json!({ "email": "a@b.c", "preferred_username": "x" }))).as_deref(), Some("a@b.c"));
        assert_eq!(email_from(&id_token(json!({ "upn": "u@contoso.com" }))).as_deref(), Some("u@contoso.com"));
        assert_eq!(email_from(&id_token(json!({ "sub": "123" }))), None);
        assert_eq!(email_from("not-a-token"), None);
    }
}
