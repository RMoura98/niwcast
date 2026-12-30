# niwcast-navigation

Switch Windows and Search Menu Bar Items for Niwcast. AGPL-3.0-only. Ported from
[Tinycast](https://github.com/abue-ammar/tinycast)'s `Features/WindowSwitcher` and `Features/MenuSearch`; each file names its source. The Windows code is new.

## 1. Commands and views

| Command id | Title | Does |
|---|---|---|
| `switch-windows` | Switch Windows | view `switch`: the open windows. Pressed again while the list is open, it moves one down |
| `switch-windows-backwards` | Switch Windows Backwards | the same list, and moves one up |
| `search-menu-items` | Search Menu Bar Items | view `menus`: the menus of the app in front. See below |

None has a shortcut until someone records one. The window list shows what Alt+Tab shows, other desktops included, without Niwcast's own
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

### Search Menu Bar Items
Everything for it is in `src/menus`, and its page is `ui/features/navigation/menus.js`. The list belongs to the app that was in front when it
opened, and Enter never acts on another one. The entry is looked up again before it is pressed, and nothing is sent if it is gone or greyed out.

| The app in front | What is listed |
|---|---|
| Has a menu bar drawn by Windows, such as Notepad++ or 7-Zip | Every entry that can be used now, with its shortcut. The app is told that its menus are about to open, as Windows does for a keyboard shortcut, so it fills them in. None appears on screen. Picking an entry sends what a click sends |
| Draws its own menu bar and describes it to screen readers (UI Automation) | What it describes. Many describe only the names, File and Edit, until a menu is open. Those are listed as "Opens menu", and Enter opens that menu in the app |
| Has no menu bar, runs as administrator, is waiting on a dialog, hangs, or is excluded | A sentence that says which |

Limits, as in Tinycast: 4,000 entries, 200 in one submenu, 20 levels, and about a second of reading.

## 2. Settings and data
`navigationEnabled`, on (Tinycast starts with it off), covers all three commands. `menuItemDisabledApps` is a list of program names such as
`keepass.exe` whose menus are never read. What a menu says is kept only while the page shows, and is never stored, logged or sent.

## 3. Not included
- Ribbons (Office, older File Explorer) and toolbar buttons. Only menu bars are searched.
- Menu entries that an app draws as pictures without a text.
- "Show Apple menu items": Windows has no menu that is the same in every app.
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

For Search Menu Bar Items, `cargo run -p niwcast-navigation --example read-menus -- 5` reads the app you bring to the front within 5 seconds and
prints only counts and the time taken. It presses nothing.

8. Run it on Notepad++ or 7-Zip File Manager: many entries, 0 closed menus.
9. Run it on Notepad, VS Code, File Explorer and a browser. Write down what each gives: this has never been tried on real apps.
10. In a new, empty Notepad++ or 7-Zip window, run the command, type `about` and press Enter: its About window opens. Nothing flashes before that.
11. In Notepad, pick File: its File menu opens and the arrow keys work in it.
12. With an About window still open in front, run the command: it says the app is waiting for an answer.
13. With Registry Editor in front: it says that it runs as administrator.
14. Add `notepad.exe` under Settings > Navigation > Excluded Applications: the page says menu search is turned off for it.

## 5. Tested, and only compiled

| | |
|---|---|
| Tested on Linux | 32 tests with pretend windows and menus: order, search, the shortcut pressed again and let go, actions, closed windows, limits, excluded apps, old lists |
| Tested under Wine 9 | the same, plus listing, naming, minimizing, restoring, focusing and closing windows that the test makes, and reading and pressing the menus of a window in the same program |
| Tested in Chromium | the page inside the app's own panel, with pretend answers. For menus: `node tests/menus.mjs <ui folder> <folder for pictures>` |
| **Only compiled** | Store apps, other desktops, icons, windows of programs that run as administrator, reading the held keys while a real shortcut is down, reading another program's menus, everything through UI Automation |
| Not tried on real Windows | everything |

## 6. Dependencies
`niwcast-core` (ranking), `niwcast-feature`, `niwcast-windows` (icons), `serde`, `serde_json`, `base64` and `windows` 0.62.2, all in the app already.
