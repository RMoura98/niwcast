# niwcast-ai

AI chat, its providers, plan usage, MCP servers and quick actions on selected text. Ported from Tinycast (AGPL-3.0,
github.com/abue-ammar/tinycast); each file names the ones it comes from. Everything is off until the person switches it on.

Join it as `crates/ai` and `ui/features/ai` (the `ui` folder). It needs `niwcast-feature` and **`niwcast-notes-snippets`** beside it: it reads and
replaces selected text through that crate's `TextBridge`. `niwcast_ai::create(host)` is the entry.

## Commands and views
| Command | Shows | |
|---|---|---|
| `ai:settings` | AI Settings (view `settings`) | There even while AI is off. Providers, installed apps, MCP servers, chat presets, quick actions |
| `ai:quick-ai` | Quick AI (view `quick`) | The search field is the message |
| `ai:ai-chat` | AI Chat (window `chat`, `chat.html`) | Saved chats on the left, one chat on the right. Its hotkey closes it again while it is in front. Size and place are remembered |
| `ai:history` | Chat History (view `history`) | Saved chats by day, with the chat itself beside the list |
| `ai:usage` | Plan Usage (view `usage`) | Limits of a Claude or ChatGPT plan |
| `ai:goto.providers`, `goto.presets.new`, `goto.servers`, `goto.actions.new` | AI Settings, at that place | The buttons in the Settings window run these |
| `ai:act.fixGrammar`, `act.rewrite`, `act.translate`, `act.summarize`, `act.custom-<id>` | Window `result` (`result.html`), or `progress` (`progress.html`) while it replaces | Only with Quick Actions on; chat can stay off. One at a time. Run them by hotkey on selected text |

Live search adds one row, `ask` (Ask AI "..."). **Tab in the launcher** (Tinycast's way into Quick AI with the typed text) is the app's to add:
`run("ask", "open", typed)`, or `run("quick-ai", "open", "")` when nothing is typed. "Use ... with" can use the same.

Files pasted in the launcher: `handOver(files)` from `ui/features/ai/view.js`, then open Quick AI. It attaches them once its chat is there.
Backspace in an empty field takes the last file away.

Keys in Quick AI: Enter send or stop, Ctrl+J continue in AI Chat, Ctrl+N new, Ctrl+Y history, Ctrl+P model, Ctrl+E reasoning, Ctrl+. stop,
Ctrl+R regenerate, Ctrl+Shift+C copy the last reply, Ctrl+T answer a tool question, Ctrl+Alt+, settings. The window has the same, plus Ctrl+F find,
Ctrl+G next match, Ctrl+B list, Ctrl+Tab next chat, Ctrl+O attach, Ctrl+K everything, Esc close.

Text and files not sent yet stay with their chat until Niwcast quits. The model picked in a chat is the one the next chat starts with.

## Settings and stored data
- Settings: `settings_schema()` has Tinycast's titles and choices. The model lists in it are dynamic: they are right after `host.commands_changed()`.
  Things that need lists and forms (providers, servers, presets, actions) are in the `settings` view.
- `config.json`: connections, apps, servers, presets, actions. No secrets.
- `chats.db`: conversations, including attached files. Not encrypted, like Tinycast's.
- `workspace/`: an empty folder the installed apps run in. Files a turn needs are removed when it ends.
- Secrets, through `host.secret`: `key.<id>`, `headers.<id>`, `env.<app>`, `mcp.<id>`. A page only learns that one is stored. A stored key or header
  isn't sent to an address other than the one it was entered for.
- Backup collections: `chats` (sensitive), `presets`, `actions`. Connections and MCP servers are left out: a server can be a program to run.

## What leaves the PC, and when
Only after a person sends a message, runs a quick action or presses Get Models or Test. Besides that:
- a chat's first answer is followed by one small request to name it, to the same model. **It counts as usage**, as in Tinycast;
- opening AI asks each app that is on for its sign-in and models, and starts the MCP servers that are on;
- with Usage alerts on and Claude or Codex on, that app is asked for its plan limits every 3 minutes. No model is called.

## Different from Tinycast
| | |
|---|---|
| Apple Intelligence, Apple's translator | macOS only. Translate uses the chosen model |
| MCP with Claude, Codex and OpenCode | Tinycast gives each app the servers and their secrets. Here the app gets one local address with a password for that turn, and Niwcast makes the calls. Secrets and the permission question stay in Niwcast |
| Usage in the menu bar | An icon in the system tray, off until turned on in Settings. Windows has no room for text there, so the icon fills up and its tooltip has the numbers. The menu is Windows' own, so it has text instead of meters, and Reset Limits opens Plan Usage, which asks first |
| Formulas | Common LaTeX, drawn by the browser. One it can't read shows as written |
| Chat sync between Macs | Through the app's backup collections |
| Recording a shortcut per quick action | In the app's hotkey settings |
| Editing an action, Replace or Preview | In AI Settings, reached from the action's Customize… or Add… in Settings, not inside the Settings page |
| Custom quick actions | Also part of a backup file. Tinycast only syncs them |
| Export of a chat | A Markdown file, through Windows' save dialog |
| A tool question nobody sees | Opens the AI Chat window after 1.5 seconds |
| Codex follow-ups | Tinycast keeps one Codex thread per chat. Here each turn sends the chat again |
| Brand marks beside models | Left out: names only |
| "Enable Quick Actions?" question | Left out: Windows has no permission to ask for |

## Proof list for the PC
**Nothing here may use Ascend's money.** Steps 1 to 6 use the pretend model in this crate. Steps marked (account) use the person's own plan or key,
so ask first. Everything opens Niwcast's windows; 5 and 6 also type in a Notepad window you open for it.

For steps 1 to 6: `cargo run -p niwcast-ai --example ai-preview -- <repo>\ui` prints an address such as `http://127.0.0.1:51234/...`. Leave it running;
its `/v1` is a pretend provider that costs nothing.
1. AI Settings, Enable AI, Add OpenAI Compatible, address `http://127.0.0.1:<port>/v1`, no key, Get Models. Expect "2 models found". Pick one, Save. Expect no
   console window to flash at any time.
2. Quick AI: type, Enter. Expect a streaming reply with a table, code, a formula and two suggestion buttons. Enter while it streams stops it ("Cancelled").
3. Ctrl+J. Expect the AI Chat window with the same chat. Close it, open AI Chat again within 5 minutes: same chat. Restart Niwcast: still in Chat History.
4. Save a connection with a made-up key such as `sk-test-niwcast`, then search `%LOCALAPPDATA%\app.niwcast.launcher` and the log for that text.
   Expect it nowhere in the clear. Remove the connection.
5. Enable Quick Actions, give Fix Grammar a hotkey. In Notepad select a sentence and press it. Expect the sentence to be replaced, and the
   clipboard to be as before. With nothing selected, expect "Select some text first."
6. Rewrite on a selection: the result window shows the changes in red and green. Enter replaces, Esc leaves the text alone.
   Expect it beside the pointer and whole on the screen, with the keyboard, growing with a long answer (Summarize on a page of text). A click elsewhere closes it.
   With Translate, opening the language list must not close it. While Fix Grammar works, a small message at the bottom shows Cancel; Notepad must keep the keyboard
   and its selection, and Cancel must leave the text alone.
7. MCP: add a command server such as `npx -y @modelcontextprotocol/server-everything` (it downloads from npm, so ask first), press Test. Expect a number of tools and no window.
   Quit Niwcast and check in Task Manager that its `node` is gone.
8. (account) Enable Claude or Codex in AI Settings. Expect the account, plan and models. Plan Usage shows the limits. Neither calls a model.
   Settings, AI, "Show usage in system tray": an icon by the clock fills up with the fullest limit, black on a light taskbar and white on a dark one, also after
   switching the taskbar's colour. Its menu lists the limits; pinning one in the submenu changes the icon. Turning it off, or AI off, takes the icon away.
   The icon code moved out of the calendar's crate, so check that one too: next meeting on the icon, its menu, and both icons at once.
9. (account) Send one short message through it. Never press Reset ChatGPT limits: it spends a real reset.

10. AI Chat with the pretend model: copy cells in Excel and paste. Expect text, not a picture. Copy a picture and paste: a picture. Resize and move the window, close it,
   open it: same size and place, also after a restart, and on a screen that is gone it comes back to one that is there. It can't get smaller than 680 by 440.
11. Give AI Chat a hotkey. Press it twice: the window opens, then closes. Click another app with the window still open and press it: the window comes to the front.
12. In the window's menu, Export as Markdown: the save dialog belongs to the window, Cancel writes nothing, Save writes the file.
13. With the server of step 7, ask something that uses a tool in Quick AI and close it at once. Expect the AI Chat window to come up with the question.

## Tested, and only compiled
Tested on Linux with `cargo test` (fake provider, fake apps, fake MCP servers over HTTP with sign-in and over standard input): sending, streaming, stopping,
regenerating, naming, history and search, backup, key handling, tools and their question, all five apps, plan limits, the reset confirmation, quick actions
with a pretend selection. The pages were used in Chrome with `examples/ai-preview.rs`, in dark and light. Rewrite, Fix Grammar and
Summarize were run in the whole app on Linux with that pretend model and a pretend selection: the panel, its keys, a click elsewhere, the small message, its Cancel and a provider's error.

**Only compiled for Windows, never run there:** the save dialog, the remembered window place, the chat window closing by hotkey, pasting from Office, the usage icon and its menu, starting and ending programs without a console window (Job Objects), finding apps installed as `.cmd`,
the language of the PC, where the result panel and the small message appear, and quick actions on real selected text. **Never tried anywhere:** a real provider, a real Claude, Codex, Grok, OpenCode or Cursor, a real
MCP sign-in, dictation from the message field. Formats of the apps' output follow Tinycast's code, so a newer version of an app may differ.

## New dependencies
`ureq` 3, `url`, `uuid`, `sha2`, `base64`, `regex`, `serde`, `serde_json`, `windows`: MIT or Apache-2.0. `rusqlite`: MIT, with SQLite (public domain). No JavaScript libraries.
