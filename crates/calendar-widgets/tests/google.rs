//! Signing in to a pretend Google on this machine, reading its calendar and adding events. The real Google is never asked.
use chrono::{TimeDelta, Utc};
use niwcast_calendar_widgets::{calendar::google::Client, create_with};
use niwcast_feature::{json, testing::TestHost, Feature, Outcome, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
struct Google {
    /// `METHOD path?query`, the Authorization header and the body.
    asked: Vec<(String, String, String)>,
    events: Vec<Value>,
    /// The access token that works now.
    good: String,
    renewals: usize,
    /// Google ended the sign-in.
    ended: bool,
    /// The event arrives but its answer doesn't.
    lose_answer: bool,
    scope: Option<&'static str>,
}

fn serve() -> (Client, Arc<Mutex<Google>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let google = Arc::new(Mutex::new(Google::default()));
    let shared = google.clone();
    std::thread::spawn(move || listener.incoming().flatten().for_each(|s| answer(s, &shared)));
    let url = |path: &str| format!("{at}/{path}");
    let client = Client { id: "app".into(), secret: "app-secret".into(), sign_in: url("auth"), token: url("token"), revoke: url("revoke"), api: url("api") };
    (client, google)
}

fn answer(mut stream: TcpStream, google: &Mutex<Google>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let (mut length, mut key) = (0, String::new());
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        match line.trim().split_once(": ") {
            None => break,
            Some((k, v)) if k.eq_ignore_ascii_case("content-length") => length = v.parse().unwrap(),
            Some((k, v)) if k.eq_ignore_ascii_case("authorization") => key = v.into(),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body = String::from_utf8(body).unwrap();
    let ask = first.rsplit_once(' ').unwrap().0.to_string();
    let mut g = google.lock().unwrap();
    g.asked.push((ask.clone(), key.clone(), body.clone()));
    let (code, reply) = if ask == "POST /token" {
        if g.ended {
            (400, json!({ "error": "invalid_grant" }))
        } else {
            g.renewals += 1;
            g.good = format!("access-{}", g.renewals);
            let mut token = json!({ "access_token": g.good, "expires_in": 3600, "token_type": "Bearer", "scope": g.scope.unwrap_or("https://www.googleapis.com/auth/calendar.events.owned") });
            if body.contains("authorization_code") {
                token["refresh_token"] = json!("LASTING");
            }
            (200, token)
        }
    } else if ask == "POST /revoke" {
        (200, json!({}))
    } else if key != format!("Bearer {}", g.good) {
        (401, json!({}))
    } else if ask == "POST /api/calendars/primary/events" {
        let mut event: Value = body.parse().unwrap();
        if g.events.iter().any(|e| e["id"] == event["id"]) {
            (409, json!({}))
        } else {
            event["iCalUID"] = json!(format!("{}@google.com", event["id"].as_str().unwrap()));
            g.events.push(event.clone());
            if std::mem::take(&mut g.lose_answer) {
                return;
            }
            (200, event)
        }
    } else {
        (200, json!({ "summary": "me@example.com", "items": g.events }))
    };
    let reply = reply.to_string();
    let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
}

fn start(name: &str, client: Option<Client>, settings: Value) -> (Arc<TestHost>, Box<dyn Feature>) {
    std::env::set_var("NO_PROXY", "127.0.0.1");
    let dir = std::env::temp_dir().join(format!("niwcast-google-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = TestHost::new(dir, settings);
    let feature = create_with(host.clone(), client).unwrap();
    (host, feature)
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let begun = Instant::now();
    while !done() {
        assert!(begun.elapsed() < Duration::from_secs(8), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn told(host: &TestHost, what: &str) -> bool {
    host.calls.lock().unwrap().iter().any(|c| c.contains(what))
}

fn has(f: &dyn Feature, id: &str) -> bool {
    f.commands().iter().any(|c| c.id == id)
}

/// Starts signing in and gives what the browser was sent to Google with.
fn sign_in(host: &TestHost, f: &dyn Feature) -> HashMap<String, String> {
    assert_eq!(f.run("google-sign-in", "open", "").unwrap(), Outcome::Close);
    let calls = host.calls.lock().unwrap();
    let page = calls.iter().rev().find_map(|c| c.strip_prefix("open_url: ")).unwrap();
    url::Url::parse(page).unwrap().query_pairs().into_owned().collect()
}

/// What the browser does when Google sends it back.
fn go_back(sent: &HashMap<String, String>, query: &str) -> String {
    let mut stream = TcpStream::connect(sent["redirect_uri"].strip_prefix("http://").unwrap()).unwrap();
    write!(stream, "GET /?{query} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

fn signed_in(name: &str, settings: Value) -> (Arc<TestHost>, Box<dyn Feature>, Arc<Mutex<Google>>) {
    let (client, google) = serve();
    let (host, f) = start(name, Some(client), settings);
    let sent = sign_in(&host, &*f);
    go_back(&sent, &format!("state={}&code=CODE", sent["state"]));
    wait("the sign-in", || told(&host, "toast: Signed in to Google Calendar"));
    (host, f, google)
}

fn event(title: &str) -> Value {
    json!({ "title": title, "offset": 15, "length": 30 })
}

#[test]
fn from_signing_in_to_signing_out() {
    let (client, google) = serve();
    let (host, f) = start("whole", Some(client), json!({ "createIn": "outlook" }));
    assert!(has(&*f, "google-sign-in") && !has(&*f, "google-sign-out") && !has(&*f, "manage-calendars"));
    assert_eq!(f.rows("add-calendar", "").unwrap()[0].id, "google-sign-in");
    assert_eq!(f.call("createHow", json!({})).unwrap(), json!({ "adds": false, "signIn": true }));

    let sent = sign_in(&host, &*f);
    assert_eq!((sent["scope"].as_str(), sent["code_challenge_method"].as_str()), ("https://www.googleapis.com/auth/calendar.events.owned", "S256"));
    // Another page guessing the port gets nowhere, and doesn't end the sign-in either.
    assert!(go_back(&sent, "state=guess&code=EVIL").starts_with("HTTP/1.1 400"));
    assert!(go_back(&sent, &format!("state={}&code=CODE", sent["state"])).contains("You can close this tab"));
    wait("the sign-in", || told(&host, "toast: Signed in to Google Calendar"));
    let exchange = google.lock().unwrap().asked[0].2.clone();
    assert!(exchange.contains("code=CODE") && exchange.contains("code_verifier=") && !exchange.contains("EVIL"), "{exchange}");
    assert!(has(&*f, "google-sign-out") && !has(&*f, "google-sign-in"));
    assert_eq!(f.call("createHow", json!({})).unwrap(), json!({ "adds": true, "signIn": false }));

    // Adding one shows it in the schedule without waiting for the next reading.
    f.call("create", event(" Réunion & co ")).unwrap();
    assert!(told(&host, "toast: Event created") && !told(&host, "calendar.google.com/calendar/render"));
    wait("the event", || f.rows("schedule", "").unwrap()[0].title == "Réunion & co");
    let made = google.lock().unwrap().events[0].clone();
    let (start, end) = (made["start"]["dateTime"].as_str().unwrap(), made["end"]["dateTime"].as_str().unwrap());
    let (start, end): (chrono::DateTime<Utc>, chrono::DateTime<Utc>) = (start.parse().unwrap(), end.parse().unwrap());
    assert!((start - Utc::now() - TimeDelta::minutes(15)).num_seconds().abs() < 10 && end - start == TimeDelta::minutes(30));
    // The calendar is named after the account, and opens as that account.
    let row = f.rows("calendars", "").unwrap().remove(0);
    assert_eq!((row.id.as_str(), row.title.as_str(), row.actions.last().unwrap().label.as_str()), ("calendar:google", "me@example.com", "Sign Out"));
    let meeting = f.rows("schedule", "").unwrap().remove(0);
    f.run(&meeting.id, "calendar", "").unwrap();
    assert!(told(&host, "authuser=me%40example.com"));

    f.run(&row.id, "remove", "").unwrap();
    assert!(google.lock().unwrap().asked.iter().any(|a| a.0 == "POST /revoke" && a.2 == "token=LASTING"));
    assert!(host.secrets.lock().unwrap().is_empty() && has(&*f, "google-sign-in"));
    assert_eq!(f.rows("schedule", "").unwrap()[0].id, "add-calendar");
    f.call("create", event("Later")).unwrap();
    assert!(told(&host, "calendar.google.com/calendar/render"));
    // Neither the keys nor what was typed may be logged or saved in the open.
    let settings = host.settings.lock().unwrap().to_string();
    let calls = host.calls.lock().unwrap();
    for word in ["LASTING", "access-", "CODE", "app-secret"] {
        assert!(!settings.contains(word) && !calls.iter().any(|c| c.contains(word)), "{word}");
    }
    assert!(!calls.iter().any(|c| c.starts_with("log: ") && c.contains("union")));
}

#[test]
fn an_old_token_is_renewed_and_an_ended_sign_in_is_explained() {
    let (host, f, google) = signed_in("renew", json!({}));
    wait("the first reading", || google.lock().unwrap().asked.iter().any(|a| a.0.starts_with("GET ")));
    google.lock().unwrap().good = "something else".into();
    f.call("create", event("One")).unwrap();
    assert_eq!(google.lock().unwrap().renewals, 2);
    assert!(host.secrets.lock().unwrap()["google"].contains("access-2") && host.secrets.lock().unwrap()["google"].contains("LASTING"));

    google.lock().unwrap().good = "something else".into();
    google.lock().unwrap().ended = true;
    assert!(f.call("create", event("Two")).unwrap_err().contains("Sign in to Google Calendar again"));
    wait("signed out", || has(&*f, "google-sign-in"));
    assert!(host.secrets.lock().unwrap().is_empty());
    assert_eq!(google.lock().unwrap().events.len(), 1);
}

#[test]
fn a_lost_answer_never_makes_two_events() {
    let (_, f, google) = signed_in("twice", json!({}));
    google.lock().unwrap().lose_answer = true;
    assert!(f.call("create", event("Once")).is_err());
    f.call("create", event("Once")).unwrap();
    assert_eq!(google.lock().unwrap().events.len(), 1);
    // Asking for the same event again on purpose does make another.
    f.call("create", event("Once")).unwrap();
    assert_eq!(google.lock().unwrap().events.len(), 2);
}

#[test]
fn saying_no_and_leaving_out_the_calendar() {
    let (client, google) = serve();
    let (host, f) = start("no", Some(client), json!({}));
    let sent = sign_in(&host, &*f);
    go_back(&sent, &format!("state={}&error=access_denied", sent["state"]));
    wait("the refusal", || told(&host, "toast: Sign-in was declined."));
    google.lock().unwrap().scope = Some("openid");
    let sent = sign_in(&host, &*f);
    go_back(&sent, &format!("state={}&code=CODE", sent["state"]));
    wait("the reason", || told(&host, "tick the calendar box"));
    // Starting again gives up on the attempt before it.
    let first = sign_in(&host, &*f);
    sign_in(&host, &*f);
    let port = first["redirect_uri"].strip_prefix("http://").unwrap().to_string();
    wait("the old port to close", || TcpStream::connect(&port).is_err());
    assert!(host.secrets.lock().unwrap().is_empty() && has(&*f, "google-sign-in"));
}

#[test]
fn sample_data_and_builds_without_google_stay_away_from_it() {
    let (host, f, google) = signed_in("sample", json!({ "sampleData": true }));
    f.call("create", event("Try")).unwrap();
    assert!(told(&host, "calendar.google.com/calendar/render"));
    assert_eq!(google.lock().unwrap().asked.len(), 1);

    let (_, f) = start("without", None, json!({}));
    assert!(!has(&*f, "google-sign-in") && f.run("google-sign-in", "open", "").is_err());
    assert_eq!(f.call("createHow", json!({})).unwrap(), json!({ "adds": false, "signIn": false }));
    assert_ne!(f.rows("add-calendar", "").unwrap()[0].id, "google-sign-in");
}

#[test]
fn the_same_calendar_by_link_and_by_sign_in_shows_each_meeting_once() {
    let (_, f, google) = signed_in("both", json!({}));
    f.call("create", event("Shared")).unwrap();
    wait("the event", || f.rows("schedule", "").unwrap()[0].title == "Shared");
    let made = google.lock().unwrap().events[0].clone();
    let time = |k: &str| made[k]["dateTime"].as_str().unwrap().replace(['-', ':'], "");
    let one = |uid: &str, title: &str| format!("BEGIN:VEVENT\nUID:{uid}\nSUMMARY:{title}\nDTSTART:{}\nDTEND:{}\nEND:VEVENT\n", time("start"), time("end"));
    let ics = format!("BEGIN:VCALENDAR\n{}{}END:VCALENDAR\n", one(made["iCalUID"].as_str().unwrap(), "Shared"), one("x", "Only by link"));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let link = format!("http://{}/a.ics", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 4096]);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ics}", ics.len());
        }
    });
    f.run("add", "add", &link).unwrap();
    let mut titles: Vec<String> = f.rows("schedule", "").unwrap().into_iter().map(|r| r.title).collect();
    titles.sort();
    assert_eq!(titles, ["Only by link", "Shared"]);
}
