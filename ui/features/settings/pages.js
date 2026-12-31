'use strict';
// Which settings exist and where they go. Sections, order and wording follow Tinycast (AGPL-3.0):
// Features/Settings/{SettingsTab,SettingsSearchCatalog}.swift and each feature's Settings folder.
//
// A row is [title, help, kind, note]. It becomes a live control when a feature's settings_schema has a field with
// that title, and is greyed out until then. `kind` only decides what the greyed-out row looks like: 'toggle',
// 'button', or the value a menu would show.
// `area` says which features belong to a page. `key` tells two pages of one feature apart, by command or field key.
const KIND_OFF = 'Disables the feature and its associated shortcuts.';
const NIWCAST_PAGES = [
  { section: 'General', pages: [
    { id: 'general', title: 'General', icon: 'sliders', tint: 'gray', area: /^general$/, words: 'preferences', groups: [
      { title: 'Global Shortcuts', custom: 'panelShortcut', find: [['Show Launcher', 'hotkey shortcut summon palette']] },
      { title: 'General', rows: [
        { custom: 'language', title: 'Language', words: 'translation locale german spanish french japanese korean portuguese russian chinese' },
        { custom: 'launchAtLogin', title: 'Launch at login', words: 'startup start boot windows' },
        ['Show in system tray', 'Shortcuts still work when the tray icon is hidden.', 'toggle', 'icon hide menu bar'],
        { custom: 'autoUpdates', title: 'Automatically check for updates', words: 'software' },
        ['Pop to Root Search', 'After the launcher closes.', 'Immediately', 'reset timeout back'],
        ['Escape Key Behavior', 'When the search field is empty.', 'Navigate back or close window', 'esc back close'],
        ['Close when another window is clicked', '', 'toggle', 'blur focus hide'],
        ['Auto-switch input source', 'While the launcher is open.', 'None', 'keyboard layout language'],
        { custom: 'welcome', title: 'Welcome guide', words: 'onboarding setup first run intro tour' },
      ] },
      { title: 'Appearance', rows: [
        ['Appearance', '', 'Dark', 'light mode theme'],
        ['Glass background', '', 'toggle', 'blur transparent acrylic'],
        ['Icon style', '', 'Colorful', 'icons theme'],
        ['Show animations', '', 'toggle', 'motion transitions'],
        ['Interface size', 'Resizes the launcher and its panels, but not Settings.', 'Default', 'text font scale zoom bigger'],
        ['Window mode', 'Choose how the launcher opens.', 'Expanded', 'compact slim small'],
        ['Follow the cursor across displays', '', 'toggle', 'monitor screen'],
        ['Drag to move the launcher', 'Move the launcher by dragging the search bar.', 'toggle', 'position'],
      ] },
      // `takes`: these settings are drawn by the group itself. `when`: only while a general setting has this value.
      { title: 'Compact Bar Shortcuts', custom: 'compactBar', takes: /^barButton/, when: ['windowMode', 'compact'], find: [['Compact Bar Shortcuts', 'compact bar buttons slot']] },
      { title: 'Hyper Key', custom: 'hyper', find: [['Hyper Key', 'modifier remap caps lock capslock'], ['Quick Press', 'tap escape'], ['Include Shift', 'modifier chord']] },
      { title: 'Calculator', rows: [['Number format', 'With a decimal comma, use ; to separate arguments.', 'System', 'decimal comma separator thousands']] },
      { title: 'Search', rows: [
        ['Show suggestions', 'Shows your most-used items when the search field is empty.', 'toggle', 'frequent recent'],
        ['Search sensitivity', 'A lower value allows less exact matches.', 'Medium', 'fuzzy strict typo'],
        { custom: 'ranking', title: 'Learned ranking', words: 'reset history order privacy' },
      ] },
      { title: 'Deeplinks', custom: 'links', footer: 'Commands you chose Always Allow for when a link asked to run them.', find: [['Deeplinks', 'link url niwcast:// allow automation']] },
    ] },
    { id: 'sync', title: 'Sync', icon: 'cloud', tint: 'cyan', words: 'onedrive folder cloud other pcs', custom: 'sync',
      find: [['Sync with a folder', 'turn on enable onedrive dropbox'], ['Synced Content', 'notes snippets clipboard'], ['Synced PCs', 'devices computers'], ['Delete Synced Data', 'reset erase remove']] },
    { id: 'permissions', title: 'Permissions', icon: 'shield', tint: 'blue', words: 'privacy access grant', custom: 'permissions',
      find: [['Microphone', 'dictation recording'], ['Camera', 'webcam preview']] },
  ] },
  { section: 'Launcher', pages: [
    { id: 'applications', title: 'Applications', icon: 'apps', tint: 'cyan', key: /application|searchscope/i, words: 'apps index', groups: [
      { rows: [['Enable Applications', KIND_OFF, 'toggle', 'hide apps visibility']] },
      { title: 'Search Scopes', rows: [['Folders', 'Start menu and Store apps are always included.', 'list:folder', 'indexed locations add folder']] },
      { title: 'Applications', custom: 'apps', find: [['Aliases and shortcuts', 'alias hotkey per app hide']] },
    ] },
    { id: 'windows-settings', title: 'Windows Settings', icon: 'gear', tint: 'gray', area: /settings-pages|windows-settings|^general$/, key: /windowssettings|settings-|setting:|ms-/i, words: 'panes preferences control panel', groups: [
      { rows: [['Enable Windows Settings', KIND_OFF, 'toggle', 'hide panes visibility']] }, { title: 'Windows Settings', custom: 'commands' },
    ] },
    { id: 'system-actions', title: 'System Actions', icon: 'bolt', tint: 'orange', area: /system/, key: /system|sleep|lock|restart|shut|volume|trash|recycle|sign|hibernate|mute|eject|desktop|theme|dark/i, words: 'sleep lock restart shut down empty recycle bin', groups: [
      { rows: [['Enable System Actions', KIND_OFF, 'toggle', 'hide visibility']] }, { title: 'System Actions', custom: 'commands' },
    ] },
    { id: 'commands', title: 'Commands', icon: 'terminal', tint: 'graphite', area: /^general$|^niwcast$|^settings$|custom-?commands|commands|files/, key: /command|script/i, words: 'custom script shell terminal', groups: [
      { rows: [['Enable Commands', KIND_OFF, 'toggle', 'hide visibility']] },
      { title: 'Commands', custom: 'commands' },
      { title: 'Custom Commands', rows: [
        ['Enable custom commands', 'Run your own scripts from the launcher.', 'toggle', 'script shell'],
        ['Show in launcher', '', 'toggle', 'hide search'],
        ['Add Custom Command', '', 'button:Add…', 'new script shell shortcut', ['Create Custom Command', 'New Custom Command']],
        { custom: 'list', list: 'customCommands', title: 'Custom Commands', words: 'edit delete' },
        ['Import Raycast Scripts', 'Import reads a folder of Raycast script commands.', 'button:Import…', 'folder directory migrate', []],
      ] },
    ] },
    { id: 'quicklinks', title: 'Quicklinks', icon: 'link', tint: 'blue', area: /quicklink/, key: /quicklink/i, words: 'url bookmark link', groups: [
      { title: 'Quicklinks', rows: [
        ['Enable quicklinks', 'Open saved links and searches from the launcher.', 'toggle', 'url bookmark'],
        ['Show in launcher', '', 'toggle', 'hide search'],
        ['Add Quicklink', '', 'button:Add…', 'new url bookmark alias', ['Create Quicklink', 'New Quicklink']],
        { custom: 'list', list: 'quicklinks', title: 'Your quicklinks', words: 'edit delete' },
      ] },
      { title: 'Commands', custom: 'commands' },
      { title: 'Behaviour', rows: [
        ['Open in a new window', 'Where the app supports it.', 'toggle', 'browser tab'],
        ['Pass selected text as argument', 'Fills the first argument when a shortcut opens the quicklink.', 'toggle', 'selection'],
        ['Confirm before deleting', "From the launcher's Actions menu.", 'toggle', 'ask delete prompt'],
      ] },
      { title: 'Import & Export', rows: [
        ['Import quicklinks', 'From a JSON file; duplicates are skipped.', 'button:Import…', 'json restore', ['Import Quicklinks']],
        ['Export quicklinks', 'To a JSON file.', 'button:Export…', 'json backup', ['Export Quicklinks']],
      ] },
    ] },
    { id: 'fallbacks', title: 'Fallbacks', icon: 'fallback', tint: 'gray', area: /fallback/, key: /fallback/i, words: 'no results empty search web order', groups: [
      { title: 'Fallbacks', custom: 'list', list: 'fallbacks', footer: 'Shown below every search as “Use … with”. Includes quicklinks that take text.', find: [['Fallback order', 'move up down off']] },
    ] },
    { id: 'widgets', title: 'Widgets', icon: 'widgets', tint: 'indigo', area: /widget/, key: /widget|weather|clock|flight|temperature|sample/i, words: 'weather clocks agenda memory network cpu now playing flight notes ai usage chat sessions', groups: [
      { title: 'Launcher', footer: 'With search empty, press ↑ for widgets or ↓ for results.', rows: [
        ['Show Widgets', 'Choose up to four widgets.', 'toggle', ''],
        ['Hide note and chat titles', '', 'toggle', 'privacy'],
        ['Show Widgets in Compact Mode', 'When search is empty, widgets replace the shortcut buttons.', 'toggle', ''],
      ] },
      { title: 'Widgets', custom: 'list', list: 'widgets', footer: 'Up to four, in this order from left to right.', find: [['Widget order', 'move choose add remove']] },
      { title: 'World Clocks', rows: [['Clock', '', 'Same as Windows', '12 24 hour time format'], ['Add Clock', '', 'button:Add…', 'time zone city'], { custom: 'list', list: 'clocks', title: 'World Clocks', words: 'time zone order remove' }] },
      { title: 'Weather', rows: [['Weather City', '', 'button:Choose…', 'location forecast', ['Set Weather City']], ['Temperature', '', 'Same as Windows', 'celsius fahrenheit']] },
      { title: 'Flight Tracker', rows: [['Flight Number', '', 'text', 'plane'], ['Flight Data Key', '', 'text', 'api']] },
      { title: 'Commands', custom: 'commands' },
    ] },
  ] },
  { section: 'Features', pages: [
    { id: 'clipboard', title: 'Clipboard', icon: 'clipboard', tint: 'indigo', area: /clipboard|^general$|^niwcast$/, key: /clip|paste/i, words: 'paste history copy', groups: [
      { rows: [['Enable Clipboard History', 'Keep copied items ready to reuse.', 'toggle', 'disable turn off monitor record privacy']] },
      { title: 'Commands', custom: 'commands' },
      { title: 'History', rows: [
        ['Keep history for', '', '3 Months', 'retention delete privacy expire'],
        ['Search text in images and PDFs', 'Recognized on this PC while idle.', 'toggle', 'ocr recognize scan screenshot'],
        ['Default action', '↵ does this, and Paste takes its shortcut.', 'Paste', 'enter return copy'],
      ] },
      { title: 'Excluded Applications', footer: "Copies from these apps aren't recorded.", rows: [
        ['Excluded Applications', '', 'list:app', 'password manager ignore privacy'],
        ['Clear history', 'Removes every entry except pinned ones.', 'button:Clear…', 'delete erase wipe', ['Clear Clipboard History', 'Delete All Entries']],
      ] },
    ] },
    { id: 'snippets', title: 'Snippets', icon: 'braces', tint: 'brown', area: /snippet/, key: /snippet|expan/i, words: 'expansion keyword text replacement template', groups: [
      { title: 'Snippets', rows: [
        ['Enable snippets', 'Expand templates from the launcher or by keyword.', 'toggle', 'keystrokes'],
        ['Show in launcher', '', 'toggle', 'hide search'],
        ['Default action', '↵ does this, and Paste takes its shortcut.', 'Paste', 'enter return copy'],
      ] },
      { title: 'Commands', custom: 'commands' },
      { custom: 'snippetProblems' },
      { title: 'Library', rows: [['New Snippet', '', 'button:Add…', 'keyword', ['Create Snippet']], { custom: 'list', list: 'snippets', title: 'Your snippets', words: 'edit delete' }, ['Snippets Folder', '', 'button:Choose…', 'location path files']] },
    ] },
    { id: 'file-search', title: 'File Search', icon: 'filesearch', tint: 'blue', area: /file/, key: /file|index|scope|ignore|hidden|folder/i, words: 'files folders find disk', groups: [
      { title: 'File Search', rows: [
        ['Enable File Search', 'Indexes your disk for instant results.', 'toggle', 'index root search'],
        ['Include file results in the launcher', '', 'toggle', 'show results'],
      ] },
      { title: 'Index', rows: [['Indexed Items', '', 'button:Rebuild Index', 'refresh reindex', ['Rebuild Index', 'Rebuild File Index']]] },
      { title: 'Commands', custom: 'commands' },
      { title: 'Search Scopes', rows: [['Search Scopes', 'Folders to search. ~ is your home folder.', 'list:folder', 'folders home whole disk'], ['Include hidden files', 'Files and folders that Windows hides.', 'toggle', 'invisible']] },
      { title: 'Ignore Patterns', rows: [['Ignore Patterns', 'Such as node_modules or *.tmp. Put ! in front to include one again.', 'list:pattern', 'exclude glob skip']] },
    ] },
    { id: 'window-management', title: 'Window Management', icon: 'window', tint: 'mint', closed: true, words: 'tile halves thirds maximize snap layouts',
      banner: ['Not done for now', 'Windows already has this built in: Snap (Win + arrow keys), Snap Layouts (Win + Z) and Alt + Tab. Nothing on this page works yet.'], groups: [
      { rows: [['Enable window management', 'Moves the last window you used.', 'toggle', 'tile']] },
      { title: 'Options', rows: [
        ['Cycling', '', 'Off', 'repeat thirds halves displays'],
        ['Gap between windows', 'Between tiled windows and screen edges.', '0 px', 'padding spacing margin'],
        ['Wrap around displays', 'Moving past the last display returns to the first.', 'toggle', 'next previous monitor'],
        ['Keep aspect ratio', "Off keeps a window's size when it moves to another display.", 'toggle', 'scale resize'],
        ['Shortcut preset', "Fills in another app's shortcuts. Others stay as they are.", 'Choose…', 'defaults import'],
      ] },
      { title: 'Window Layouts', footer: 'Save an arrangement, then restore it with one shortcut.', rows: [
        ['Show layouts in launcher', '', 'toggle', 'hide search'], ['New Layout', '', 'button:Add…', 'create preset'],
        ['Create Layout from Current Windows', '', 'button:Capture…', 'snapshot'],
      ] },
      { title: 'Rooms', footer: "Save a project's windows as a room, then walk into it with one shortcut.", rows: [
        ['Show rooms in launcher', '', 'toggle', 'hide search'], ['New Room', '', 'button:Add…', 'create project'],
      ] },
      { title: 'Custom Sizes', rows: [['New Custom Size', '', 'button:Add…', 'resize dimensions pixels percent']] },
    ] },
    { id: 'navigation', title: 'Navigation', icon: 'swap', tint: 'graphite', area: /navigation/, words: 'window switch focus menu bar', groups: [
      { rows: [['Enable navigation', 'Switch windows and search menu bar items.', 'toggle', 'window switcher']] },
      { title: 'Search Menu Bar Items', rows: [['Excluded Applications', 'Niwcast never reads the menus of these apps.', 'list:app', 'menu privacy ignore']] },
      { title: 'Commands', custom: 'commands' },
    ] },
    { id: 'notes', title: 'Notes', icon: 'note', tint: 'yellow', area: /note/, key: /note|markdown|format/i, words: 'markdown scratchpad floating', groups: [
      { rows: [['Enable Notes', 'Plain Markdown in a floating editor.', 'toggle', 'scratchpad']] },
      { title: 'Options', rows: [
        ['Render Markdown', 'Formats as you type.', 'toggle', 'formatting preview raw source'],
        ['Show Formatting Bar', '', 'toggle', 'toolbar buttons bold heading'],
        ['Show in System Tray', 'Right-click the icon to create or search notes.', 'toggle', 'menu bar icon'],
        ['Notes Folder', '', 'button:Choose…', 'location path files'],
      ] },
      { title: 'Commands', custom: 'commands' },
    ] },
    { id: 'calendar', title: 'Calendar', icon: 'calendar', tint: 'red', area: /calendar/, key: /calendar|meeting|event|schedule|join|agenda|camera|tray|days|launcher|hide|create/i, words: 'meetings events zoom join schedule', groups: [
      { title: 'Calendar', rows: [
        ['Join meetings from Niwcast', "Reads events for join links. Nothing leaves this PC.", 'toggle', 'zoom meet teams'],
        ['Show in launcher', '', 'toggle', 'hide search'],
        ['Create Events In', '', 'Google Calendar', 'outlook new event'],
        ['Upcoming meetings in launcher', '', '3 next', 'count limit events'],
      ] },
      { title: 'Calendars', rows: [['Add Calendar', 'Paste its private iCal address.', 'button:Add…', 'ical ics address google outlook'], { custom: 'list', list: 'calendars', title: 'Calendars', words: 'hide show remove' }] },
      { title: 'Joining', rows: [
        ['Show the meeting card', 'Before and after a meeting starts.', '5 minutes', 'timing early reminder'],
        ['Auto Join Meetings', 'As they start.', 'toggle', 'automatic'],
        ['Only join known meeting services', '', 'toggle', 'zoom meet teams links'],
        ['Confirm before joining', '', 'toggle', 'ask prompt'],
        ['Camera Preview', 'Before joining a meeting.', 'toggle', 'webcam mirror video'],
        ['Open Meeting Links In', 'When no meeting app handles the link.', 'Default Browser', 'chrome edge firefox'],
      ] },
      { title: 'System Tray', rows: [
        ['Calendar in System Tray', 'Separate from the Niwcast icon.', 'Disabled', 'menu bar date', ['Calendar in Menu Bar']],
        ['Days to Show', 'In the menu, My Schedule and launcher search.', 'Today', 'tomorrow week range agenda'],
        ['Show Upcoming Events', 'When the next event appears.', 'Today', 'title'],
        ['Only show events with meetings', '', 'toggle', 'links filter'],
        ['Hide when there are no upcoming events', '', 'toggle', 'empty idle'],
        ['Hide Current Event', 'Once it has started.', 'Automatically', 'started time left'],
      ] },
      { title: 'Commands', custom: 'commands' },
    ] },
    { id: 'emoji', title: 'Emoji & Symbols', icon: 'emoji', tint: 'orange', area: /emoji|^general$|^niwcast$/, key: /emoji/i, words: 'picker character unicode smiley', groups: [
      { rows: [['Enable Emoji Search', 'Find and insert emoji and symbols.', 'toggle', 'disable turn off picker']] },
      { title: 'Commands', custom: 'commands' },
      { title: 'Appearance', rows: [['Emoji Skin Tone', '', '👋', 'color default'], ['Column Count', '', '10', 'columns density zoom']] },
    ] },
    { id: 'dictation', title: 'Dictation', icon: 'wave', tint: 'pink', area: /dictation/, words: 'speech voice transcription microphone', groups: [
      { rows: [['Enable Dictation', 'Transcribe speech on your PC with a local model.', 'toggle', ''], { custom: 'microphone', title: 'Microphone access required', words: 'privacy permission' }] },
      { title: 'Shortcut', rows: [['Shortcut behavior', '', 'Toggle', 'hold'], ['Play sounds', 'Play a sound when recording starts and stops.', 'toggle', 'chime beep audio']] },
      { title: 'Commands', custom: 'commands' },
      { title: 'Model', rows: [['Engine', '', 'Choose…', 'parakeet whisper'], ['Model', '', 'None', ''], ['Language', '', 'Auto', '']] },
      { title: 'Downloads', custom: 'dictationModels', find: [['Dictation models', 'download remove speech parakeet whisper']] },
      { title: 'Memory', rows: [['Release model from memory', 'Releasing it when idle frees memory. The next dictation takes a moment longer.', 'After 5 minutes', '']] },
      { title: 'Output', footer: 'Press Enter to finish dictating or Esc to cancel. Protected fields may refuse insertion.', rows: [
        ['Microphone', '', 'System default', ''], ['When finished', '', 'Paste', ''],
        ['Insert while recording', 'Paste each chunk as you speak, instead of only when finished.', 'toggle', 'live streaming'],
        ['Adapt capitalization', 'Match the first letter to the text before the cursor.', 'toggle', 'uppercase lowercase'],
      ] },
    ] },
    { id: 'ai', title: 'AI', icon: 'sparkle', tint: 'purple', area: /^ai$|ai-chat|^chat$|mcp/, words: 'chat quick ai llm model openai anthropic', groups: [
      { rows: [['Enable AI', 'Nothing is loaded or sent while it is off.', 'toggle', 'chat llm'], ['Providers', 'No external providers ready', 'button:Manage…', 'api key connection base url ollama', ['Manage Providers', 'AI Providers']],
        { custom: 'list', list: 'providers', title: 'Your providers', words: 'api key edit remove' }] },
      { title: 'Default', footer: 'Only the selected provider is contacted.', rows: [['Default model', '', 'None', 'llm gpt claude'], ['Reasoning effort', '', 'Default', 'thinking']] },
      { title: 'Chat', rows: [
        ['Web search', 'Prompts go to a search engine.', 'toggle', 'browse internet'],
        ['Suggested replies', 'Next steps the model offers as buttons after a reply.', 'toggle', 'choices follow-up'],
        ['Expand thinking', 'Thinking blocks start expanded instead of collapsed.', 'toggle', 'reasoning collapse'],
        ['Tool call rounds', '', '10', 'mcp tools limit'],
      ] },
      { title: 'Usage', rows: [['Show usage in system tray', 'An icon next to the clock that fills up with your plan.', 'toggle', 'claude codex chatgpt plan limits menu bar icon'], ['Usage alerts', 'A notice when a limit reaches 80 or 95 percent, and when a nearly spent one resets.', 'toggle', 'claude codex plan limits']] },
      { title: 'Conversations', footer: 'Conversations stay on this PC, outside settings backups.', rows: [
        ['Opens to', 'What Quick AI and the AI Chat window show when you open them.', 'New chat', 'last resume'],
        ['Start a new conversation after', '', '10 minutes', 'idle timeout'],
        ['Keep conversations', 'Older ones are deleted, except pinned chats.', 'Forever', 'retention history privacy'],
      ] },
      { title: 'System Prompt', footer: "Sent before every message, after Niwcast's own. Both are billed each turn.", rows: [['Send a system prompt', "Off also skips Niwcast's own prompt.", 'toggle', 'instructions persona'], ['System prompt', '', 'None', 'custom instructions', ['Your system prompt', 'Custom instructions']]] },
      { title: 'Chat Presets', footer: "A preset's instructions replace the system prompt in the chats it starts.", rows: [['Add Chat Preset', '', 'button:Add…', 'persona instructions', ['Create Chat Preset', 'Chat Presets']], { custom: 'list', list: 'presets', title: 'Your presets', words: 'edit delete' }] },
      { title: 'MCP Servers', rows: [['Enable MCP servers', '', 'toggle', 'tools model context protocol'], ['Add MCP Server', '', 'button:Add…', 'stdio', ['MCP Servers', 'Manage MCP Servers']], { custom: 'list', list: 'servers', title: 'Your servers', words: 'edit delete' }] },
      { title: 'Commands', custom: 'commands' },
    ] },
    { id: 'quick-actions', title: 'Quick Actions', icon: 'wand', tint: 'indigo', area: /^ai$|ai-chat|quick-actions/, key: /quick-?action|^act\.|^quick(model|effort|enabled)|targetlanguage|rewrite|translate|summari[sz]e|grammar/i, words: 'selected text rewrite translate summarize', groups: [
      { rows: [['Enable Quick Actions', 'Act on selected text. Nothing is read until you press a shortcut.', 'toggle', '']] },
      { title: 'Actions', custom: 'list', list: 'quickActions', footer: 'Replace writes into your document, and undo restores it. Preview shows a panel first.' },
      { title: 'Actions', rows: [['Add Quick Action', '', 'button:Add…', 'new custom prompt', ['Create Quick Action']]], join: true },
      { title: 'Commands', custom: 'commands' },
      { title: 'Model', rows: [['Quick Action model', 'Unless an action sets its own.', 'Same as chat', 'llm'], ['Quick Action reasoning effort', '', 'Default', 'thinking']] },
      { title: 'Translate', rows: [['Translate to', '', 'Same as this PC', 'language']] },
    ] },
    { id: 'extensions', title: 'Extensions', icon: 'puzzle', tint: 'green', area: /extension/, words: 'plugins add-ons', groups: [
      { rows: [['Enable Extensions', 'Run extension commands from the launcher.', 'toggle', 'manage installed'], ['Manage Extensions', '', 'button:Open…', 'store install']] },
      { title: 'Installed', custom: 'list', list: 'extensions', find: [['Installed extensions', 'uninstall remove']] },
      { title: 'Advanced', rows: [['Package manager', '', 'Automatic', 'npm pnpm'], ['Custom search paths', '', 'text', 'folders node']] },
      { title: 'Commands', custom: 'commands' },
    ] },
  ] },
  { section: 'Advanced', pages: [
    { id: 'backup', title: 'Backup', icon: 'updown', tint: 'cyan', words: 'export import restore migrate raycast', custom: 'backup',
      find: [['Export Backup', 'save file archive'], ['Not Included', 'excluded passwords api keys'], ['Backup File', 'restore import'], ['Raycast Export', 'migrate rayconfig passphrase'], ['Settings file', 'settings.json config edit']] },
    { id: 'about', title: 'About', icon: 'info', tint: 'gray', words: 'version licence license credits', custom: 'about',
      find: [['Check for Updates', 'version upgrade release'], ['Tinycast', 'source github credits']] },
  ] },
];
const NIWCAST_ICONS = {
  sliders: 'M3 6h7m4 0h1M3 12h1m4 0h7M12 4v4M6 10v4', cloud: 'M5.5 13.5a3 3 0 0 1-.3-6 4 4 0 0 1 7.7 0 3 3 0 0 1-.4 6z',
  shield: 'M9 2.5 14.5 5v4c0 3.5-2.5 5.5-5.5 6.5C6 14.5 3.5 12.5 3.5 9V5z', apps: 'M3.5 3.5h4v4h-4zM10.5 3.5h4v4h-4zM3.5 10.5h4v4h-4zM10.5 10.5h4v4h-4z',
  gear: 'M11.5 9a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0M9 2.5v2M9 13.5v2M2.5 9h2M13.5 9h2M4.4 4.4l1.4 1.4M12.2 12.2l1.4 1.4M4.4 13.6l1.4-1.4M12.2 5.8l1.4-1.4',
  bolt: 'M10 2.5 4.5 10H9l-1 5.5L13.5 8H9z', terminal: 'M3.5 5l3.5 4-3.5 4M9 13h5.5', link: 'M7.5 10.5l3-3M8 5.5l1.5-1.5a3 3 0 0 1 4.5 4.5L12.5 10M10 12.5 8.5 14A3 3 0 0 1 4 9.5L5.5 8',
  fallback: 'M4 3.5V10h10M11 7l3 3-3 3', widgets: 'M2.5 4h6v10h-6zM11 4h4.5v4H11zM11 10.5h4.5V14H11z', clipboard: 'M6 4H4.5v11h9V4H12M6 2.5h6v3H6z',
  braces: 'M7 3C5 3 5.500 5 5.500 6.500S5 9 3.500 9C5 9 5.500 10 5.500 11.500S5 15 7 15M11 3c2 0 1.500 2 1.500 3.500S13 9 14.500 9C13 9 12.500 10 12.500 11.500S13 15 11 15',
  filesearch: 'M12 7.5a4.500 4.500 0 1 1-9 0 4.500 4.500 0 0 1 9 0M11 11l4 4M5.500 6.500h4M5.500 8.500h2.500', window: 'M2.500 4h13v10h-13zM2.500 7h13',
  swap: 'M3 6.500h11M11.500 4 14 6.500 11.500 9M15 11.500H4M6.500 9 4 11.500 6.500 14', note: 'M4 2.500h10v13H4zM6.500 6h5M6.500 9h5M6.500 12h3', calendar: 'M3 4h12v11H3zM3 7.500h12M6 2.500v3M12 2.500v3',
  emoji: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M6 11c1.500 2 4.500 2 6 0M6.500 7v.01M11.500 7v.01', wave: 'M3 7.500v3M6 5v8M9 3v12M12 6v6M15 7.500v3',
  sparkle: 'M8 3l1.500 4L13.500 8.500 9.500 10 8 14 6.500 10 2.500 8.500 6.500 7zM14 2.500v3M12.500 4h3', wand: 'M3 15 11 7M12.500 2.500v3M11 4h3M15 8v2M14 9h2M7 3v2M6 4h2',
  puzzle: 'M3 6h3.500a1.700 1.700 0 1 1 3 0H13v3a1.700 1.700 0 1 1 0 3v3H3z', updown: 'M6 14V4M3.500 6.500 6 4l2.500 2.500M12 4v10M9.500 11.500 12 14l2.500-2.500',
  info: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M9 8.500v4M9 5.500v.01', keyboard: 'M2.500 5h13v8h-13zM5 7.500v.01M8 7.500v.01M11 7.500v.01M6 10.500h6', key: 'M8.500 7a3 3 0 1 1-6 0 3 3 0 0 1 6 0M8.500 7h7v3M12.500 7v2.500',
  chart: 'M3 15V9M7 15V4M11 15v-4M15 15V6', chat: 'M3 3.500h12V12H8l-3.500 3v-3H3z', pc: 'M2.500 3.500h13v9h-13zM6.500 15.500h5M9 12.500v3', files: 'M6.500 5.500h8v10h-8zM3.500 12.500v-10h8', search: 'M12 7.500a4.500 4.500 0 1 1-9 0 4.500 4.500 0 0 1 9 0M11 11l4 4',
  up: 'M9 14V4M5 8l4-4 4 4', back: 'M11 4 6 9l5 5', forward: 'M7 4l5 5-5 5', eye: 'M2 9c3-5 11-5 14 0-3 5-11 5-14 0M11 9a2 2 0 1 1-4 0 2 2 0 0 1 4 0', pencil: 'M3.500 14.500l.800-3.300L11.800 3.700l2.500 2.500-7.500 7.500zM10.300 5.200l2.500 2.500',
  trash: 'M3.500 5h11M7 5V3h4v2M5 5l.7 10h6.600L13 5', close: 'M5 5l8 8M13 5l-8 8', warn: 'M9 3 16 15H2zM9 8v3M9 13v.01', check: 'M3.500 9.500 7 13l7.500-8', plus: 'M9 3.500v11M3.500 9h11', mic: 'M9 2.500a2 2 0 0 0-2 2V9a2 2 0 0 0 4 0V4.500a2 2 0 0 0-2-2M4.500 9a4.500 4.500 0 0 0 9 0M9 13.500V16', camera: 'M2.500 5.500H6L7 4h4l1 1.500h3.500V14h-13zM11.500 9.500a2.500 2.500 0 1 1-5 0 2.500 2.500 0 0 1 5 0', out: 'M7 4H4v10h10v-3M10 3.500h4.500V8M14 4 8 10',
};
