//! Signing in to a server through the browser: discovery, registration, PKCE and refresh.
//! Ported from Tinycast (AGPL-3.0): Features/MCP/Model/MCPOAuth*.swift, Features/MCP/Service/MCPOAuth*.swift
use super::client;
use crate::{
    connection::{validate_url, with_path},
    http::{self, Headers},
    types::*,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};
use url::Url;

pub const PORT: u16 = 4962;
const INVALID: &str = "The server's OAuth metadata is invalid.";
const BAD_CALLBACK: &str = "The sign-in response could not be verified.";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Credentials {
    pub client_id: String,
    pub client_secret: String,
    pub registration: Option<Registration>,
    pub token: Option<Token>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registration {
    pub resource: String,
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub token_endpoint: String,
    pub auth_method: String,
    pub redirect_uri: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub access: String,
    pub refresh: Option<String>,
    /// Milliseconds since 1970.
    pub expires: Option<i64>,
}

impl Token {
    pub fn needs_refresh(&self, now: i64) -> bool {
        self.expires.is_some_and(|e| e - now <= 60_000)
    }
}

#[derive(Deserialize)]
struct Protected {
    resource: String,
    authorization_servers: Vec<String>,
    scopes_supported: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Metadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    scopes_supported: Vec<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

struct Discovery {
    resource: String,
    metadata: Metadata,
    scope: Option<String>,
}

pub fn endpoint(value: &str) -> Result<Url, String> {
    validate_url(value).ok().filter(|u| u.username().is_empty() && u.password().is_none() && u.fragment().is_none()).ok_or(INVALID.into())
}

/// The address a token is for, spelled one way.
pub fn resource(url: &str) -> Result<String, String> {
    let url = endpoint(url)?;
    let text = url.to_string();
    Ok(if url.path() == "/" && url.query().is_none() { text.trim_end_matches('/').into() } else { text })
}

fn covers(parent: &str, child: &str) -> bool {
    let (Ok(p), Ok(c)) = (endpoint(parent), endpoint(child)) else { return false };
    let dir = |u: &Url| format!("{}/", u.path().trim_end_matches('/'));
    p.origin() == c.origin() && (p.query().is_none() || p.query() == c.query()) && dir(&c).starts_with(&dir(&p))
}

fn well_known(value: &str, suffixes: &[&str], tail: Option<&str>) -> Result<Vec<String>, String> {
    let mut url = endpoint(value)?;
    url.set_query(None);
    let path = url.path().trim_end_matches('/').to_string();
    let mut out: Vec<String> = suffixes.iter().map(|s| with_path(&url, &format!("/.well-known/{s}{path}"))).collect();
    if !path.is_empty() {
        out.push(match tail {
            Some(t) => with_path(&url, &format!("{path}/.well-known/{t}")),
            None => with_path(&url, &format!("/.well-known/{}", suffixes[0])),
        });
    }
    Ok(out)
}

/// The fields of a `WWW-Authenticate: Bearer` header.
fn challenge(header: Option<&str>) -> HashMap<String, String> {
    let header = clip(header.unwrap_or(""), 16_384);
    let bearer = regex::Regex::new(r"(?i)(?:^|,)\s*bearer\s+").unwrap();
    let field = regex::Regex::new(r#"^\s*,?\s*([A-Za-z0-9_-]+)\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^\s,"]+))"#).unwrap();
    let mut out = HashMap::new();
    let Some(m) = bearer.find(header) else { return out };
    let mut rest = &header[m.end()..];
    while let Some(c) = field.captures(rest) {
        let quoted = c.get(2).map(|q| regex::Regex::new(r"\\(.)").unwrap().replace_all(q.as_str(), "$1").into_owned());
        let value = quoted.unwrap_or_else(|| c.get(3).map_or("", |v| v.as_str()).into());
        if out.insert(c[1].to_lowercase(), value).is_some() {
            return HashMap::new();
        }
        rest = &rest[c.get(0).unwrap().end()..];
    }
    out
}

fn send(url: &str, headers: Headers, body: Option<Vec<u8>>, cancel: &Cancel) -> Result<http::Reply, String> {
    let url = endpoint(url)?;
    http::fetch(url.as_str(), headers, body, Duration::from_secs(30), 1 << 20, cancel)
}

fn accept_json() -> Headers {
    vec![("Accept".into(), "application/json".into())]
}

fn document<T: DeserializeOwned>(urls: Vec<String>, cancel: &Cancel) -> Result<T, String> {
    for url in urls {
        let reply = send(&url, accept_json(), None, cancel)?;
        if reply.ok() {
            return serde_json::from_slice(&reply.body).map_err(|_| INVALID.into());
        }
        if !matches!(reply.status, 404 | 405) {
            break;
        }
    }
    Err(INVALID.into())
}

fn discover(url: &str, cancel: &Cancel) -> Result<Discovery, String> {
    let resource = resource(url)?;
    let probe = client::probe(url, cancel)?;
    let challenge = challenge(probe.header("www-authenticate"));
    let places = match challenge.get("resource_metadata") {
        Some(u) => vec![u.clone()],
        None => well_known(&resource, &["oauth-protected-resource"], None)?,
    };
    let protected: Protected = document(places, cancel)?;
    let issuer = protected.authorization_servers.first().ok_or(INVALID)?;
    if !covers(&protected.resource, &resource) {
        return Err(INVALID.into());
    }
    let places = well_known(issuer, &["oauth-authorization-server", "openid-configuration"], Some("openid-configuration"))?;
    let metadata: Metadata = document(places, cancel)?;
    if metadata.issuer.trim_end_matches('/') != issuer.trim_end_matches('/') {
        return Err(INVALID.into());
    }
    if !metadata.code_challenge_methods_supported.iter().any(|m| m == "S256") {
        return Err("The authorization server must advertise PKCE S256 support.".into());
    }
    for e in [Some(&metadata.authorization_endpoint), Some(&metadata.token_endpoint), metadata.registration_endpoint.as_ref()] {
        e.map(|e| endpoint(e)).transpose()?;
    }
    let mut scopes: Vec<String> = match challenge.get("scope") {
        Some(s) => s.split_whitespace().map(Into::into).collect(),
        None => protected.scopes_supported.unwrap_or_default(),
    };
    if metadata.scopes_supported.iter().any(|s| s == "offline_access") && !scopes.iter().any(|s| s == "offline_access") {
        scopes.push("offline_access".into());
    }
    Ok(Discovery { resource, metadata, scope: (!scopes.is_empty()).then(|| scopes.join(" ")) })
}

fn register(d: &Discovery, c: &Credentials, redirect: &str, cancel: &Cancel) -> Result<Registration, String> {
    let m = &d.metadata;
    let secret = non_empty(&c.client_secret).map(String::from);
    let own_id = non_empty(&c.client_id);
    if let Some(r) = &c.registration {
        let same = r.resource == d.resource && r.issuer == m.issuer && r.token_endpoint == m.token_endpoint && r.redirect_uri == redirect;
        if same && own_id.is_none_or(|id| id == r.client_id && r.client_secret == secret) {
            return Ok(r.clone());
        }
        if own_id.is_some() && r.issuer != m.issuer {
            return Err("The authorization server changed. Enter client credentials for the new server.".into());
        }
    }
    let make = |client_id: String, client_secret, auth_method: &str| Registration {
        resource: d.resource.clone(),
        issuer: m.issuer.clone(),
        client_id,
        client_secret,
        token_endpoint: m.token_endpoint.clone(),
        auth_method: auth_method.into(),
        redirect_uri: redirect.into(),
    };
    if let Some(id) = own_id {
        let basic = vec!["client_secret_basic".to_string()];
        let methods = m.token_endpoint_auth_methods_supported.as_ref().unwrap_or(&basic);
        let method = match &secret {
            None => "none",
            Some(_) => ["client_secret_basic", "client_secret_post"].into_iter().find(|x| methods.iter().any(|y| y == x)).ok_or(INVALID)?,
        };
        return Ok(make(id.into(), secret, method));
    }
    let to = m.registration_endpoint.as_ref().ok_or("Enter a registered client ID. This server cannot register Niwcast automatically.")?;
    let body = json!({
        "client_name": "Niwcast", "application_type": "native", "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none",
    });
    let mut headers = accept_json();
    headers.push(("Content-Type".into(), "application/json".into()));
    let failed = "Client registration failed. Enter a registered client ID and try again.";
    let reply = send(to, headers, Some(body.to_string().into_bytes()), cancel)?;
    let v: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    let method = v["token_endpoint_auth_method"].as_str().unwrap_or("none");
    match v["client_id"].as_str().and_then(non_empty) {
        Some(id) if reply.ok() && method == "none" => Ok(make(id.into(), v["client_secret"].as_str().map(Into::into), "none")),
        _ => Err(failed.into()),
    }
}

fn form(fields: &BTreeMap<&str, &str>) -> Vec<u8> {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish().into_bytes()
}

pub enum Grant<'a> {
    Code { code: &'a str, verifier: &'a str },
    Refresh(&'a str),
}

/// `Err(None)` means the grant was refused and only a new sign-in helps.
pub fn token(r: &Registration, grant: Grant, cancel: &Cancel) -> Result<Token, Option<String>> {
    let mut fields = BTreeMap::from([("client_id", r.client_id.as_str()), ("resource", &r.resource)]);
    let mut previous = None;
    match grant {
        Grant::Code { code, verifier } => fields.extend([
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", &r.redirect_uri),
        ]),
        Grant::Refresh(t) => {
            previous = Some(t.to_string());
            fields.extend([("grant_type", "refresh_token"), ("refresh_token", t)]);
        }
    }
    let mut headers = accept_json();
    headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
    if let Some(secret) = &r.client_secret {
        let escape = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
        match r.auth_method.as_str() {
            "client_secret_basic" => {
                let pair = format!("{}:{}", escape(&r.client_id), escape(secret));
                headers.push(("Authorization".into(), format!("Basic {}", STANDARD.encode(pair))));
            }
            "client_secret_post" => drop(fields.insert("client_secret", secret)),
            _ => {}
        }
    }
    let reply = send(&r.token_endpoint, headers, Some(form(&fields)), cancel).map_err(Some)?;
    match reply.status {
        200..=299 => {}
        400 | 401 => return Err(None),
        _ => return Err(Some("The OAuth request failed. Check the connection and try again.".into())),
    }
    let v: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    let access = v["access_token"].as_str().unwrap_or("");
    let bearer = v["token_type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("bearer"));
    if !bearer || access.is_empty() || !access.bytes().all(|b| b > 32 && b < 127) {
        return Err(Some("The authorization server did not return a usable bearer token.".into()));
    }
    Ok(Token {
        access: access.into(),
        refresh: v["refresh_token"].as_str().map(Into::into).or(previous),
        expires: v["expires_in"].as_f64().filter(|s| *s > 0.0).map(|s| now_ms() + (s * 1000.0) as i64),
    })
}

fn random() -> String {
    let bytes = [uuid::Uuid::new_v4().into_bytes(), uuid::Uuid::new_v4().into_bytes()].concat();
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

/// The whole sign-in. `open` shows the page in the person's browser. Takes up to five minutes.
pub fn sign_in(
    url: &str,
    credentials: &Credentials,
    port: u16,
    cancel: &Cancel,
    open: &dyn Fn(&str) -> Result<(), String>,
) -> Result<Credentials, String> {
    let d = discover(url, cancel)?;
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|_| format!("Sign-in could not open port {port} on this PC. Close the app using it and try again."))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let r = register(&d, credentials, &format!("http://127.0.0.1:{port}/callback"), cancel)?;
    let (verifier, state) = (random(), random());
    let mut page = endpoint(&d.metadata.authorization_endpoint)?;
    let ours = ["response_type", "client_id", "redirect_uri", "code_challenge", "code_challenge_method", "state", "resource", "scope"];
    let kept: Vec<(String, String)> = page.query_pairs().into_owned().filter(|(k, _)| !ours.contains(&k.as_str())).collect();
    page.query_pairs_mut()
        .clear()
        .extend_pairs(kept)
        .append_pair("response_type", "code")
        .append_pair("client_id", &r.client_id)
        .append_pair("redirect_uri", &r.redirect_uri)
        .append_pair("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)))
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state)
        .append_pair("resource", &r.resource)
        .extend_pairs(d.scope.iter().map(|s| ("scope", s)));
    open(page.as_str())?;
    let check = |target: &str| callback(target, &state, &r.issuer, d.metadata.authorization_response_iss_parameter_supported);
    let code = wait(&listener, &check, cancel)?;
    let token = token(&r, Grant::Code { code: &code, verifier: &verifier }, cancel)
        .map_err(|e| e.unwrap_or_else(|| "The server refused the sign-in. Try again.".into()))?;
    Ok(Credentials { registration: Some(r), token: Some(token), ..credentials.clone() })
}

enum Callback {
    Code(String),
    Denied,
    /// Not the answer to this sign-in. The real one may still come.
    Unrelated,
}

fn callback(target: &str, state: &str, issuer: &str, requires_issuer: bool) -> Callback {
    let Some(query) = target.strip_prefix("/callback?") else { return Callback::Unrelated };
    let mut fields = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()).into_owned() {
        if fields.insert(k, v).is_some() {
            return Callback::Unrelated;
        }
    }
    let issuer_fits = fields.get("iss").map_or(!requires_issuer, |i| i == issuer);
    if fields.get("state").map(String::as_str) != Some(state) || !issuer_fits {
        return Callback::Unrelated;
    }
    match fields.remove("code").filter(|c| !c.is_empty()) {
        _ if fields.contains_key("error") => Callback::Denied,
        Some(code) => Callback::Code(code),
        None => Callback::Unrelated,
    }
}

fn wait(listener: &TcpListener, check: &dyn Fn(&str) -> Callback, cancel: &Cancel) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(300);
    while Instant::now() < until {
        cancel.check()?;
        let Ok((stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        match answer(stream, check) {
            Some(Callback::Code(code)) => return Ok(code),
            Some(Callback::Denied) => return Err("Sign-in was declined.".into()),
            _ => {}
        }
    }
    Err("Sign-in timed out. Try again.".into())
}

fn answer(mut stream: TcpStream, check: &dyn Fn(&str) -> Callback) -> Option<Callback> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let until = Instant::now() + Duration::from_secs(5);
    let mut bytes = vec![];
    while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut chunk = [0; 1024];
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 || bytes.len() > 8192 || Instant::now() > until {
            return None;
        }
        bytes.extend(&chunk[..n]);
    }
    let text = String::from_utf8(bytes).ok()?;
    let parts: Vec<&str> = text.lines().next()?.split(' ').collect();
    let result = if parts.len() == 3 && parts[0] == "GET" { check(parts[1]) } else { Callback::Unrelated };
    let (status, page) = match result {
        Callback::Unrelated => ("400 Bad Request", BAD_CALLBACK),
        _ => ("200 OK", "Return to Niwcast. You can close this tab."),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}",
        page.len()
    );
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges() {
        let c = challenge(Some(r#"Basic realm="x", Bearer resource_metadata="https://a.example/x", scope="a \"b\"""#));
        assert_eq!(c["resource_metadata"], "https://a.example/x");
        assert_eq!(c["scope"], "a \"b\"");
        assert!(challenge(Some("Bearer scope=a, scope=b")).is_empty() && challenge(None).is_empty());
    }

    #[test]
    fn places_to_look() {
        assert_eq!(
            well_known("https://a.example/mcp", &["oauth-protected-resource"], None).unwrap(),
            ["https://a.example/.well-known/oauth-protected-resource/mcp", "https://a.example/.well-known/oauth-protected-resource"]
        );
        assert!(covers("https://a.example", "https://a.example/mcp") && !covers("https://a.example/m", "https://a.example/mcp"));
        assert!(!covers("https://b.example", "https://a.example/mcp") && endpoint("https://u:p@a.example").is_err());
        assert_eq!(resource("https://A.example/").unwrap(), "https://a.example");
    }

    #[test]
    fn callbacks() {
        let is = |t: &str, need| match callback(t, "s", "i", need) {
            Callback::Code(c) => c,
            Callback::Denied => "denied".into(),
            Callback::Unrelated => "no".into(),
        };
        assert_eq!(is("/callback?code=a%20b&state=s", false), "a b");
        assert_eq!(is("/callback?code=a&state=x", false), "no");
        assert_eq!(is("/callback?code=a&state=s", true), "no");
        assert_eq!(is("/callback?code=a&state=s&iss=other", false), "no");
        assert_eq!(is("/callback?error=x&state=s", false), "denied");
        assert_eq!(is("/callback?code=a&code=b&state=s", false), "no");
    }
}
