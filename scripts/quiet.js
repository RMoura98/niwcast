// The checks of prove-quiet.ps1. They run inside the hidden panel of a test copy, on its real features and pages.
// Nothing here may show a window, press a key, touch the clipboard, or return what is on the PC: results hold only counts and made-up text.
globalThis.quiet = (() => {
  const call = (area, method, args = {}) => invoke('feature_call', { area, method, args });
  const root = (query) => invoke('search', { view: 'root', query, filter: 'all' });
  const wait = (ms) => new Promise((done) => setTimeout(done, ms));
  const until = async (test, ms = 8000) => {
    for (const end = Date.now() + ms; Date.now() < end; await wait(60)) { const got = await test(); if (got) return got; }
    return false;
  };
  const text = () => $('list').textContent.replace(/\s+/g, ' ');
  // Opens a page as the launcher does and waits until it shows the words.
  const page = async (name, words, ms) => { await open(name); return !!await until(() => text().includes(words), ms); };
  const refused = async (work) => { try { await work(); return ''; } catch (e) { return String(e.message ?? e); } };
  const setting = async (area, key, value) => call('settings', 'setField', { area, key, value });

  const areas = {
    async Settings(check) {
      const state = await call('settings', 'state');
      check('its pages have all areas', state.areas.length >= 9, state.areas.length);
      await setting('general', 'appearance', 'light');
      check('a change reaches the panel at once', await until(() => document.documentElement.dataset.theme === 'light', 3000));
      await setting('general', 'appearance', 'dark');
      check('and back', await until(() => document.documentElement.dataset.theme !== 'light', 3000));
      check('a wrong value is refused', await refused(() => setting('general', 'appearance', 'purple')));
      const all = await call('settings', 'fallbacks');
      check('fallbacks are listed', all.length > 1, all.length);
      check('the folder of a program is searched for apps', await (async () => {
        await setting('general', 'appFolders', TEST.programs);
        return until(async () => (await root('proofprogram')).some((r) => /proofprogram/i.test(r.title)), 15000);
      })());
    },
    async 'Quicklinks editor'(check) {
      const link = { name: 'Proof Link', link: 'https://example.com/?q={argument}', alias: 'prf', icon: null, openWith: null, showsInRootSearch: true, pinned: false };
      check('an empty name is refused', await refused(() => call('quicklinks', 'save', { ...link, name: '' })));
      await call('quicklinks', 'create');
      check('the editor opens empty', await page('quicklinks/editor', 'Name'));
      await call('quicklinks', 'save', link);
      check('a new one is in its page', await page('quicklinks/search', 'Proof Link'));
      check('and in the main search', await until(async () => (await root('proof link')).some((r) => r.title === 'Proof Link')));
      const { id } = (await call('quicklinks', 'list')).links.find((l) => l.name === 'Proof Link');
      await call('quicklinks', 'act', { id, action: 'edit' });
      check('the editor opens with it', await (async () => { await open('quicklinks/editor'); return until(() => [...document.querySelectorAll('#list input')].some((i) => i.value === 'Proof Link')); })());
      await call('quicklinks', 'save', { ...link, id, name: 'Proof Renamed' });
      check('a new name sticks', await page('quicklinks/search', 'Proof Renamed'));
    },
    async 'File search'(check) {
      const find = (query) => call('files-system', 'files', { query, filter: 'all' });
      check('a new file is found by its name', await until(async () => (await find('proof-of-search')).rows.length === 1, 30000));
      check('a folder is found', (await find('proof-folder')).rows.length === 1);
      check('a name that is not there finds nothing', (await find('zzqqxx-nothing')).rows.length === 0);
      await open('files-system/files');
      $('query').value = 'proof-of-search'; search();
      check('the page lists it', await until(() => text().includes('proof-of-search')));
      check('with its text beside it', await until(() => text().includes('Words inside the proof file')));
      const path = (await find('proof-of-search')).rows[0].path;
      check('its icon comes from Windows', !!(await call('files-system', 'fileIcon', { path })));
    },
    async 'System commands'(check) {
      for (const [words, title] of [['lock screen', 'Lock Screen'], ['restart', 'Restart'], ['empty recycle', 'Empty Recycle Bin'], ['sleep', 'Sleep']]) {
        check(`the search finds ${title}`, (await root(words)).some((r) => r.title === title));
      }
      // The question only. It is always answered with no.
      const restart = (await root('restart')).find((r) => r.title === 'Restart');
      const done = await invoke('run', { id: restart.id, action: 'open', query: '' });
      check('Restart asks first', done.kind === 'view' && done.value === 'files-system/confirm', done.kind);
      const asked = await call('files-system', 'question');
      check('the page shows the question', await page('files-system/confirm', 'Restart'));
      check('no runs nothing', (await call('files-system', 'answer', { token: asked.token, yes: false })).kind === 'cancelled');
      const volume = await call('files-system', 'volume');
      check('it reads the volume', volume.percent >= 0 && volume.percent <= 100);
      await call('files-system', 'saveCommand', { name: 'Proof Command', command: 'echo made-by-proof', showsOutput: false, asksFirst: false });
      const command = await until(async () => (await root('proof command')).find((r) => r.title === 'Proof Command'));
      check('a new custom command is in the search', command);
      check('and in its page', await page('files-system/commands', 'Proof Command'));
    },
    async Notes(check) {
      const note = await call('notes-snippets', 'notes.create');
      await call('notes-snippets', 'notes.save', { id: note.id, text: '# Proof Note\n\nMilk and bread' });
      const list = (query) => call('notes-snippets', 'notes.list', { query });
      check('a new note is kept', (await list('')).length === 1);
      check('words inside it find it', (await list('bread')).length === 1);
      check('other words do not', (await list('zzqqxx')).length === 0);
      const name = await call('notes-snippets', 'notes.rename', { id: note.id, title: 'Proof Renamed' });
      check('it opens again with its text', (await call('notes-snippets', 'notes.open', { id: name })).text.includes('Milk and bread'));
      check('it can be deleted', (await call('notes-snippets', 'notes.delete', { id: name }), (await list('')).length === 0));
    },
    async Snippets(check) {
      const made = await call('notes-snippets', 'snippets.import', { snippets: [{ name: 'Proof Snippet', text: 'Kind regards from the proof', keyword: ';prf' }] });
      check('a snippet is added', !!made);
      check('watching for keywords is off', (await call('notes-snippets', 'snippets.list')).enabled === false);
      // Another copy of the same words in the page's list: the page itself shows only once snippets are on.
      await setting('notes-snippets', 'snippetsEnabled', true);
      check('the page lists it', await page('notes-snippets/snippets', 'Proof Snippet'));
      check('the search finds it', await until(async () => (await root('proof snippet')).some((r) => r.title === 'Proof Snippet')));
      const [{ id }] = (await call('notes-snippets', 'snippets.list')).snippets;
      await call('notes-snippets', 'snippets.edit', { id });
      await open('notes-snippets/snippet-editor');
      check('its editor opens with the text', await until(() => [...document.querySelectorAll('#list textarea')].some((t) => t.value.includes('Kind regards'))));
      await setting('notes-snippets', 'snippetsEnabled', false);
      await call('notes-snippets', 'snippets.delete', { id });
      check('it can be deleted', (await call('notes-snippets', 'snippets.list')).snippets.length === 0);
    },
    async Calendar(check) {
      await setting('calendar-widgets', 'calendarEnabled', true);
      await setting('calendar-widgets', 'sampleData', true);
      const rows = await until(async () => { const r = await invoke('search', { view: 'calendar-widgets/schedule', query: '', filter: 'all' }); return r.length > 1 && r; });
      check('the schedule lists made-up meetings', rows, rows.length);
      check('a meeting has a time and actions', rows && rows.every((r) => r.actions.length) && rows.some((r) => /\d/.test(r.subtitle)));
      await open('calendar-widgets/schedule');
      check('the page shows them', await until(() => text().includes(rows[0].title)));
      await open('calendar-widgets/create');
      check('the page for a new event opens', await until(() => document.querySelectorAll('#list input, #list button').length > 0));
    },
    async Widgets(check) {
      await setting('calendar-widgets', 'showWidgets', true);
      const home = await call('calendar-widgets', 'home');
      check('there are widgets to choose from', Object.keys(home.kinds).length > 5, Object.keys(home.kinds).length);
      await call('calendar-widgets', 'metrics', { cpu: true, memory: true, network: true });
      await wait(700);
      const now = await call('calendar-widgets', 'metrics', { cpu: true, memory: true, network: true });
      check('processor and memory use are read', JSON.stringify(now).match(/\d/) && now.memory, Object.keys(now).join(' '));
      check('the weather widget has hours', (await call('calendar-widgets', 'weather')).hours.length > 0);
      check('the flight widget has a flight', (await call('calendar-widgets', 'flight')).state === 'found');
      check('what plays now can be asked', !await refused(() => call('calendar-widgets', 'media')));
      check('the page to arrange them opens', await page('calendar-widgets/widgets', 'Weather'));
      const missing = ['cpu', 'worldClocks', 'network', 'nowPlaying', 'memory'].find((id) => !home.cards.some((c) => c.id === id));
      if (missing) {
        const after = await call('calendar-widgets', 'layout', { do: 'add', id: missing });
        check('one can be added', after.cards.some((c) => c.id === missing), missing);
      }
    },
    async AI(check) {
      await setting('ai', 'enabled', true);
      const args = { connection: { name: 'Pretend', provider: 'compatible', baseUrl: `${TEST.model}/v1`, models: ['pretend-large'] }, key: 'none' };
      const problem = await refused(() => call('ai', 'saveConnection', args));
      check('a pretend provider is saved', !problem, problem);
      const groups = await call('ai', 'models');
      const model = groups.flatMap((g) => g.models).find((m) => m.name.includes('pretend') || m.key.includes('pretend'));
      check('its model is offered', model);
      const chat = await call('ai', 'open', { surface: 'panel', new: true });
      const id = chat.id ?? chat.chat?.id;
      await call('ai', 'setModel', { id, key: model.key });
      await call('ai', 'send', { id, text: 'Say hello' });
      check('an answer streams in', await until(async () => JSON.stringify(await call('ai', 'chat', { id })).includes('pretend answer'), 15000));
      check('the chat is saved', await until(async () => JSON.stringify(await call('ai', 'chats', { query: '' })).includes(id)));
      check('its page opens', await page('ai/quick', 'pretend'));
      check('its settings page opens', await page('ai/settings', 'Pretend'));
    },
    async Extensions(check) {
      check('off until turned on', (await call('extensions', 'search', { query: '' })).enabled === false);
      check('the page asks first', await page('extensions/store', 'Enable Extensions'));
      await call('extensions', 'enable', { on: true });
      const found = await call('extensions', 'search', { query: 'color' });
      check('the store finds extensions', found.rows.length > 0, `${found.rows.length} of ${found.total}`);
      check('its page lists them', (await open('extensions/store'), await until(() => document.querySelectorAll('#list [role=option]').length > 5)));
      await call('extensions', 'install', { kind: 'folder', value: TEST.extension });
      check('one from a folder is installed', await until(async () => JSON.stringify(await call('extensions', 'installed')).includes('"probe"'), 20000));
      await call('extensions', 'setPreference', { name: 'probe', scope: '', key: 'token', value: 'made-up' });
      const row = await until(async () => (await root('probe list')).find((r) => r.title === 'Probe List'));
      check('its command is in the search', row);
      const done = await invoke('run', { id: row.id, action: 'open', query: '' });
      check('it opens a page', done.kind === 'view', done.kind);
      check('and draws its list', await page(done.value, 'count 0', 15000));
    },
    async Dictation(check) {
      const { models } = await call('dictation', 'models');
      check('its models are listed', models.length >= 3, models.length);
      check('the page shows them', await page('dictation/models', 'Parakeet'));
      check('it does nothing while off', (await call('dictation', 'state')) === 'off' || (await call('dictation', 'state')) === 'idle');
      check('it says so when asked to listen', await refused(() => call('dictation', 'listen')));
    },
    async 'Window switcher'(check) {
      await open('navigation/switch');
      check('it lists the open windows', await until(() => document.querySelectorAll('#list [role=option]').length > 0), document.querySelectorAll('#list [role=option]').length);
    },
  };
  return {
    names: Object.keys(areas),
    async run(name) {
      const out = [];
      const check = (title, ok, note = '') => out.push({ title, ok: !!ok, note: String(note ?? '') });
      try { await areas[name](check); } catch (e) { out.push({ title: 'it ran to the end', ok: false, note: String(e?.message ?? e).slice(0, 200) }); }
      try { await open('root'); } catch { /* The next area opens its own page. */ }
      return JSON.stringify(out);
    },
  };
})();
'ready'
