// "Connected AIs": see which AI uses Arivu, connect a new one, turn one off.
import { h, time, toast, confirmBox, copyText, notice, changed } from '../ui.js';
import { guideTabs } from '../guide.js';
import { get, post } from '../api.js';

const POLL_MS = 5000;

export async function show(root) {
  document.title = 'Connected AIs - Arivu';
  let items = [];
  let last = '';                // the list we drew last, so we redraw only on change
  const waiting = new Set();    // AIs made on this page that have not been used yet
  let timer = null;
  let closed = false;
  let shownKey = null;          // the connection whose key is on screen

  const title = h('h1', { tabindex: '-1' }, 'Connected AIs');
  const listPlace = h('div', { class: 'list-place', tabindex: '-1' }, loading());
  const keyPlace = h('div', {});
  const guidePlace = h('div', {});
  let publicUrl = null;         // set when apps can sign in (ARIVU_PUBLIC_URL)
  let freshKey = null;          // the key on screen, filled into the guide
  let tab = 'claude-web';
  const form = connectForm();

  root.replaceChildren(h('div', { class: 'in' }, title,
    h('p', { class: 'd' }, 'Each AI has its own key, so you can turn one off without touching the others.'),
    listPlace,
    h('section', { class: 'add', 'aria-labelledby': 'connect-title' },
      h('h2', { id: 'connect-title', class: 'sec' }, 'Connect another AI'),
      form, keyPlace),
    h('section', { class: 'add', 'aria-labelledby': 'guide-title' },
      h('h2', { id: 'guide-title', class: 'sec' }, 'Set up your AI'),
      h('p', {}, 'Connect the app, then give it the instruction prompt, so that it reads and saves memories by itself.'),
      guidePlace)));
  title.focus();
  showGuide();
  load();

  function showGuide() {
    guidePlace.replaceChildren(guideTabs({ selected: tab, values: valuesFor, onChoose: id => { tab = id; } }));
  }

  // Apps on the web sign in through the public address and need no key.
  function valuesFor(guide) {
    const web = guide.id.endsWith('-web');
    let hint = null;
    if (web && !publicUrl) hint = 'Apps on the web need a public https address first. See docs/TUNNEL.md.';
    else if (!web && !freshKey) hint = 'YOUR_KEY stands for a key. Make one above and it is filled in here.';
    return { url: `${(web && publicUrl) || location.origin}/mcp`, key: freshKey ?? 'YOUR_KEY', hint };
  }

  // Ask the server every 5 seconds, only while a new AI has not been used yet.
  function watch(id) {
    if (closed) return;
    waiting.add(id);
    timer ??= setInterval(poll, POLL_MS);
  }
  function stopWatching() {
    clearInterval(timer);
    timer = null;
  }
  async function poll() {
    try {
      await refresh();
    } catch {
      // Keep the list we have. The next try comes in 5 seconds.
    }
  }

  async function load() {
    try {
      await refresh();
    } catch (err) {
      listPlace.replaceChildren(failure(err, load));
    }
  }

  async function refresh() {
    const data = await get('/connections');
    if (data.public_url !== publicUrl) {
      publicUrl = data.public_url;
      showGuide();
    }
    const text = JSON.stringify(data.items);
    if (text === last) return;
    last = text;
    items = data.items;
    for (const c of items) {
      if (!waiting.has(c.id) || !(c.used || c.off)) continue;
      waiting.delete(c.id);
      if (c.used) toast(`${c.name} is working now.`);
    }
    if (!waiting.size) stopWatching();
    draw();
  }

  function draw() {
    if (!items.length) {
      listPlace.replaceChildren(h('p', { class: 'hint' }, 'No AI is connected yet. Make a key below to connect one.'));
      return;
    }
    const on = items.filter(c => !c.off);
    const off = items.filter(c => c.off);
    listPlace.replaceChildren(
      on.length ? table(on, true) : h('p', { class: 'hint' }, 'No AI can use Arivu right now. Make a key below.'),
      off.length ? h('details', { class: 'fold' }, h('summary', {}, `Turned off (${off.length})`), table(off, false)) : '');
  }

  function table(rows, active) {
    return h('table', {},
      h('thead', {}, h('tr', {},
        h('th', { scope: 'col' }, 'AI'),
        h('th', { scope: 'col' }, 'Status'),
        h('th', { scope: 'col', class: 'hide' }, 'What it can do'),
        h('th', { scope: 'col', class: 'hide' }, 'Last used'),
        h('th', { scope: 'col' }, h('span', { class: 'sr-only' }, 'Action')))),
      h('tbody', {}, rows.map(c => h('tr', {},
        h('td', {}, h('b', {}, c.name), c.app ? h('span', { class: 'hint' }, ' signed in') : null),
        h('td', {}, statusCell(c)),
        h('td', { class: 'hide' }, c.read_only ? 'Read only' : 'Read and change'),
        h('td', { class: 'hide' }, c.used ? time(c.used) : 'Never'),
        h('td', {}, active ? h('button', { class: 'btn', 'aria-label': `Turn off ${c.name}`, onclick: () => turnOff(c) }, 'Turn off') : null)))));
  }

  async function turnOff(c) {
    const yes = await confirmBox({
      title: `Turn off ${c.name}?`,
      text: `${c.name} can no longer use Arivu. Its memories stay in Arivu. You can make a new key later.`,
      yes: 'Turn off',
    });
    if (!yes) return;
    try {
      await post(`/connections/${c.id}/off`);
      toast(`${c.name} is turned off.`);
      waiting.delete(c.id);
      if (shownKey === c.id) {                              // never leave a dead key to copy
        keyPlace.replaceChildren();
        freshKey = null;
        showGuide();
      }
      changed();
      await refresh();
    } catch (err) {
      toast(err.message);
    }
    listPlace.focus();
  }

  function connectForm() {
    const name = h('input', { id: 'ai-name', type: 'text', maxlength: '60', autocomplete: 'off', 'aria-describedby': 'ai-name-hint ai-name-err' });
    const write = h('input', { type: 'radio', name: 'access', id: 'access-write', value: 'write', checked: true });
    const read = h('input', { type: 'radio', name: 'access', id: 'access-read', value: 'read' });
    const error = h('p', { id: 'ai-name-err', class: 'err', role: 'alert' });
    const go = h('button', { class: 'btn p', type: 'submit' }, 'Make a key');

    async function makeKey(event) {
      event.preventDefault();
      const label = name.value.trim();
      if (!label) {
        error.textContent = 'Write a name first, for example "My laptop".';
        name.setAttribute('aria-invalid', 'true');
        name.focus();
        return;
      }
      name.removeAttribute('aria-invalid');
      error.textContent = '';
      go.disabled = true;
      go.textContent = 'Making…';
      try {
        const made = await post('/connections', { name: label, read_only: read.checked });
        watch(made.id);
        name.value = '';
        showKey(made);
        shownKey = made.id;
        changed();
      } catch (err) {
        error.textContent = err.message;
      } finally {
        go.disabled = false;
        go.textContent = 'Make a key';
      }
      refresh().catch(() => {});
    }

    return h('form', { class: 'connect', onsubmit: makeKey, novalidate: true },
      h('div', { class: 'field' },
        h('label', { for: 'ai-name' }, 'Name for this AI'),
        name,
        h('p', { id: 'ai-name-hint', class: 'hint' }, 'For example: My laptop, or Work Codex.'),
        error),
      h('fieldset', { class: 'choice' },
        h('legend', {}, 'What can it do?'),
        h('label', { class: 'opt', for: 'access-write' }, write, h('span', {}, 'Read and change')),
        h('label', { class: 'opt', for: 'access-read' }, read, h('span', {}, 'Read only'))),
      h('div', {}, go));
  }

  function showKey(made) {
    freshKey = made.key;
    showGuide();
    const heading = h('h3', { id: 'key-title', tabindex: '-1' }, `Your key for ${made.name}`);
    keyPlace.replaceChildren(h('section', { class: 'keyed', 'aria-labelledby': 'key-title' },
      heading,
      h('p', {}, 'Copy this key now. It is shown only now. Arivu cannot show it again. Anyone with this key can use Arivu as this AI, so keep it private.'),
      codeBlock(made.key, 'the key'),
      h('p', { class: 'hint' }, 'The key is filled into the steps under Set up your AI. This page checks every 5 seconds and shows Working as soon as the AI makes its first call.')));
    heading.focus();
  }
}

function loading() {
  return h('p', { class: 'loading', role: 'status' }, 'Loading…');
}

function failure(err, retry) {
  if (err.code === 'offline') {
    return notice('You are offline', 'Arivu cannot be reached. Check that it is running and that you are on its network.', { label: 'Try again', run: retry });
  }
  return notice('The list did not load', err.message, { label: 'Try again', run: retry });
}

function statusCell(c) {
  const label = c.off ? 'Off' : c.used ? 'Working' : 'Not used yet';
  return h('span', { class: label === 'Working' ? 'st' : 'st w' }, h('i', { 'aria-hidden': 'true' }), label);
}

function codeBlock(text, name) {
  return h('div', { class: 'code' },
    h('code', {}, text),
    h('button', { class: 'btn p', 'aria-label': `Copy ${name}`, onclick: () => copyText(text) }, 'Copy'));
}
