# Calendar, widgets and camera

Area `calendar-widgets`, crate `niwcast-calendar-widgets`, `ui/features/calendar-widgets`. AGPL-3.0-only. Logic is ported from
Tinycast's `Features/Calendar`, `Features/Widgets` and `Features/Camera`; each ported file names its source.
The Windows parts, the pages and the calendar reader are new.

**Where the calendar comes from:** private iCalendar links that the person pastes (Google's "Secret address in iCal format", a
published Outlook calendar, or a public iCloud calendar). No sign-in, no app registration, read-only. Windows' own appointment store needs a
capability that ordinary desktop programs don't get. Google sign-in would need a registered Google Cloud project, and would allow adding events directly.

## 1. Commands and views

| Command | What it does | View |
|---|---|---|
| Open Camera | The camera in its own small window: Mirror, Switch Camera, Take Photo (copies it) | window `camera.html` |
| Manage Widgets | A gallery with a sample of each card: add, remove, replace, move, resize up to four, and undo the last change | `widgets` (custom) |
| Set Weather City | Finds one of 19,553 cities without the internet | `weather-city`, a list |
| World Clocks | The cities on the clock card | `clocks` and `add-clock`, lists |
| Track Flight, Flight Details | Choose a flight number; map, times, gates, progress | `flight-number`, a list; `flight` (custom) |
| My Schedule | Meetings by day; join, copy link, details | `schedule`, a list; `details` (custom) |
| Create Event | Opens a filled-in page in Google or Outlook, where the person saves it | `create` (custom) |
| Add Calendar | Paste a link | `add-calendar`, a list |
| Join Next Meeting, Copy Meeting Link, Open in Calendar, Manage Calendars | Only shown once there is a calendar | `calendars`, a list |

Also: meetings in search and on the empty search (`home_rows()`). The first of those rows is the join card from five minutes before a meeting, and its id starts
with `meeting-card:`. The app is to put that one before Favorites, already selected, and draw it large. Rows of meetings carry their calendar's `color`. Then the widget strip (`home` in `view.js`),
and an optional second icon by the clock with the next meeting.

The eleven cards: Weather, Flight Tracker, Agenda, World Clocks, Notes, AI Usage, AI Chat Sessions, Now Playing, Network, Memory Usage, CPU Usage. The strip starts empty, as in Tinycast.
Keys on it: left and right choose, Enter does the main action, Ctrl+Shift+Up/Down turns pages, Ctrl+= and Ctrl+- resize, Ctrl+Shift+Left/Right moves.
What the cards show is kept while the launcher is closed (`kept` in `cards.js`), so they come back as they were. The strip works without them, but is made for three
additions to the page context in `ui/app.js`: `ctx.focus()` gives the strip the keyboard, `ctx.showActions()` opens Actions, and `ctx.actions(list, { title })` has a second
argument for the menu's heading. The items in `list` carry a `symbol` and `divider`.

## 2. Settings and stored data

All settings are in `settings_schema()`, with Tinycast's titles and choices. These differ:
- "Join meetings from Niwcast" is "Join meetings from Tinycast" there. "Calendar in Menu Bar" is "Calendar in System Tray".
- Extra: Create Events In, Show Widgets, Flight Number, Flight Data Key, Clock, Temperature, Use sample data.

| Stored | Where |
|---|---|
| Calendar links and the flight key | `host.secret` (`calendars`, `flightKey`). A link is a password, so it is never shown, logged or put in an error |
| Events | Memory only, never on disk |
| The last forecast | `forecast.json` in `data_dir()` |
| Mirror on or off, last camera | The camera page's local storage |
| Card layout, city, clocks, hidden calendars | settings.json |

What goes online: each calendar's own link; the chosen city's position to MET Norway while the weather card shows; the flight number to AeroDataBox
(api.market) while a flight shows and a key is set. City search and the flight map are offline.
MET Norway asks apps to send a contact address or website. We send only `Niwcast/0.1.0`; **add the project's website once it is public** (`src/widgets/weather.rs`).

## 3. What Tinycast does that this doesn't

- **Creates events directly.** The links are read-only, so a filled-in web page opens instead.
- **Calendars from the system's own calendar app.** See the top.
- **Text beside the icon by the clock.** Windows has no place for it: "Meeting Title" draws the minutes left on the icon and puts the title in its tooltip.
- **Extension cards.** Notes, AI Usage and AI Chat Sessions are built (`others.rs`, `others.js`); they ask the notes and AI areas through `host.ask`.
- **Free flight data without a key.** Tinycast uses its own server, which isn't ours to use. The person needs their own AeroDataBox key.
- **Apple Maps.** The map is Natural Earth's outlines with the route drawn over them.

## 4. Proof list

Turn on **Use sample data** first: made-up meetings, weather and a flight, and real calendars are not read. **Never add Ascend's real calendar link in a test.**

Quiet:
1. `cargo test -p niwcast-calendar-widgets` on the PC. It also reads this PC's CPU, memory and network counters, clock format and browser list.
2. Manage Widgets: add Weather, Agenda, World Clocks and CPU. The strip above changes at once. Enter on a fifth asks which one to replace, and Ctrl+Z takes that back. Go back: the strip shows over the empty search, and typing hides it.
3. Up from the first result selects a card. Left and right move, Ctrl+Shift+Down turns the weather page, Down returns to the results. Space, letters and Esc still work as usual.
   Close and open the launcher: the cards come back without loading, and graphs keep their last minute. A right-click opens a card's Actions.
4. Swap in Network and Memory Usage. The graphs move once a second and agree roughly with Task Manager. Enter on one opens Task Manager.
5. My Schedule lists sample meetings by day. Details opens, Esc goes back.
6. Flight Details shows a map from Lisbon to New York with a plane on the route.
7. Set Weather City: "lisb" finds Lisbon. **With sample data off**, the card shows a real forecast. This is the first live request to MET Norway.
   Then Notes, AI Chat Sessions and AI Usage, with "Use sample data" on: two columns when wide, rings for the limits, one in yellow. "Hide note and chat titles"
   leaves only a count. With sample data off, a new note and a pretend chat show up on the next opening.
8. Settings: this area's page shows every field, and Flight Data Key is masked.
9. Hide the panel: the CPU use of Niwcast falls to about zero (the strip stops on `unmount`).

These disturb the person, so say so first:
10. **Camera light.** Open Camera: WebView2 asks once for permission, then the picture shows. The window appears only then, or after three seconds.
    The light goes out on Esc and on a click elsewhere, also before joining a meeting.
11. **Clipboard.** Take Photo replaces the clipboard with the picture, and pastes into Paint. World Clocks' Copy Time does the same with text.
12. **Browser tab.** Create Event opens a filled-in page (nothing is saved unless they save it). Join on a sample meeting opens example.com.
13. **Sound.** With music already playing, Now Playing shows title and cover; Play/Pause, Next and Previous control it.
    Open brings the player up, a track without a cover shows the player's icon, and with nothing playing Enter opens Media Player.
14. **Icon by the clock.** Calendar in System Tray set to Meeting Title: an icon appears. Its menu has a coloured ring or dot before each meeting, a camera before Join,
    and Calendar Settings. It goes away on Disabled.
    Alone: `cargo test -p niwcast-calendar-widgets -- --ignored` shows it for three seconds.
15. **A window by itself.** Auto Join, Confirm and Camera Preview on, with a local test calendar whose event starts in a minute: a question opens and joins only on Join.

## 5. Tested, and only compiled

Tested here, on Linux:
- 49 logic tests and 10 tests of the whole feature against a local calendar server: repeating events, time zones, moved and cancelled meetings, join links, reminders, layout, forecasts, flights.
- Every custom page in Chrome with the app's security policy, sample data and the real Rust calls behind it, driven by keyboard. The camera page with Chrome's pretend camera, including
  the photo on the clipboard, two cameras, no camera, and the join question. `cargo run --example calendar-widgets-preview <app-ui folder>` shows the pages again.

**Only compiled for Windows (`x86_64-pc-windows-gnu`), never run:** Now Playing and its buttons, CPU/memory/network readings, the icon by the clock and its menu, the browser list,
opening the player and its icon, the signs in the icon's menu, opening Zoom and Teams links in their apps, Windows' clock and temperature format, Open Task Manager.

**Never tried against the real service:** MET Norway and AeroDataBox (their formats are tested with written examples), and any real Google, Outlook or iCloud calendar.
**Never seen inside the app:** the strip and custom views were shown in a stand-in for the panel; WebView2's camera question is untested.

## 6. New dependencies

| Crate | Licence |
|---|---|
| base64 0.22, chrono 0.4, chrono-tz 0.10, iana-time-zone 0.1, rrule 0.14, ureq 3, url 2 | MIT or Apache-2.0 |
| windows-timezones 0.5 | (MIT or Apache-2.0) and Unicode-DFS-2016 |
| windows 0.62.2 | MIT or Apache-2.0 |

Data credits are in `data/NOTICE.txt`: GeoNames (CC BY 4.0), geonamescache (MIT), MET Norway (CC BY 4.0), Natural Earth (public domain), AeroDataBox. Please carry them into the app's own notices.
