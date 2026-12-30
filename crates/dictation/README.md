# niwcast-dictation

Speech to text into the program in use. Speech is recognised on the PC itself.

Two crates, because the speech libraries are kept out of `niwcast.exe`:

| Folder | Package | What it is |
|---|---|---|
| `dictation/` | `niwcast-dictation` | The feature: recording, downloads, live text, inserting. Plain Rust |
| `dictation/helper/` | `niwcast-dictation-helper` | A small program that loads the speech model. Started for a transcription, ended when idle |

## Joining it to the app
1. Add both `crates/dictation` and `crates/dictation/helper` as workspace members. `helper` uses two files from `../src`, so keep it inside.
2. Build with `-p niwcast-dictation-helper` as well. Its build script fetches sherpa-onnx's prebuilt libraries (9 MB) from GitHub once,
   and cargo puts the DLLs next to the program.
3. These must sit next to `niwcast.exe`, also in an installer: `niwcast-dictation-helper.exe`, `sherpa-onnx-c-api.dll`, `onnxruntime.dll`.
   If the helper is missing, dictation says so and the rest of Niwcast is unaffected.
4. `ui/` goes to `ui/features/dictation`. `panel.html` loads `../../style.css`, `../../icons.js` and `../../bridge.js`.

It relies on two things: a hotkey calls `run("dictate", "open", "")` on key press without opening the panel, and a window with
`focus: false` never takes the keyboard.

## Commands and views
| Id | Title | What it does |
|---|---|---|
| `dictate` | Start Dictation | Starts, and finishes when run again. If dictation is off or has no model, it opens the view below instead |
| `models` | Dictation Models | View `models`: turn dictation on; choose, download or remove a model |

While dictating, a capsule with moving bars shows at the bottom of the screen (window `panel`). Enter finishes and Esc cancels; both also
appear on the capsule when the mouse is over it. **Enter is taken from all programs only while recording, Esc also while transcribing.**

Hold to talk works with the command's ordinary hotkey: the feature sees by itself when the keys are let go.

### Calls for other areas: `host.ask("dictation", ..)`
| Method | Arguments | Answer |
|---|---|---|
| `listen` | | Records, then answers with the text. **Blocks until the person finishes.** For a microphone button, as in AI chat |
| `finish`, `cancel` | | Ends the recording. After `cancel`, `listen` answers with an error |
| `state` | | `idle`, `listening` or `transcribing` |
| `models` | | `{ enabled, models: [{ id, name, summary, languages, downloadBytes, installedBytes, licence, credit, installed, chosen, progress }] }` |
| `download`, `remove`, `choose` | `{ id }` | |
| `cancelDownload`, `setEnabled` | `{ on }` for the second | |

Events: `models` (same shape as the call; about 5 a second during a download), `phase`, `levels` (21 numbers from 0 to 1).
`microphoneBlocked` answers whether Windows' privacy switches keep the microphone from desktop apps. It opens nothing.
A settings page can build Tinycast's download row from `models`, `download`, `cancelDownload` and `remove`.

## Settings
Tinycast's titles, choices and defaults. **Dictation is off until the person turns it on.**

| Key | Title | Default |
|---|---|---|
| `enabled` | Enable Dictation | off |
| `mode` | Shortcut behavior | `toggle`, or `pushToTalk` |
| `holdKey` | Hold a single key (extra) | off, `rightCtrl`, `leftCtrl` |
| `playSounds` | Play sounds | on |
| `engine`, `model` | Engine, Model | `parakeet`, `redux` |
| `language` | Language (Qwen only) | Auto |
| `idleRelease` | Release model from memory | 1 minute |
| `microphone` | Microphone | System default |
| `destination` | When finished | `paste`, `copy`, `both` |
| `liveInsertion` | Insert while recording | off |
| `adaptCapitalization` | Adapt capitalization | on |

`settings_schema()` changes with the settings (models per engine, Language, connected microphones), so read it again after a change.
Tinycast's "Shortcut" row is the hotkey of `dictation.dictate`.

### Stored data, in `data_dir()`
- `models/<id>/`: downloaded models. `.staging-*` folders are unfinished downloads and are removed at the next one.
- `volume.json`: exists only while the volume is lowered, so a crash can't leave it low.

## Privacy
- The microphone is open only between start and stop. While dictation is off, microphones aren't even listed.
- Recordings stay in memory, at most five minutes, and are never written to disk or sent.
- The only network request is the model download from GitHub, when the person picks it. Its size and SHA-256 are fixed in the code.
- The log gets the length of a recording and how long it took, never the words.
- There is no keyboard hook. "Hold a single key" checks that one key 50 times a second, and other keys only while it is down.

## Models
| Model | Download | On disk | Memory | 5 s of speech* | Languages | Licence |
|---|---|---|---|---|---|---|
| Parakeet Redux (default) | 183 MB | 389 MB | about 0.5 GB | 0.3 s | 25 | CC BY 4.0 |
| Parakeet Ultra | 488 MB | 672 MB | about 0.8 GB | 0.3 s | 25 | CC BY 4.0 |
| Qwen3-ASR 0.6B | 879 MB | 987 MB | about 1.4 GB | 1.2 s | 30, and 22 Chinese dialects | Apache 2.0 |

\* On the 4-core Linux machine used for testing, once loaded. Loading adds 1 to 3 s. Long recordings need more memory.
No model is part of Niwcast. The view shows the credit CC BY asks for. Both Parakeets include Portuguese.

## Different from Tinycast
- **Qwen 1.7B is missing**: sherpa-onnx offers no such model.
- **If a paste fails, the text goes to the clipboard** with a message. Tinycast drops it.
- Holding a single key offers the Ctrl keys only. Alt and the Windows key open menus, and Shift triggers Sticky Keys and Filter Keys.
- The start and stop sounds are our own.
- Silence is not sent to the model.
- A live piece that is being recognised when the person stops is awaited, not thrown away and done again.

## Tests
```
cargo test                          40 tests; no microphone, sound or network
cargo test --release -- --ignored   real speech and real archives; the tests say which variables they need
```
**Tested on Linux:** all of the logic; all three models on sample recordings through the real helper (English, French, Spanish, German,
Japanese and Arabic); 94 s of English, complete, in 4.4 s; faint noise, which gave no text; unpacking the three real archives; both pages in Chromium with
a stand-in for the app.

**Only compiled for Windows, never run:** the microphone, the volume, the sounds, the keys, the capsule's position, inserting into
programs, and the helper as a Windows program. The download from GitHub itself was done with curl, not with this code.

**Portuguese is not really tested.** The only sample here was a robotic computer voice: Ultra got most of it, Redux and Qwen much less.
That says little about a real voice, but Ultra may suit Portuguese better.

## Proof list
Set `NIWCAST_DICTATION_TEST_WAV` to a 16-bit WAV file before starting Niwcast. **It then plays that file instead of opening the microphone.**
Two recordings with their text are in `/mnt/project-files/niwcast/dictation-proof`. Keep them out of the repo.

| # | Do | Expect | Disturbs |
|---|---|---|---|
| 1 | `cargo test -p niwcast-dictation` | 40 pass | nothing |
| 2 | Run "Start Dictation" on a fresh profile | The setup view, nothing recorded | the panel |
| 3 | Turn dictation on, Enter on Parakeet Redux | Bytes count up, then "Unpacking...", then a message; the row says "In use" | 183 MB download |
| 4 | With the test file set and Notepad in front, press the hotkey, wait for the end of the file, press again | The capsule with moving bars, two short sounds, then the sentence in Notepad | **types into Notepad, borrows the clipboard, lowers the volume for a moment, plays two sounds** |
| 5 | The same, Esc instead of the second press | Nothing is typed, the volume is back | volume, one sound |
| 6 | The same, Enter instead of the second press | As 4, and Notepad gets no line break | as 4 |
| 7 | Type "Hello" in Notepad, then dictate | A space, then a lower-case first letter | as 4 |
| 8 | Shortcut behavior "Hold to talk": hold the hotkey, let go | As 4 | as 4 |
| 9 | "Insert while recording" with a file of 20 s or more with pauses | Text arrives in parts, without repeated words | as 4 |
| 10 | Look for `niwcast-dictation-helper.exe` in Task Manager after 4, and again after a minute | There, then gone | nothing |
| 11 | End `niwcast.exe` in Task Manager while recording, start it again | The volume comes back | volume |
| 12 | Without the test file, **only when Ascend wants to try it**: dictate a sentence | The words, and Windows' microphone sign only while recording | opens the microphone |

## New dependencies
| Name | Licence | For |
|---|---|---|
| sherpa-onnx 2.0.4 (helper) | Apache-2.0 | Runs the models |
| ONNX Runtime (a DLL that comes with it) | MIT | The same |
| cpal 0.18 | Apache-2.0 | The microphone, through WASAPI |
| ureq 3, sha2, bzip2, tar | MIT or Apache-2.0 | Download, check and unpack |
| windows 0.62.2 | MIT or Apache-2.0 | Volume, keys, screen |

The code is AGPL-3.0-only. Parts are ported from [Tinycast](https://github.com/abue-ammar/tinycast), Copyright (C) 2026 Abue Ammar;
each ported file names its source.
