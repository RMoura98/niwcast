//! Signing in to Google Calendar through the browser, reading the person's main calendar and adding events to it.
//! New for Niwcast: Tinycast uses the calendars of macOS. The sign-in works like the one for MCP servers in `crates/ai`.
use super::{
    model::{non_blank, Time},
    offline,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, TimeDelta, Utc};
use niwcast_feature::{json, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// Only events, and only on calendars the person owns.
const SCOPE: &str = "https://www.googleapis.com/auth/calendar.events.owned";
const NAME: &str = "Google Calendar";
const MAX_BYTES: u64 = 30 * 1024 * 1024;

/// The app that people sign in to, and where Google is.
#[derive(Clone, Debug)]
pub struct Client {
    pub id: String,
    /// Google gives desktop apps one, and says it can't be kept secret there. PKCE is what protects the sign-in.
    pub secret: String,
    pub sign_in: String,
    pub token: String,
    pub revoke: String,
    pub api: String,
}

impl Client {
    /// `None` in a build without `google-client.json`. Then nothing about signing in is shown.
    pub fn built_in() -> Option<Self> {
        Some(Self {
            id: option_env!("NIWCAST_GOOGLE_ID")?.into(),
            secret: option_env!("NIWCAST_GOOGLE_SECRET")?.into(),
            sign_in: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            api: "https://www.googleapis.com/calendar/v3".into(),
        })
    }
}

/// Kept as a secret. It must never reach a log, a message or the settings.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Token {
    pub access: String,
    pub refresh: String,
    pub expires: Time,
}

pub enum Failure {
    /// Google no longer accepts what it was sent, so a retry can't help.
    Refused,
    Say(String),
}

type Answer<T> = Result<T, Failure>;

fn call(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Answer<(u16, Value)> {
    let mut answer = answer.map_err(|e| Failure::Say(offline(NAME, &e)))?;
    let mut text = String::new();
    let read = answer.body_mut().as_reader().take(MAX_BYTES).read_to_string(&mut text);
    read.map_err(|_| Failure::Say("The calendar stopped answering halfway.".into()))?;
    Ok((answer.status().as_u16(), text.parse().unwrap_or(Value::Null)))
}

fn wrong(code: u16) -> Failure {
    Failure::Say(format!("Google Calendar answered with an error ({code})."))
}

impl Client {
    fn token(&self, agent: &ureq::Agent, fields: &[(&str, &str)], before: Option<&str>) -> Answer<Token> {
        let ours = [("client_id", self.id.as_str()), ("client_secret", self.secret.as_str())];
        let (code, v) = call(agent.post(&self.token).send_form(ours.into_iter().chain(fields.iter().copied())))?;
        match code {
            200 => {}
            // Other errors with the same code are about the app, and signing in again wouldn't help.
            400 | 401 if v["error"] == "invalid_grant" => return Err(Failure::Refused),
            code => return Err(wrong(code)),
        }
        // Google lets people untick what an app may do.
        if v["scope"].as_str().is_some_and(|s| !s.split(' ').any(|s| s == SCOPE)) {
            return Err(Failure::Say("Niwcast wasn't allowed to use your calendar. Sign in again and tick the calendar box.".into()));
        }
        let get = |key: &str| v[key].as_str().filter(|t| !t.is_empty() && t.bytes().all(|b| (33..127).contains(&b)));
        let (Some(access), Some(refresh)) = (get("access_token"), get("refresh_token").or(before)) else {
            return Err(Failure::Say("Google's answer to the sign-in could not be read.".into()));
        };
        let seconds = v["expires_in"].as_i64().unwrap_or(3600).clamp(0, 86_400);
        Ok(Token { access: access.into(), refresh: refresh.into(), expires: Utc::now() + TimeDelta::seconds(seconds) })
    }

    pub fn renew(&self, agent: &ureq::Agent, old: &Token) -> Answer<Token> {
        self.token(agent, &[("grant_type", "refresh_token"), ("refresh_token", &old.refresh)], Some(&old.refresh))
    }

    /// Asks Google to forget the sign-in as well. This PC forgets it either way.
    pub fn sign_out(&self, agent: &ureq::Agent, token: &Token) -> bool {
        call(agent.post(&self.revoke).send_form([("token", token.refresh.as_str())])).is_ok_and(|(code, _)| code == 200)
    }

    fn events(&self) -> String {
        format!("{}/calendars/primary/events", self.api)
    }

    /// The main calendar between two times, as the same kind of text that calendar links give.
    pub fn read(&self, agent: &ureq::Agent, access: &str, from: Time, to: Time) -> Answer<(Option<String>, String)> {
        let iso = |t: Time| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let request = agent
            .get(self.events())
            .query_pairs([("singleEvents", "true"), ("maxResults", "2500"), ("timeMin", &iso(from)), ("timeMax", &iso(to))])
            .header("Authorization", format!("Bearer {access}"));
        match call(request.call())? {
            (200, v) => Ok((v["summary"].as_str().and_then(non_blank), as_ics(&v))),
            (401, _) => Err(Failure::Refused),
            (code, _) => Err(wrong(code)),
        }
    }

    /// `id` is chosen here, so sending the same event twice still makes one.
    pub fn add(&self, agent: &ureq::Agent, access: &str, id: &str, title: &str, start: Time, end: Time) -> Answer<()> {
        let at = |t: Time| json!({ "dateTime": t.format("%Y-%m-%dT%H:%M:%SZ").to_string() });
        let event = json!({ "id": id, "summary": title, "start": at(start), "end": at(end), "reminders": { "useDefault": true } });
        let request = agent.post(self.events()).header("Authorization", format!("Bearer {access}")).header("Content-Type", "application/json");
        match call(request.send(event.to_string()))? {
            // 409: it got there the first time, and only the answer was lost.
            (200 | 201 | 409, _) => Ok(()),
            (401, _) => Err(Failure::Refused),
            (code, _) => Err(wrong(code)),
        }
    }
}

/// An id Google accepts for a new event: the digits and the letters a to v.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Google's own list, written as iCalendar, so that one reader decides what a meeting is.
fn as_ics(list: &Value) -> String {
    let text = |v: &Value| v.as_str().map(|s| s.replace('\\', "\\\\").replace("\r\n", "\\n").replace(['\r', '\n'], "\\n"));
    // For the places where a line break or a quote would start something else.
    let bare = |v: &Value| v.as_str().map(|s| s.chars().filter(|c| !c.is_control() && *c != '"').collect::<String>());
    let time = |v: &Value| match v["date"].as_str() {
        Some(day) => Some(day.replace('-', "")),
        None => Some(DateTime::parse_from_rfc3339(v["dateTime"].as_str()?).ok()?.to_utc().format("%Y%m%dT%H%M%SZ").to_string()),
    };
    let mut out = String::from("BEGIN:VCALENDAR\n");
    for e in list["items"].as_array().into_iter().flatten() {
        let (Some(start), Some(end)) = (time(&e["start"]), time(&e["end"])) else { continue };
        let mut line = |name: &str, value: Option<String>| {
            if let Some(value) = value {
                out.push_str(&format!("{name}:{value}\n"));
            }
        };
        line("BEGIN", Some("VEVENT".into()));
        line("UID", bare(&e["iCalUID"]).or_else(|| bare(&e["id"])));
        line("DTSTART", Some(start));
        line("DTEND", Some(end));
        line("STATUS", bare(&e["status"]));
        line("SUMMARY", text(&e["summary"]));
        line("LOCATION", text(&e["location"]));
        line("DESCRIPTION", text(&e["description"]));
        let video = e["conferenceData"]["entryPoints"].as_array().into_iter().flatten().find(|p| p["entryPointType"] == "video");
        line("X-GOOGLE-CONFERENCE", text(&e["hangoutLink"]).or_else(|| text(&video?["uri"])));
        let mut person = |kind: &str, p: &Value, more: &str| {
            let Some(address) = bare(&p["email"]) else { return };
            let name = bare(&p["displayName"]).unwrap_or_else(|| address.clone());
            line(&format!("{kind};CN=\"{name}\"{more}"), Some(format!("mailto:{address}")));
        };
        person("ORGANIZER", &e["organizer"], "");
        for p in e["attendees"].as_array().into_iter().flatten() {
            let reply = match p["responseStatus"].as_str() {
                Some("accepted") => ";PARTSTAT=ACCEPTED",
                Some("tentative") => ";PARTSTAT=TENTATIVE",
                Some("declined") => ";PARTSTAT=DECLINED",
                _ => "",
            };
            person("ATTENDEE", p, &format!("{reply}{}", if p["resource"] == true { ";CUTYPE=ROOM" } else { "" }));
        }
        line("END", Some("VEVENT".into()));
    }
    out + "END:VCALENDAR\n"
}

/// One attempt to sign in. Google sends the browser back to a port that only this PC can reach.
pub struct SignIn {
    client: Client,
    listener: TcpListener,
    redirect: String,
    verifier: String,
    state: String,
}

impl SignIn {
    /// Also gives the page to open.
    pub fn begin(client: Client) -> Result<(Self, String), String> {
        let failed = |_| "Sign-in could not be started on this PC.".to_string();
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        let redirect = format!("http://127.0.0.1:{}", listener.local_addr().map_err(failed)?.port());
        let (verifier, state) = (random(), random());
        let mut page = url::Url::parse(&client.sign_in).map_err(|e| e.to_string())?;
        page.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("scope", SCOPE)
            .append_pair("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)))
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("access_type", "offline")
            // Without this, signing in a second time gives no lasting token.
            .append_pair("prompt", "consent");
        Ok((Self { client, listener, redirect, verifier, state }, page.into()))
    }

    /// Waits up to five minutes for the person. `None` when `stop` was set meanwhile.
    pub fn finish(self, agent: &ureq::Agent, stop: &AtomicBool) -> Result<Option<Token>, String> {
        let until = Instant::now() + Duration::from_secs(300);
        let code = loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(None);
            }
            if Instant::now() > until {
                return Err("Sign-in timed out. Try again.".into());
            }
            let Ok((stream, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            match self.answer(stream) {
                Some(Some(code)) => break code,
                Some(None) => return Err("Sign-in was declined.".into()),
                None => {}
            }
        };
        let fields = [("grant_type", "authorization_code"), ("code", &code), ("code_verifier", &self.verifier), ("redirect_uri", &self.redirect)];
        match self.client.token(agent, &fields, None) {
            Ok(token) => Ok(Some(token)),
            Err(Failure::Refused) => Err("The server refused the sign-in. Try again.".into()),
            Err(Failure::Say(e)) => Err(e),
        }
    }

    /// `None` when it isn't Google's answer to this sign-in: the real one may still come.
    fn answer(&self, mut stream: TcpStream) -> Option<Option<String>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let until = Instant::now() + Duration::from_secs(5);
        let mut bytes = vec![];
        while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
            let mut chunk = [0; 1024];
            let n = stream.read(&mut chunk).ok()?;
            if n == 0 || bytes.len() > 16_384 || Instant::now() > until {
                return None;
            }
            bytes.extend(&chunk[..n]);
        }
        let text = String::from_utf8(bytes).ok()?;
        let result = text.strip_prefix("GET ").and_then(|t| code(t.split(' ').next()?, &self.state));
        let (status, page) = match &result {
            None => ("400 Bad Request", "The sign-in response could not be verified."),
            Some(_) => ("200 OK", "Return to Niwcast. You can close this tab."),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}",
            page.len()
        );
        result
    }
}

/// `Some(None)` when the person said no.
fn code(target: &str, state: &str) -> Option<Option<String>> {
    let query = target.strip_prefix("/?")?;
    let all: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    let one = |name: &str| {
        let mut found = all.iter().filter(|(k, _)| k == name);
        found.next().filter(|_| found.next().is_none()).map(|(_, v)| v.as_str())
    };
    if one("state") != Some(state) {
        return None;
    }
    match one("code").filter(|c| !c.is_empty()) {
        _ if one("error").is_some() => Some(None),
        Some(code) => Some(Some(code.into())),
        None => None,
    }
}

fn random() -> String {
    let bytes = [uuid::Uuid::new_v4().into_bytes(), uuid::Uuid::new_v4().into_bytes()].concat();
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{ics::Calendar, model};
    use chrono_tz::Tz;

    #[test]
    fn only_the_answer_to_this_sign_in_counts() {
        assert_eq!(code("/?state=s&code=4%2F0A&scope=x", "s"), Some(Some("4/0A".into())));
        assert_eq!(code("/?error=access_denied&state=s", "s"), Some(None));
        for other in ["/?code=a&state=x", "/?code=a", "/?state=s", "/favicon.ico", "/?code=a&code=b&state=s", "/?code=a&state=s&state=s"] {
            assert_eq!(code(other, "s"), None, "{other}");
        }
    }

    #[test]
    fn google_events_become_meetings() {
        let list = json!({ "items": [
            { "id": "a", "iCalUID": "a@google.com", "status": "confirmed", "summary": "Plan; next, \\ year\r\nEND:VEVENT", "hangoutLink": "https://meet.google.com/abc-defg-hij",
              "start": { "dateTime": "2026-06-01T12:00:00+02:00" }, "end": { "dateTime": "2026-06-01T13:00:00+02:00" }, "organizer": { "email": "ana@x.com" },
              "attendees": [{ "email": "me@x.com", "displayName": "Me\"\nUID:x", "responseStatus": "declined" }, { "email": "room@x.com", "resource": true }] },
            { "id": "b", "summary": "Holiday", "start": { "date": "2026-06-01" }, "end": { "date": "2026-06-02" } },
            { "id": "c", "status": "cancelled" }, { "id": "d", "start": { "dateTime": "soon" }, "end": {} }, 4
        ] });
        let calendar = Calendar::parse(&as_ics(&list), Tz::UTC).unwrap();
        let (from, to) = model::span("2026-06-01T00:00:00Z".parse().unwrap(), 1, Tz::UTC);
        let all = calendar.meetings("google", "me@x.com", "", Some("me@x.com"), from, to);
        assert_eq!(all.len(), 2);
        let plan = all.iter().find(|m| !m.all_day).unwrap();
        assert_eq!((plan.title.as_str(), plan.start.to_rfc3339().as_str()), ("Plan; next, \\ year\nEND:VEVENT", "2026-06-01T10:00:00+00:00"));
        assert!(plan.declined && plan.link.as_ref().unwrap().text.ends_with("abc-defg-hij") && plan.id.contains("a@google.com"));
        assert_eq!(calendar.details("google", plan).unwrap().attendees.len(), 2);
    }
}
