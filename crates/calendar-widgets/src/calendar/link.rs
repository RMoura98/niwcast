//! Finds the join link in an event and works out how to open it.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Calendar/Model/MeetingLink.swift
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Zoom,
    GoogleMeet,
    Teams,
    Webex,
    Jitsi,
    Whereby,
    Chime,
    GotoMeeting,
    BlueJeans,
    Skype,
    Telemost,
    /// Any other web link in the event: it can be opened, just not named.
    Generic,
}

/// Matched whole or as a subdomain.
const HOSTS: &[(Provider, &[&str])] = &[
    (Provider::Zoom, &["zoom.us", "zoom.com", "zoomgov.com"]),
    (Provider::GoogleMeet, &["meet.google.com"]),
    (Provider::Teams, &["teams.microsoft.com", "teams.microsoft.us", "teams.live.com"]),
    (Provider::Webex, &["webex.com", "webex.com.cn"]),
    (Provider::Jitsi, &["meet.jit.si", "8x8.vc"]),
    (Provider::Whereby, &["whereby.com"]),
    (Provider::Chime, &["chime.aws"]),
    (Provider::GotoMeeting, &["gotomeeting.com", "gotomeet.me", "app.goto.com"]),
    (Provider::BlueJeans, &["bluejeans.com"]),
    (Provider::Skype, &["join.skype.com"]),
    (Provider::Telemost, &["telemost.yandex.ru", "telemost.yandex.com", "telemost.360.yandex.ru"]),
];

impl Provider {
    pub fn title(self) -> &'static str {
        match self {
            Self::Zoom => "Zoom",
            Self::GoogleMeet => "Google Meet",
            Self::Teams => "Microsoft Teams",
            Self::Webex => "Webex",
            Self::Jitsi => "Jitsi",
            Self::Whereby => "Whereby",
            Self::Chime => "Amazon Chime",
            Self::GotoMeeting => "GoTo Meeting",
            Self::BlueJeans => "BlueJeans",
            Self::Skype => "Skype",
            Self::Telemost => "Yandex Telemost",
            Self::Generic => "Meeting Link",
        }
    }

    fn of_host(host: &str) -> Self {
        let on = |s: &str| host == s || host.strip_suffix(s).is_some_and(|rest| rest.ends_with('.'));
        HOSTS.iter().find(|(_, hosts)| hosts.iter().any(|h| on(h))).map_or(Self::Generic, |(p, _)| *p)
    }

    /// Whether the path is a meeting, not a download page or a dial-in helper.
    fn admits(self, url: &Url) -> bool {
        let parts: Vec<String> = segments(url).map(str::to_lowercase).collect();
        let has = |any: &[&str]| parts.iter().any(|p| any.contains(&p.as_str()));
        match self {
            Self::Zoom => has(&["j", "w", "s", "my"]),
            Self::GoogleMeet => parts.len() == 1 && parts[0] != "tel",
            Self::Teams => has(&["meetup-join", "meet"]),
            Self::Telemost => parts.len() > 1 && parts[0] == "j",
            Self::Generic => true,
            _ => !parts.is_empty(),
        }
    }
}

fn segments(url: &Url) -> impl Iterator<Item = &str> {
    url.path().split('/').filter(|s| !s.is_empty())
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeetingLink {
    pub provider: Provider,
    /// As written in the event. This is what gets copied, so it never carries the person's address.
    pub text: String,
    url: Url,
    /// Whose calendar carried the link, for a provider that can preselect the account.
    account: Option<String>,
}

impl MeetingLink {
    /// Fields in order of preference. A named provider anywhere beats a bare link found earlier.
    pub fn detect(fields: &[Option<&str>], account: Option<&str>) -> Option<Self> {
        let mut fallback = None;
        for text in fields.iter().flatten().flat_map(|f| web_urls(f)) {
            let Ok(url) = Url::parse(text) else { continue };
            let provider = Provider::of_host(&url.host_str().unwrap_or_default().to_lowercase());
            // A known host with the wrong path is dropped, never demoted to a bare link.
            if !provider.admits(&url) {
                continue;
            }
            let link = Self { provider, text: text.into(), url, account: account.map(Into::into) };
            if provider != Provider::Generic {
                return Some(link);
            }
            fallback.get_or_insert(link);
        }
        fallback
    }

    /// The desktop app's own address, where one can be formed without guessing.
    pub fn app_url(&self) -> Option<String> {
        match self.provider {
            Provider::Zoom => {
                let mut parts = segments(&self.url);
                parts.find(|s| ["j", "w", "s"].contains(&s.to_lowercase().as_str()))?;
                let mut out = Url::parse("zoommtg://zoom.us/join").ok()?;
                out.query_pairs_mut().append_pair("confno", parts.next()?);
                if let Some((_, pwd)) = self.url.query_pairs().find(|(k, _)| k == "pwd") {
                    out.query_pairs_mut().append_pair("pwd", &pwd);
                }
                Some(out.into())
            }
            Provider::Teams if self.url.host_str()?.ends_with("teams.microsoft.com") => {
                let query = self.url.query().map(|q| format!("?{q}")).unwrap_or_default();
                Some(format!("msteams:{}{query}", self.url.path()))
            }
            _ => None,
        }
    }

    /// The link as written. Google Meet also gets the account, so the account chooser is skipped.
    pub fn web_url(&self) -> String {
        let account = match (&self.account, self.provider) {
            (Some(a), Provider::GoogleMeet) if !self.url.query_pairs().any(|(k, _)| k == "authuser") => a,
            _ => return self.text.clone(),
        };
        // Meet's own links keep `@` readable. `+` can't stay, as a server may read it as a space.
        let encoded: String = url::form_urlencoded::byte_serialize(account.as_bytes()).collect();
        let mut url = self.url.clone();
        let query = url.query().map(|q| format!("{q}&")).unwrap_or_default();
        url.set_query(Some(&format!("{query}authuser={}", encoded.replace("%40", "@"))));
        url.into()
    }
}

/// The address in a `mailto:` participant.
pub fn mail_address(participant: &str) -> Option<String> {
    let raw = participant.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map(|_| &participant[7..])?;
    let address = percent_decode(raw);
    address.contains('@').then_some(address)
}

/// Unlike form decoding, this leaves `+` alone.
pub fn percent_decode(text: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", text.replace('+', "%2B").replace('&', "%26")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

fn web_urls(text: &str) -> Vec<&str> {
    let ends = |c: char| c.is_whitespace() || "\"'<>«»".contains(c);
    let noise = |c: char| ".,;:)]}!?".contains(c);
    let lower = text.to_ascii_lowercase(); // Same byte offsets as `text`.
    let (mut found, mut at) = (vec![], 0);
    while let Some(start) = lower[at..].find("http").map(|i| i + at) {
        let end = text[start..].find(ends).map_or(text.len(), |i| i + start);
        let url = text[start..end].trim_end_matches(noise);
        if lower[start..].starts_with("http://") || lower[start..].starts_with("https://") {
            found.push(url);
        }
        at = end.max(start + 4);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(text: &str) -> Option<MeetingLink> {
        MeetingLink::detect(&[Some(text)], None)
    }

    #[test]
    fn providers() {
        use Provider::*;
        for (text, provider) in [
            ("https://us02web.zoom.us/j/8901234567", Zoom),
            ("https://zoom.us/w/123?pwd=xy", Zoom),
            ("https://acme.zoomgov.com/j/55", Zoom),
            ("https://meet.google.com/abc-defg-hij", GoogleMeet),
            ("https://teams.microsoft.com/l/meetup-join/19%3ameeting_Zm8", Teams),
            ("https://teams.live.com/meet/9312", Teams),
            ("https://acme.webex.com/acme/j.php?MTID=m1", Webex),
            ("https://meet.jit.si/DailyStandup", Jitsi),
            ("https://8x8.vc/room", Jitsi),
            ("HTTPS://WHEREBY.COM/Acme", Whereby),
            ("https://chime.aws/1234567890", Chime),
            ("https://global.gotomeeting.com/join/123456789", GotoMeeting),
            ("https://bluejeans.com/123456", BlueJeans),
            ("https://join.skype.com/abcdef", Skype),
            ("https://telemost.yandex.ru/j/12345678901234", Telemost),
            ("https://example.com/rooms/standup", Generic),
            ("https://notzoom.us/j/1", Generic),
            ("Join: https://zoom.us/download or https://zoom.us/j/42", Zoom),
        ] {
            assert_eq!(detect(text).map(|l| l.provider), Some(provider), "{text}");
        }
        for text in [
            "no links here at all",
            "mailto:someone@example.com",
            "https://zoom.us/download",
            "https://meet.google.com/tel/123",
            "https://teams.microsoft.com/downloads",
            "https://telemost.yandex.com/support",
            "http",
            "https://",
        ] {
            assert_eq!(detect(text), None, "{text}");
        }
    }

    #[test]
    fn precedence() {
        let two = [Some("https://example.com/first"), Some("https://meet.google.com/abc-defg-hij")];
        assert_eq!(MeetingLink::detect(&two, None).unwrap().provider, Provider::GoogleMeet);
        let bare = [None, Some("https://example.com/room"), Some("https://other.test/x")];
        assert_eq!(MeetingLink::detect(&bare, None).unwrap().text, "https://example.com/room");
    }

    #[test]
    fn where_a_url_ends() {
        for text in [
            "Dial in (https://whereby.com/acme).",
            "<a href=\"https://whereby.com/acme\">join</a>",
            "één\r\nhttps://whereby.com/acme\r\nline three",
        ] {
            assert_eq!(detect(text).unwrap().text, "https://whereby.com/acme");
        }
    }

    #[test]
    fn app_addresses() {
        for (text, app) in [
            ("https://us02web.zoom.us/j/8901234567", Some("zoommtg://zoom.us/join?confno=8901234567")),
            ("https://us02web.zoom.us/j/89?pwd=SeCrEt", Some("zoommtg://zoom.us/join?confno=89&pwd=SeCrEt")),
            (
                "https://teams.microsoft.com/l/meetup-join/19%3ameeting_Zm8?x=1",
                Some("msteams:/l/meetup-join/19%3ameeting_Zm8?x=1"),
            ),
            ("https://meet.google.com/abc-defg-hij", None),
        ] {
            assert_eq!(detect(text).unwrap().app_url().as_deref(), app);
        }
    }

    #[test]
    fn meet_opens_as_the_calendars_account() {
        for (text, account, web) in [
            ("https://meet.google.com/abc", "user@domain.com", "https://meet.google.com/abc?authuser=user@domain.com"),
            ("https://meet.google.com/abc?hs=1", "u@d.com", "https://meet.google.com/abc?hs=1&authuser=u@d.com"),
            ("https://meet.google.com/abc?authuser=1", "u@d.com", "https://meet.google.com/abc?authuser=1"),
            ("https://meet.google.com/abc", "a+b@d.com", "https://meet.google.com/abc?authuser=a%2Bb@d.com"),
            ("https://us02web.zoom.us/j/89", "u@d.com", "https://us02web.zoom.us/j/89"),
        ] {
            let link = MeetingLink::detect(&[Some(text)], Some(account)).unwrap();
            assert_eq!(link.web_url(), web);
            assert_eq!(link.text, text);
        }
    }

    #[test]
    fn participants() {
        assert_eq!(mail_address("mailto:user%40domain.com").as_deref(), Some("user@domain.com"));
        assert_eq!(mail_address("MAILTO:a+b@domain.com").as_deref(), Some("a+b@domain.com"));
        assert_eq!(mail_address("urn:uuid:1F2A"), None);
        assert_eq!(mail_address("é"), None);
    }
}
