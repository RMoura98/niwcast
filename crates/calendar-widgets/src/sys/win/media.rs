//! What is playing, from the session Windows itself shows in its volume panel.
use crate::sys::{MediaCommand, Track};
use niwcast_windows::{App, AppKind};
use windows::{
    core::Result,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::DataReader,
};

/// Windows counts in steps of 100 nanoseconds.
const TICKS: f64 = 10_000_000.0;
/// From 1601, where Windows starts counting, to 1970.
const EPOCH_SECONDS: f64 = 11_644_473_600.0;

fn session() -> Result<Session> {
    Manager::RequestAsync()?.join()?.GetCurrentSession()
}

pub fn track() -> Option<Track> {
    read(&session().ok()?).ok().filter(|t| !t.title.trim().is_empty())
}

fn read(session: &Session) -> Result<Track> {
    let about = session.TryGetMediaPropertiesAsync()?.join()?;
    let info = session.GetPlaybackInfo()?;
    let can = info.Controls()?;
    let playing = info.PlaybackStatus()? == Status::Playing;
    let rate = info.PlaybackRate().and_then(|r| r.Value()).ok().filter(|r| *r > 0.0).unwrap_or(1.0);
    let line = session.GetTimelineProperties()?;
    let duration = ((line.EndTime()?.Duration - line.StartTime()?.Duration) as f64 / TICKS).max(0.0);
    let mut position = (line.Position()?.Duration - line.StartTime()?.Duration) as f64 / TICKS;
    // Players report their position now and then, so add the time since.
    let reported = line.LastUpdatedTime()?.UniversalTime as f64 / TICKS - EPOCH_SECONDS;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    if playing && reported > 0.0 && now > reported {
        position += (now - reported) * rate;
    }
    let app = app_name(&session.SourceAppUserModelId()?.to_string());
    let artist = about.Artist()?.to_string();
    Ok(Track {
        title: about.Title()?.to_string(),
        artist: if artist.trim().is_empty() { app.clone() } else { artist },
        app,
        playing,
        position: position.clamp(0.0, duration),
        duration,
        rate,
        can_toggle: can.IsPlayPauseToggleEnabled()? || if playing { can.IsPauseEnabled()? } else { can.IsPlayEnabled()? },
        can_next: can.IsNextEnabled()?,
        can_previous: can.IsPreviousEnabled()?,
    })
}

/// `Spotify.exe`, `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`, `MSEdge` or `Chrome`.
fn app_name(id: &str) -> String {
    let tail = id.rsplit(['!', '\\']).next().unwrap_or(id);
    let name = tail.strip_suffix(".exe").unwrap_or(tail);
    match name.to_ascii_lowercase().as_str() {
        "msedge" => "Microsoft Edge".into(),
        "chrome" => "Google Chrome".into(),
        "app" => id.split(['_', '!']).next().and_then(|p| p.rsplit('.').next()).unwrap_or(name).into(),
        _ => name.into(),
    }
}

fn same(a: &Track, b: &Track) -> bool {
    a.title == b.title && a.artist == b.artist && a.app == b.app
}

/// The cover's media type and bytes, if that track is still the current one.
pub fn artwork(track: &Track) -> Option<(String, Vec<u8>)> {
    let session = session().ok()?;
    if !same(&read(&session).ok()?, track) {
        return None;
    }
    cover(&session).ok().filter(|(kind, bytes)| kind.starts_with("image/") && !bytes.is_empty())
}

fn cover(session: &Session) -> Result<(String, Vec<u8>)> {
    let stream = session.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?.min(8 * 1024 * 1024) as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let loaded = reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0; loaded as usize];
    reader.ReadBytes(&mut bytes)?;
    // Some players leave the type out, so look at the bytes.
    let kind = match bytes.get(..4) {
        Some([0x89, b'P', b'N', b'G']) => "image/png".into(),
        Some([0xff, 0xd8, ..]) => "image/jpeg".into(),
        _ => stream.ContentType()?.to_string(),
    };
    Ok((kind, bytes))
}

/// What the Windows shell opens to show the player, and draws its icon from.
fn player() -> Option<String> {
    let id = session().ok()?.SourceAppUserModelId().ok()?.to_string();
    player_target(&id, || niwcast_windows::open_windows().into_iter().map(|w| w.path).collect())
}

/// Older programs give their file's name, which only their open window leads back to.
fn player_target(id: &str, open: impl FnOnce() -> Vec<String>) -> Option<String> {
    if id.is_empty() {
        return None;
    }
    if !id.to_ascii_lowercase().ends_with(".exe") {
        return Some(format!("shell:AppsFolder\\{id}"));
    }
    let name = |path: &str| path.rsplit('\\').next().unwrap_or(path).to_lowercase();
    open().into_iter().find(|path| name(path) == name(id))
}

pub fn player_icon() -> Option<Vec<u8>> {
    let target = player()?;
    let app = App {
        id: target.clone(),
        name: String::new(),
        kind: AppKind::Desktop,
        path: None,
        subtitle: None,
        keywords: vec![],
        shell_target: target,
    };
    niwcast_windows::icon_png(&app, 64)
}

/// The player itself, or Windows' own while nothing plays.
pub fn open_player() -> std::result::Result<(), String> {
    match session() {
        Ok(_) => niwcast_windows::open_target(&player().ok_or("That player has no window to open.")?),
        Err(_) => niwcast_windows::open_target("mswindowsmusic:"),
    }
}

/// Does nothing if another track or player took over since the person saw the card.
pub fn media(command: MediaCommand, track: &Track) -> std::result::Result<(), String> {
    const GONE: &str = "That isn't playing any more.";
    let session = session().map_err(|_| GONE)?;
    let now = read(&session).map_err(|_| GONE)?;
    if !same(&now, track) || now.playing != track.playing {
        return Err(GONE.into());
    }
    let sent = match command {
        MediaCommand::Toggle if now.playing => session.TryTogglePlayPauseAsync().or_else(|_| session.TryPauseAsync()),
        MediaCommand::Toggle => session.TryTogglePlayPauseAsync().or_else(|_| session.TryPlayAsync()),
        MediaCommand::Next => session.TrySkipNextAsync(),
        MediaCommand::Previous => session.TrySkipPreviousAsync(),
    };
    match sent.and_then(|s| s.join()) {
        Ok(true) => Ok(()),
        _ => Err(format!("{} didn't accept that.", now.app)),
    }
}

#[cfg(test)]
mod tests {
    use super::{app_name, player_target};

    #[test]
    fn app_names() {
        for (id, name) in [
            ("Spotify.exe", "Spotify"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe!App", "ZuneMusic"),
            ("MSEdge", "Microsoft Edge"),
            ("C:\\Tools\\mpv.exe", "mpv"),
        ] {
            assert_eq!(app_name(id), name);
        }
    }

    #[test]
    fn players_are_found() {
        let open = || vec!["C:\\Windows\\explorer.exe".to_string(), "C:\\Apps\\Spotify\\Spotify.exe".to_string()];
        assert_eq!(player_target("MSEdge", open).unwrap(), "shell:AppsFolder\\MSEdge");
        assert_eq!(player_target("spotify.exe", open).unwrap(), open()[1]);
        assert_eq!(player_target("vlc.exe", open), None);
        assert_eq!(player_target("", open), None);
    }
}
