// "Connected AIs": see which AI uses Arivu, connect a new one, turn one off.
import { h, time, toast, confirmBox, copyText, notice, changed } from '../ui.js';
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
  const appPlace = h('div', {});
  let publicUrl = null;         // set when apps can sign in (ARIVU_PUBLIC_URL)
  const form = connectForm();

  root.replaceChildren(h('div', { class: 'in' }, title,
    h('p', { class: 'd' }, 'Each AI has its own key, so you can turn one off without touching the others.'),
    listPlace,
    h('section', { class: 'add', 'aria-labelledby': 'connect-title' },
      h('h2', { id: 'connect-title', class: 'sec' }, 'Connect another AI'),
      form, keyPlace),
    appPlace));
  title.focus();
  load();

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
    publicUrl = data.public_url;
    showApps();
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

  function showApps() {
    if (!publicUrl || appPlace.firstChild) return;
    appPlace.replaceChildren(h('section', { class: 'add', 'aria-labelledby': 'apps-title' },
      h('h2', { id: 'apps-title', class: 'sec' }, 'Claude on the web and ChatGPT'),
      h('p', {}, 'These connect without a key. In the app, add a custom connector with this address. It opens a page of Arivu that asks for your password.'),
      codeBlock(`${publicUrl}/mcp`, 'the public address')));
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
      if (shownKey === c.id) keyPlace.replaceChildren();   // never leave a dead key to copy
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
    const address = `${location.origin}/mcp`;
    const heading = h('h3', { id: 'key-title', tabindex: '-1' }, `Your key for ${made.name}`);
    keyPlace.replaceChildren(h('section', { class: 'keyed', 'aria-labelledby': 'key-title' },
      heading,
      h('p', {}, 'Copy this key now. It is shown only now. Arivu cannot show it again. Anyone with this key can use Arivu as this AI, so keep it private.'),
      codeBlock(made.key, 'the key'),
      h('p', { class: 'hint' }, 'This page checks every 5 seconds. It shows Working as soon as the AI makes its first call.'),
      publicUrl
        ? h('p', {}, 'Claude on the web and ChatGPT need no key. See the section below.')
        : h('p', {}, 'ChatGPT and the Claude website need a public address first. See docs/TUNNEL.md.'),
      setupTabs(address, made.key)));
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

function codeBlock(text, name, multi = false) {
  return h('div', { class: 'code' },
    h('code', { class: multi ? 'multi' : null }, text),
    h('button', { class: 'btn p', 'aria-label': `Copy ${name}`, onclick: () => copyText(text) }, 'Copy'));
}

const para = text => h('p', {}, text);

/** The exact steps for each app, from docs/CONNECT.md, with the address and key filled in. */
function setupTabs(address, key) {
  const tabs = [
    ['claude-code', 'Claude Code', claudeCode],
    ['claude-desktop', 'Claude Desktop', claudeDesktop],
    ['codex', 'Codex', codex],
    ['opencode', 'OpenCode', openCode],
    ['antigravity', 'Antigravity', antigravity],
    ['another-app', 'Another app', anotherApp],
  ];
  const panel = h('div', { role: 'tabpanel', id: 'setup-panel', tabindex: '0' });
  const buttons = tabs.map(([id, label], i) => h('button', {
    role: 'tab', id: `tab-${id}`, 'aria-controls': 'setup-panel', 'aria-selected': 'false', tabindex: '-1',
    onclick: () => choose(i), onkeydown: keys,
  }, label));

  function choose(i) {
    buttons.forEach((b, j) => {
      b.setAttribute('aria-selected', String(i === j));
      b.tabIndex = i === j ? 0 : -1;
    });
    panel.setAttribute('aria-labelledby', buttons[i].id);
    panel.replaceChildren(...tabs[i][2](address, key));
  }

  function keys(event) {
    const n = buttons.length;
    const i = buttons.indexOf(event.currentTarget);
    const next = { ArrowRight: (i + 1) % n, ArrowLeft: (i - 1 + n) % n, Home: 0, End: n - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    choose(next);
    buttons[next].focus();
  }

  choose(0);
  return [h('div', { class: 'tabs', role: 'tablist', 'aria-label': 'Choose your app' }, buttons), panel];
}

function claudeCode(url, key) {
  return [
    para('Run this once in your terminal. It adds Arivu for all your projects.'),
    codeBlock(`claude mcp add --transport http --scope user arivu ${url} --header 'Authorization: Bearer ${key}'`, 'the Claude Code command'),
    para('Check that it works:'),
    codeBlock('claude mcp list', 'the check command'),
    para('Then start claude and type /mcp. Arivu should show a checkmark and its tools.'),
    para('For one project only, put this file at the top of the project as .mcp.json:'),
    codeBlock(JSON.stringify({ mcpServers: { arivu: { type: 'http', url, headers: { Authorization: `Bearer ${key}` } } } }, null, 2), 'the project file', true),
  ];
}

function claudeDesktop(url, key) {
  const config = { mcpServers: { arivu: {
    command: 'npx',
    args: ['-y', 'mcp-remote@0.21.4', url, '--allow-http', '--header', 'Authorization:${AUTH_HEADER}'],
    env: { AUTH_HEADER: `Bearer ${key}` },
  } } };
  return [
    h('ol', { class: 'steps' },
      h('li', {}, 'Install ', h('a', { href: 'https://nodejs.org', target: '_blank', rel: 'noopener noreferrer' }, 'Node.js'), ' version 18 or newer.'),
      h('li', {}, 'In Claude Desktop, open Settings, then Developer, then Edit Config. This opens the file claude_desktop_config.json.'),
      h('li', {}, 'Put this in that file. If the file already has other servers, add only the "arivu" part.',
        codeBlock(JSON.stringify(config, null, 2), 'the Claude Desktop settings', true)),
      h('li', {}, 'Close Claude Desktop completely, then open it again.')),
    h('p', { class: 'hint' }, 'The key is in this file as plain text, so do not share the file. This setup is not tested in Claude Desktop yet.'),
  ];
}

function codex(url, key) {
  return [
    para('First, set the key in the terminal you will start Codex from:'),
    codeBlock(`export ARIVU_KEY="${key}"`, 'the key setting'),
    para('Then open the file ~/.codex/config.toml (create it if it is missing) and add:'),
    codeBlock(`[mcp_servers.arivu]\nurl = "${url}"\nbearer_token_env_var = "ARIVU_KEY"`, 'the Codex settings', true),
    para('Check that it works:'),
    codeBlock('codex mcp list', 'the check command'),
    para('Then start codex and type /mcp. Arivu should be listed as active.'),
    h('p', { class: 'hint' }, 'The export line lasts until you close that terminal window.'),
  ];
}

function openCode(url, key) {
  const config = { $schema: 'https://opencode.ai/config.json', mcp: { servers: { arivu: {
    type: 'remote', url, oauth: false, headers: { Authorization: 'Bearer {env:ARIVU_KEY}' },
  } } } };
  return [
    para('First, set the key in the terminal you will start OpenCode from:'),
    codeBlock(`export ARIVU_KEY="${key}"`, 'the key setting'),
    para('In your project folder, create the file opencode.jsonc and add:'),
    codeBlock(JSON.stringify(config, null, 2), 'the OpenCode settings', true),
    para('Check that it works:'),
    codeBlock('opencode mcp list', 'the check command'),
    para('Arivu should show connected. If it says needs authentication, check that "oauth": false is there.'),
  ];
}

function antigravity(url, key) {
  return [
    para('Open the file ~/.gemini/config/mcp_config.json. In the app you can click Copy Config File Path in the MCP Servers header to find it. Add:'),
    codeBlock(JSON.stringify({ mcpServers: { arivu: { serverUrl: url, headers: { Authorization: `Bearer ${key}` } } } }, null, 2), 'the Antigravity settings', true),
    h('p', { class: 'hint' }, 'This file holds the key as plain text. Keep it private.'),
    para('Check that it works: in the app, open Plugins, then Installed, then MCP Servers. A green dot means it is connected. In the terminal you can also run agy mcp list.'),
  ];
}

function anotherApp(url, key) {
  return [
    para('Look in the app\u2019s settings for "MCP servers", "connectors" or "tools". Fill in:'),
    h('p', {}, h('b', {}, 'Type: '), 'HTTP, also called "Streamable HTTP". Not SSE.'),
    h('p', {}, h('b', {}, 'Address (URL)')), codeBlock(url, 'the address'),
    h('p', {}, h('b', {}, 'Header name')), codeBlock('Authorization', 'the header name'),
    h('p', {}, h('b', {}, 'Header value')), codeBlock(`Bearer ${key}`, 'the header value'),
    h('p', { class: 'hint' }, 'If the app can only start a program, see docs/CONNECT.md. An app that only offers a login (OAuth) needs the public address.'),
  ];
}
