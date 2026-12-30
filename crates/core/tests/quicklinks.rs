//! Tinycast's Tests/TinycastTests/Features/Quicklinks/QuicklinkTests.swift, without its editor and
//! database, plus the Windows paths Niwcast adds.

use niwcast_core::quicklinks::{Destination, Quicklink, QuicklinkError, QuicklinkLibrary};
use niwcast_core::Context;

const HOME: &str = "/Users/tests";

fn detect(link: &str) -> Option<Destination> {
    Destination::detect(link, HOME)
}

fn library(names: &[&str]) -> QuicklinkLibrary {
    let mut library = QuicklinkLibrary::default();
    for name in names {
        library.add(Quicklink::new(name, &format!("https://{name}.example.com"))).unwrap();
    }
    library
}

fn names(library: &QuicklinkLibrary) -> Vec<&str> {
    library.links().iter().map(|l| &l.name[..]).collect()
}

#[test]
fn a_link_resolves_to_its_destination() {
    use Destination::{Deeplink, Network, Path, Web};
    for (link, expected) in [
        ("https://example.com", Web("https://example.com".into())),
        ("http://example.com/a", Web("http://example.com/a".into())),
        ("example.com/search?q=1", Web("https://example.com/search?q=1".into())),
        ("sub.example.co.uk", Web("https://sub.example.co.uk".into())),
        ("example.com:8080/x", Web("https://example.com:8080/x".into())),
        ("http://example.com/a b", Web("http://example.com/a%20b".into())),
        ("https://example.com/a%20b", Web("https://example.com/a%20b".into())),
        ("spotify://track/1", Deeplink("spotify://track/1".into())),
        ("mailto:someone@example.com", Deeplink("mailto:someone@example.com".into())),
        ("smb://server/share", Network("smb://server/share".into())),
        ("/tmp", Path("/tmp".into())),
        ("~/Downloads", Path(format!("{HOME}/Downloads"))),
        ("~", Path(HOME.into())),
        ("  ~/Projects/Niwcast  ", Path(format!("{HOME}/Projects/Niwcast"))),
        ("file:///Users/x/notes.md", Path("/Users/x/notes.md".into())),
        // Windows.
        ("C:/Users/x", Path("C:/Users/x".into())),
        (r"C:\Users\x y", Path(r"C:\Users\x y".into())),
        (r"\\server\share", Path(r"\\server\share".into())),
        ("file:///C:/Users/x%20y", Path("C:/Users/x y".into())),
        ("ms-settings:display", Deeplink("ms-settings:display".into())),
    ] {
        assert_eq!(detect(link), Some(expected), "{link}");
    }
    let trailing = Destination::detect("~/Downloads", "/Users/other/");
    assert_eq!(trailing, Some(Path("/Users/other/Downloads".into())));
}

#[test]
fn a_link_that_names_no_place_resolves_to_nothing() {
    for link in ["", "   ", "not a url", "{argument}", "1.5", "javascript:alert(1)", "data:text/html,x"] {
        assert_eq!(detect(link), None, "{link}");
    }
}

#[test]
fn only_a_value_going_into_a_url_is_encoded() {
    let open = |link: &str| Quicklink::new("x", link).resolve_text("a b&c", &Context::default(), HOME);
    assert_eq!(open("https://x.com/?q={argument}"), Ok(Destination::Web("https://x.com/?q=a%20b%26c".into())));
    assert_eq!(open("spotify://search/{query}"), Ok(Destination::Deeplink("spotify://search/a%20b%26c".into())));
    assert_eq!(open("/tmp/{argument}"), Ok(Destination::Path("/tmp/a b&c".into())));
    assert_eq!(open(r"C:\Notes\{argument}.md"), Ok(Destination::Path(r"C:\Notes\a b&c.md".into())));
    let missing = Quicklink::new("x", "https://x.com/?q={argument}").resolve_text("", &Context::default(), HOME);
    assert_eq!(missing, Err(QuicklinkError::MissingArguments(vec!["Argument".into()])));
}

#[test]
fn an_invalid_quicklink_is_rejected() {
    let mut store = library(&["Search"]);
    for (name, link, error) in [
        ("", "https://x.com", QuicklinkError::EmptyName),
        ("Name", "", QuicklinkError::EmptyLink),
        ("Name", "not a url", QuicklinkError::UnresolvableLink),
        ("Na\0me", "https://x.com", QuicklinkError::InvalidCharacter),
        ("search", "https://other.com", QuicklinkError::DuplicateName),
    ] {
        assert_eq!(store.add(Quicklink::new(name, link)), Err(error));
    }
    assert!(store.add(Quicklink::new("Template", "https://x.com/?q={argument}")).is_ok());
}

#[test]
fn rows_can_be_edited_duplicated_and_removed() {
    let mut store = library(&["GitHub"]);
    let mut link = store.links()[0].clone();
    link.name = "  GitHub  ".into();
    link.is_enabled = false;
    store.update(link.clone()).unwrap();
    assert_eq!(store.get(&link.id).unwrap().name, "GitHub");
    let copy = store.duplicate(&link.id).unwrap();
    assert_ne!(copy.id, link.id);
    assert_eq!((copy.name.as_str(), copy.is_enabled, &copy.link), ("GitHub Copy", false, &link.link));
    store.remove(&copy.id);
    assert_eq!(names(&store), ["GitHub"]);
}

#[test]
fn pins_lead_in_pin_order_then_the_rest_sort_by_name() {
    let mut store = library(&["Zulu", "alpha", "Late", "Early"]);
    for (name, at) in [("Late", 60.0), ("Early", 0.0)] {
        let mut link = store.links().iter().find(|l| l.name == name).unwrap().clone();
        link.pinned_at = Some(at);
        store.update(link).unwrap();
    }
    assert_eq!(names(&store), ["Early", "Late", "alpha", "Zulu"]);
}

#[test]
fn a_library_survives_being_saved() {
    let mut store = library(&["One", "Two"]);
    let mut link = store.links()[0].clone();
    link.pinned_at = Some(500.0);
    link.alias = Some("o".into());
    link.open_with = Some("notepad".into());
    link.shows_in_root_search = false;
    store.update(link).unwrap();
    let json = serde_json::to_string(&store).unwrap();
    assert_eq!(QuicklinkLibrary::from_json(&json).unwrap(), store);
}

#[test]
fn a_merge_adds_only_what_is_new() {
    let mut store = QuicklinkLibrary::default();
    store.add(Quicklink::new("GitHub", "https://github.com")).unwrap();
    store.add(Quicklink::new("Downloads", "~/Downloads")).unwrap();
    let added = store.merge(vec![
        Quicklink::new("github", "https://elsewhere.com"),
        Quicklink::new("Repos", "https://github.com"),
        Quicklink::new("Jira", "https://jira.example.com"),
        Quicklink::new("Jira Two", "https://jira.example.com"),
    ]);
    assert_eq!(added, 1);
    assert_eq!(names(&store), ["Downloads", "GitHub", "Jira"]);
    assert_eq!(store.merge(store.links().to_vec()), 0);
}

#[test]
fn archives_and_raycast_exports_import() {
    let written = r#"{ "version": 1, "quicklinks": [ { "name": "Staging", "link": "https://staging.example.com" } ] }"#;
    let first = &QuicklinkLibrary::parse(written).unwrap()[0];
    assert!(first.is_enabled && first.shows_in_root_search && first.pinned_at.is_none());
    assert_eq!(QuicklinkLibrary::parse(r#"[{ "name": "A", "link": "https://a.example.com" }]"#).unwrap().len(), 1);
    assert_eq!(QuicklinkLibrary::parse("{}"), Err(QuicklinkError::Unreadable));
    assert_eq!(QuicklinkLibrary::parse("nonsense"), Err(QuicklinkError::Unreadable));

    let export = r#"{"schemaVersion": 1, "quicklinks": [
        {"name": " Search ", "link": " https://google.com/search?q={Query} "},
        {"name": "Anna", "link": "https://annas-archive.org/search?q={query}"},
        {"name": "Named", "link": "https://x.com?q={argument name=\"query\"}"},
        {"name": "No link"}]}"#;
    let links: Vec<String> = QuicklinkLibrary::parse(export).unwrap().into_iter().map(|l| l.link).collect();
    assert_eq!(
        links,
        [
            "https://google.com/search?q={argument}",
            "https://annas-archive.org/search?q={argument}",
            r#"https://x.com?q={argument name="query"}"#,
        ]
    );
}

#[test]
fn putting_one_back_keeps_its_id() {
    let mut library = library(&["one"]);
    let mut link = library.links()[0].clone();
    link.name = "Uno".into();
    library.put(link.clone()).unwrap();
    assert_eq!(names(&library), ["Uno"]);
    link.id = "quicklink:other".into();
    assert_eq!(library.put(link.clone()), Err(QuicklinkError::DuplicateName));
    link.name = "Other".into();
    library.put(link).unwrap();
    assert!(library.get("quicklink:other").is_some());
    assert_eq!(library.put(Quicklink::new("No id", "https://a.example.com")), Err(QuicklinkError::NotFound));
}

#[test]
fn a_deleted_quicklink_takes_its_favorite_and_ranking_with_it() {
    let mut engine = niwcast_core::Engine::new(&[]);
    engine.set_quicklinks(library(&["one", "two"]));
    for id in ["quicklink:one", "quicklink:two"] {
        engine.favorites.toggle(id);
        engine.record_use("", id, 0.0);
    }
    engine.set_quicklinks(library(&["two"]));
    assert_eq!(engine.favorites.ids(), ["quicklink:two"]);
    engine.usage.reset("quicklink:two");
    assert!(engine.usage.is_empty());
}
