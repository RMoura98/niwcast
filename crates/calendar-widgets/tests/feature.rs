//! The whole feature against a test host and a calendar server on this machine. No real calendar is read.
use chrono::{DateTime, TimeDelta, Utc};
use niwcast_calendar_widgets::create;
use niwcast_feature::{json, testing::TestHost, Feature, Outcome, Value};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicU16, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

struct Server {
    url: String,
    status: Arc<AtomicU16>,
    unchanged: Arc<AtomicUsize>,
    body: Arc<Mutex<String>>,
}

fn serve(body: String) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/private-SECRET/basic.ics", listener.local_addr().unwrap());
    let (status, unchanged, body) = (Arc::new(AtomicU16::new(200)), Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(body)));
    let (s, u, b) = (status.clone(), unchanged.clone(), body.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut same = false;
            for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                let line = line.unwrap().to_lowercase();
                same |= line == "if-none-match: \"v1\"";
                if line.is_empty() {
                    break;
                }
            }
            let mut code = s.load(Ordering::SeqCst);
            let mut body = b.lock().unwrap().clone();
            if same && code == 200 {
                u.fetch_add(1, Ordering::SeqCst);
                (code, body) = (304, String::new());
            }
            let _ = write!(stream, "HTTP/1.1 {code} X\r\nETag: \"v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    Server { url, status, unchanged, body }
}

fn ics(events: &[(&str, DateTime<Utc>, &str)]) -> String {
    let events: String = events
        .iter()
        .map(|(title, start, more)| {
            let f = "%Y%m%dT%H%M%SZ";
            let end = (*start + TimeDelta::minutes(30)).format(f);
            format!("BEGIN:VEVENT\r\nUID:{title}\r\nSUMMARY:{title}\r\nDTSTART:{}\r\nDTEND:{end}\r\n{more}\r\nEND:VEVENT\r\n", start.format(f))
        })
        .collect();
    format!("BEGIN:VCALENDAR\r\nX-WR-CALNAME:Work\r\n{events}END:VCALENDAR\r\n")
}

fn start(name: &str, settings: Value) -> (Arc<TestHost>, Box<dyn Feature>) {
    // The calendar server is on this machine, so no proxy may stand between.
    std::env::set_var("NO_PROXY", "127.0.0.1");
    let dir = std::env::temp_dir().join(format!("niwcast-cw-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = TestHost::new(dir, settings);
    let feature = create(host.clone()).unwrap();
    (host, feature)
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let begun = Instant::now();
    while !done() {
        assert!(begun.elapsed() < Duration::from_secs(8), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn calls(host: &TestHost) -> Vec<String> {
    host.calls.lock().unwrap().clone()
}

#[test]
fn a_calendar_from_link_to_removal() {
    let soon = Utc::now() + TimeDelta::minutes(3);
    let server = serve(ics(&[("Standup", soon, "LOCATION:https://example.com/room"), ("Dentist", soon + TimeDelta::minutes(40), "")]));
    let (host, f) = start("link", json!({}));
    let has = |id: &str| f.commands().iter().any(|c| c.id == id);
    assert!(!has("join-next-meeting") && has("add-calendar"));
    assert_eq!(f.rows("schedule", "").unwrap()[0].id, "add-calendar");

    let link = server.url.replace("http://", "HTTP://");
    assert!(f.rows("add-calendar", &link).unwrap().iter().any(|r| r.id == "add"));
    assert_eq!(f.run("add", "add", &link).unwrap(), Outcome::View("calendars".into()));
    assert!(f.run("add", "add", &link).unwrap_err().contains("already"));
    assert!(has("join-next-meeting"));
    assert!(host.secrets.lock().unwrap()["calendars"].contains("SECRET"));

    let due = f.home_rows();
    assert_eq!((due[0].title.as_str(), due[0].accessory.as_str()), ("Standup", "in 3 min"));
    assert!(due[0].id.starts_with("meeting-card:") && due[0].color.starts_with('#'));
    // The other one follows as an ordinary row, as many as the setting allows.
    assert_eq!((due.len(), due[1].title.as_str(), due[1].section.as_str()), (2, "Dentist", "Meetings"));
    f.settings_changed(&json!({ "launcherLimit": "1" }));
    assert_eq!(f.home_rows().len(), 1);
    f.settings_changed(&json!({}));
    assert_eq!((f.rows("schedule", "work").unwrap().len(), f.rows("schedule", "dent").unwrap().len()), (2, 1));
    assert!(f.search("stand")[0].title == "Standup" && f.search("zzz").is_empty());
    // The card's meeting isn't repeated in the widget.
    let home = f.call("home", json!({})).unwrap();
    assert_eq!(home["agenda"].as_array().unwrap().len(), 1);
    assert_eq!((&home["agenda"][0]["title"], &home["due"]), (&json!("Dentist"), &json!(true)));

    // One without a link opens its details, since this calendar has no web page.
    let dentist = f.search("dentist").remove(0);
    assert_eq!(dentist.actions[0].id, "details");
    assert_eq!(f.run(&dentist.id, "details", "").unwrap(), Outcome::View("details".into()));
    assert_eq!(f.call("details", json!({})).unwrap()["title"], "Dentist");

    f.run("join-next-meeting", "open", "").unwrap();
    f.run("copy-meeting-link", "open", "").unwrap();
    let seen = calls(&host);
    assert!(seen.contains(&"open_url: https://example.com/room".into()) && seen.contains(&"copy_text: https://example.com/room".into()));

    // Hiding and showing.
    let id = f.rows("calendars", "").unwrap()[0].id.clone();
    f.run(&id, "toggle", "").unwrap();
    assert!(f.home_rows().is_empty());
    assert_eq!(host.settings.lock().unwrap()["hiddenCalendars"][0], "c0");
    f.run(&id, "toggle", "").unwrap();
    assert_eq!(f.home_rows().len(), 2);

    // Unchanged answers and a refused link both keep the events.
    f.run(&id, "refresh", "").unwrap();
    wait("a 304", || server.unchanged.load(Ordering::SeqCst) > 0);
    server.status.store(404, Ordering::SeqCst);
    f.run(&id, "refresh", "").unwrap();
    wait("the error", || f.rows("calendars", "").unwrap()[0].subtitle.contains("refused"));
    assert_eq!(f.home_rows().len(), 2);
    assert_eq!(f.rows("schedule", "").unwrap().last().unwrap().section, "Couldn't Update");

    f.run(&id, "remove", "").unwrap();
    assert!(f.home_rows().is_empty() && !has("join-next-meeting"));
    assert!(!host.secrets.lock().unwrap().contains_key("calendars"));
    // The link is a key to the calendar, so it must never show up anywhere.
    assert!(!format!("{:?}{:?}", calls(&host), host.settings.lock().unwrap()).contains("SECRET"));
    f.stop();
}

#[test]
fn a_wrong_link_is_explained_without_repeating_it() {
    let server = serve("<html>Sign in</html>".into());
    let (host, f) = start("wrong", json!({}));
    let error = f.run("add", "add", &server.url).unwrap_err();
    assert!(error.contains("doesn't lead to a calendar"), "{error}");
    *server.body.lock().unwrap() = String::new();
    server.status.store(500, Ordering::SeqCst);
    assert!(f.run("add", "add", &server.url).unwrap_err().contains("500"));
    let dead = f.run("add", "add", "http://127.0.0.1:9/SECRET.ics").unwrap_err();
    assert!(!dead.contains("SECRET") && !dead.contains("127"), "{dead}");
    assert!(host.secrets.lock().unwrap().is_empty());
}

#[test]
fn auto_join_asks_first_and_only_once() {
    let (host, f) = start("auto", json!({ "autoJoin": true }));
    // The first calendar can take seconds on a slow PC, and a meeting that has begun by then is rightly left alone.
    f.run("add", "add", &serve(ics(&[])).url).unwrap();
    let server = serve(ics(&[("Call", Utc::now() + TimeDelta::seconds(3), "URL:https://example.com/call")]));
    f.run("add", "add", &server.url).unwrap();
    let opened = || calls(&host).iter().filter(|c| *c == "open_window: camera").count();
    assert_eq!(opened(), 0);
    wait("the question", || opened() == 1);
    let ask = f.call("camera", json!({})).unwrap();
    assert_eq!((&ask["mode"], &ask["camera"], &ask["title"]), (&json!("join"), &json!(false), &json!("Call")));
    f.call("cameraDone", json!({ "join": false })).unwrap();
    f.settings_changed(&json!({ "autoJoin": true, "days": "1" }));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(opened(), 1);
    assert!(!calls(&host).iter().any(|c| c.starts_with("open_url")));
    f.call("camera", json!({})).unwrap();
}

#[test]
fn the_preview_stands_in_for_the_question() {
    let (host, f) = start("preview", json!({ "sampleData": true, "cameraPreview": true }));
    wait("the sample", || !f.home_rows().is_empty());
    let id = f.home_rows()[0].id.clone();
    assert_eq!(f.run(&id, "join", "").unwrap(), Outcome::Close);
    assert_eq!(f.call("camera", json!({})).unwrap()["camera"], true);
    f.call("cameraDone", json!({ "join": true })).unwrap();
    assert_eq!(calls(&host).last().unwrap(), "open_url: https://example.com/sample-meeting");
}

#[test]
fn widgets_clocks_and_places() {
    let (host, f) = start("widgets", json!({}));
    let layout = |what: &str, id: &str, by: i64| f.call("layout", json!({ "do": what, "id": id, "by": by }));
    layout("add", "weather", 0).unwrap();
    let home = layout("add", "cpu", 0).unwrap();
    assert_eq!(home["cards"], json!([{ "id": "weather", "span": 6 }, { "id": "cpu", "span": 6 }]));
    assert_eq!(layout("resize", "cpu", 8).unwrap()["cards"][1]["span"], 8);
    assert!(layout("explode", "cpu", 1).is_err() && layout("add", "nope", 0).is_err());
    assert_eq!(host.settings.lock().unwrap()["cards"][0]["id"], "weather");

    assert_eq!(f.call("weather", json!({})).unwrap(), Value::Null);
    let lisbon = f.rows("weather-city", "lisbon").unwrap().remove(0);
    f.run(&lisbon.id, "open", "").unwrap();
    assert_eq!(host.settings.lock().unwrap()["weatherPlace"]["zone"], "Europe/Lisbon");

    let sydney = f.rows("add-clock", "sydney").unwrap().remove(0);
    f.run(&sydney.id, "open", "").unwrap();
    assert!(f.run(&sydney.id, "open", "").is_err());
    f.run("clock:3", "up", "").unwrap();
    assert_eq!(f.rows("clocks", "").unwrap()[2].title, "Sydney");
    f.run("clock:2", "remove", "").unwrap();
    assert!(f.run("clock:99", "copy", "").is_err());
    f.call("copyTime", json!({ "index": 0 })).unwrap();
    assert!(calls(&host).iter().any(|c| c.starts_with("copy_text: ")));

    assert_eq!(f.call("flight", json!({})).unwrap()["state"], "none");
    assert!(f.run("flight", "set", "nonsense!").is_err());
    f.run("flight", "set", "ba 282").unwrap();
    assert_eq!(f.call("flight", json!({})).unwrap(), json!({ "state": "key", "number": "BA282" }));
    f.settings_changed(&json!({ "sampleData": true }));
    assert_eq!(f.call("flight", json!({})).unwrap()["flight"]["from"]["code"], "LIS");
}

#[test]
fn cards_of_other_areas() {
    let (host, f) = start("others", json!({}));
    for (id, asked) in [("notes", "ask: notes-snippets widget.notes"), ("chatSessions", "ask: ai widget.chats"), ("aiUsage", "ask: ai widget.plans")] {
        f.call("layout", json!({ "do": "add", "id": id })).unwrap();
        // The test host has no other areas. The page then shows that the card couldn't be read.
        assert!(f.call("other", json!({ "card": id })).is_err());
        assert_eq!(calls(&host).last().unwrap(), asked);
    }
    assert!(f.call("openOther", json!({ "what": "chat", "id": "x" })).is_err());
    assert_eq!(calls(&host).last().unwrap(), "ask: ai widget.chat");
    assert!(f.call("other", json!({ "card": "cpu" })).is_err() && f.call("openOther", json!({ "what": "everything" })).is_err());

    // Made-up ones are never looked for in the person's own.
    let asked = calls(&host).len();
    f.settings_changed(&json!({ "sampleData": true }));
    assert_eq!(f.call("other", json!({ "card": "aiUsage" })).unwrap()["items"][0]["plan"]["windows"][0]["used"], 38.0);
    f.call("openOther", json!({ "what": "note", "id": "1" })).unwrap();
    assert!(!calls(&host)[asked..].iter().any(|c| c.starts_with("ask: ")));
}

#[test]
fn odd_calls_are_refused() {
    let (_, f) = start("odd", json!({}));
    for (method, args) in [
        ("nope", json!({})),
        ("layout", json!([])),
        ("layout", json!({ "id": 4, "do": null })),
        ("mediaCommand", json!({ "command": "format" })),
        ("artwork", Value::Null),
        ("meeting", json!({ "id": "x", "action": "join" })),
        ("details", json!({})),
        ("create", json!({ "title": "A", "offset": 99999999999i64, "length": -4 })),
        ("copyTime", json!({ "index": -1 })),
        ("copy", json!({ "text": "x".repeat(5000) })),
    ] {
        assert!(f.call(method, args).is_err(), "{method}");
    }
    assert!(f.rows("nope", "").is_err() && f.run("city:abc", "open", "").is_err() && f.run("é:", "", "").is_err());
}

#[test]
fn widgets_travel_but_the_weather_city_stays() {
    let place = json!({ "name": "Porto", "latitude": 41.1, "longitude": -8.6 });
    let (_, from) = start("widgets-out", json!({ "cards": [{ "id": "clock", "span": 12 }], "clocks": [], "weatherPlace": place }));
    let items = from.export("widgets").unwrap();
    assert_eq!(items.keys().collect::<Vec<_>>(), ["cards", "clocks"]);
    let (_, to) = start("widgets-in", json!({}));
    for (key, value) in &items {
        to.import("widgets", key, Some(value)).unwrap();
    }
    assert_eq!(to.export("widgets").unwrap(), items);
    assert!(to.import("widgets", "cards", Some(&json!("x"))).is_err());
    to.import("widgets", "cards", None).unwrap();
    assert_eq!(to.export("widgets").unwrap(), items);
}

#[test]
fn cards_can_be_replaced_and_changes_undone() {
    let (_, f) = start("undo", json!({ "sampleData": true, "cards": [{ "id": "cpu", "span": 8 }, { "id": "memory", "span": 4 }] }));
    let change = |args: Value| f.call("layout", args).map(|h| (h["cards"].to_string(), h["undo"] == true));
    let ids = |cards: &str| -> Vec<Value> { cards.parse::<Value>().unwrap().as_array().unwrap().iter().map(|c| c["id"].clone()).collect() };
    let first = f.call("home", json!({})).unwrap();
    assert_eq!((&first["undo"], &first["city"], &first["flightNumber"]), (&json!(false), &json!("sample"), &json!("sample")));
    assert!(change(json!({ "do": "undo" })).unwrap_err().contains("nothing"));
    let (cards, undo) = change(json!({ "do": "replace", "id": "cpu", "with": "agenda" })).unwrap();
    assert!(undo && ids(&cards) == ["agenda", "memory"] && cards.contains("8"));
    // A change that does nothing leaves the last one to undo.
    assert!(change(json!({ "do": "move", "id": "agenda", "by": -1 })).unwrap().1);
    let (cards, undo) = change(json!({ "do": "undo" })).unwrap();
    assert!(!undo && ids(&cards) == ["cpu", "memory"] && cards.contains("8"));
    assert!(change(json!({ "do": "remove", "id": "cpu" })).unwrap().1);
}

#[test]
fn a_wrong_flight_number_keeps_the_old_one() {
    let (host, f) = start("flight", json!({ "flightNumber": "BA282" }));
    let typed = |text: &str| {
        f.settings_changed(&json!({ "flightNumber": text, "days": "7" }));
        f.call("home", json!({})).unwrap()["flightNumber"].clone()
    };
    let told = || calls(&host).iter().filter(|c| c.starts_with("toast: Enter a flight number")).count();
    assert_eq!((typed("hello there"), told()), (json!("BA282"), 1));
    assert_eq!(host.settings.lock().unwrap()["flightNumber"], "BA282");
    assert_eq!((typed("tp 1234"), told()), (json!("TP1234"), 1));
    assert_eq!(host.settings.lock().unwrap()["flightNumber"], "TP1234");
    assert_eq!((typed(""), told()), (json!(""), 1));
}

#[test]
fn cards_about_settings_open_them() {
    let (host, f) = start("open-settings", json!({}));
    let row = f.rows("flight-number", "").unwrap().into_iter().find(|r| r.title.contains("needs a key")).unwrap();
    // The test host has no settings area, so the asking is what counts.
    let _ = f.run(&row.id, "open", "");
    let _ = f.call("settings", json!({ "tab": "calendar" }));
    assert_eq!(calls(&host).iter().filter(|c| c.contains("showSettings")).count(), 2, "{:?}", calls(&host));
}
