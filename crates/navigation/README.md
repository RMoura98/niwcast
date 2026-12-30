# niwcast-navigation

Switch Windows for Niwcast. AGPL-3.0-only. Ported from [Tinycast](https://github.com/abue-ammar/tinycast)'s
`Features/WindowSwitcher`; each file names its source. The Windows code is new.

## 1. Commands and views

| Command id | Title | Does |
|---|---|---|
| `switch-windows` | Switch Windows | view `switch`: the open windows. Pressed again while the list is open, it moves one down |
| `switch-windows-backwards` | Switch Windows Backwards | the same list, and moves one up |

Neither has a shortcut until someone records one. The list shows what Alt+Tab shows, other desktops included, without Niwcast's own
windows. The app used last comes first with all its windows, and minimized windows come last. Typing searches titles and app names.

| Action | Keys | Does |
|---|---|---|
| Switch to Window | Enter | brings it to the front, restoring it first if needed |
| Minimize Window | Ctrl+Shift+M | the list stays open |
| Hide Application | Ctrl+Shift+H | minimizes all its windows, because Windows has no hidden apps |
| Quit Application | Ctrl+Shift+Q | asks all its windows to close, as their own Close buttons do. Rows leave when the windows do |

**Hold and release.** With the shortcut on Ctrl+Alt+W: hold Ctrl+Alt, press W to open the list and W again to move, then let go to switch.
One press alone leaves the list open for typing. A Hyper key shortcut moves along the list, but letting go of it doesn't switch.

For other areas: `host.ask("navigation", "appOf", { window })` gives the name of the app a window belongs to, or null.

## 2. Settings and data
`navigationEnabled`, on (Tinycast starts with it off). Nothing is stored, logged or sent.

## 3. Not included
- Search Menu Bar Items, Tinycast's third navigation command.
- Alt+Tab itself as the shortcut: Windows keeps it.
- Failures show at the bottom of the panel, where Tinycast opens a dialog.

## 4. Checks on the PC
Open two Notepad windows and minimize a third. **Use the actions on those only**, since Quit Application closes real windows.

1. `cargo test -p niwcast-navigation`. Shows small windows of its own for a moment and lists open windows without printing them.
2. Switch Windows lists the three with name and icon, and the minimized one last. Settings and one Store app such as Calculator show
   their own names and icons, not "Application Frame Host".
3. Enter on a window behind others brings it to the front with the keyboard in it. Then on the minimized one.
4. Record Ctrl+Alt+W for Switch Windows. Press it once and let go: the list stays. Then hold Ctrl+Alt and press W three times, and let go:
   the third window comes to the front.
5. Ctrl+Shift+M on a Notepad keeps the panel open and moves the row to the end. Ctrl+Shift+Q on it closes the Notepad windows.
6. A window on a second desktop is listed, and Enter goes there. Closed Store apps aren't listed.
7. Pick a window of a program that runs as administrator: it comes to the front, or a message says why not.

## 5. Tested, and only compiled

| | |
|---|---|
| Tested on Linux | 10 tests with pretend windows: order, search, the shortcut pressed again and let go, actions, closed windows |
| Tested under Wine 9 | the same, plus listing, naming, minimizing, restoring, focusing and closing windows that the test makes |
| Tested in Chromium | the page inside the app's own panel, with pretend answers |
| **Only compiled** | Store apps, other desktops, icons, windows of programs that run as administrator, reading the held keys while a real shortcut is down |
| Not tried on real Windows | everything |

## 6. Dependencies
`niwcast-core` (ranking), `niwcast-feature`, `niwcast-windows` (icons), `serde`, `serde_json`, `base64` and `windows` 0.62.2, all in the app already.
