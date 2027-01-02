// Start, sign-in state, side bar, routes and keyboard keys.
import { get, post } from './api.js';
import { h, icon, toast, confirmBox, notice, moreButton } from './ui.js';

const side = document.querySelector('.side');
const main = document.getElementById('main');
const bottom = document.querySelector('.mb');
const phone = matchMedia('(max-width: 720px)');
const mac = /Mac|iPhone|iPad/.test(navigator.platform);

/* Light or dark: follow the device until the owner picks the other one. */
const THEME = 'arivu-theme';
const deviceDark = matchMedia('(prefers-color-scheme: dark)');
const stored = () => { try { return localStorage.getItem(THEME); } catch { return null; } };
function setTheme(theme) {
  if (theme === 'light' || theme === 'dark') document.documentElement.dataset.theme = theme;
  else delete document.documentElement.dataset.theme;
}
function switchTheme() {
  const device = deviceDark.matches ? 'dark' : 'light';
  const next = (document.documentElement.dataset.theme || device) === 'dark' ? 'light' : 'dark';
  setTheme(next === device ? null : next);
  try { next === device ? localStorage.removeItem(THEME) : localStorage.setItem(THEME, next); } catch { /* private window */ }
}
setTheme(stored());
window.addEventListener('toggle-theme', switchTheme);

/* Side bar */
const list = h('nav', { class: 'lst', 'aria-label': 'Memories' });
const trashCount = h('span', { class: 'n' });
const aiCount = h('span', { class: 'n' });
let items = [];
let more = false;
let loaded = false;
let moreRows;

const link = (hash, name, label, ...extra) => h('a', { class: 'row', href: hash, 'data-to': name }, icon(extra.shift()), label, ...extra);

async function search() {
  try { (await import('./quick.js')).openQuick(); }
  catch { toast('Search could not be opened. Reload the page and try again.'); }
}

function buildSide() {
  side.replaceChildren(
    h('div', { class: 'brand' }, h('b', {}, 'Arivu'),
      h('button', { class: 'ib', 'aria-label': 'Switch light or dark', title: 'Switch light or dark', onclick: switchTheme }, icon('theme'))),
    h('button', { class: 'row only-wide', onclick: search }, icon('search'), 'Search', h('kbd', {}, mac ? 'Cmd K' : 'Ctrl K')),
    link('#/new', 'new', 'New memory', 'plus', h('kbd', {}, 'Alt N')),
    link('#/paste', 'paste', 'Paste a chat', 'paste'),
    h('div', { class: 'gap' }),
    h('a', { class: 'row only-wide', href: '#/map', 'data-to': 'map' }, icon('map'), 'Map'),
    link('#/changes', 'changes', 'Changes', 'clock'),
    link('#/ais', 'ais', 'Connected AIs', 'plug', aiCount),
    link('#/copy', 'copy', 'Copy for an AI', 'copy'),
    list,
    h('div', { class: 'foot' },
      link('#/settings', 'settings', 'Settings', 'settings'),
      link('#/trash', 'trash', 'Trash', 'trash', trashCount),
      h('button', { class: 'row', onclick: signOut }, icon('out'), 'Sign out')));
  const tab = (name, label, symbol, hash) => hash
    ? h('a', { href: hash, 'data-to': name }, icon(symbol), label)
    : h('button', { onclick: search }, icon(symbol), label);
  bottom.replaceChildren(tab('search', 'Search', 'search'), tab('memories', 'Memories', 'file', '#/memories'),
    tab('map', 'Map', 'map', '#/map'), tab('more', 'More', 'more', '#/more'));
}

function groupOf(updated) {
  const today = new Date().setHours(0, 0, 0, 0) / 1000;
  if (updated >= today) return 'Today';
  if (updated >= today - 6 * 86400) return 'This week';
  if (updated >= today - 29 * 86400) return 'This month';
  return 'Older';
}

function drawList() {
  const focused = list.contains(document.activeElement) ? document.activeElement.getAttribute('href') : null;
  const top = list.scrollTop;
  const parts = [];
  let group = '';
  for (const item of items) {
    const name = groupOf(item.updated);
    if (name !== group) parts.push(h('h2', {}, group = name));
    parts.push(h('a', { class: 'row', href: `#/memory/${item.id}`, 'data-memory': item.id, title: item.title }, h('span', {}, item.title)));
  }
  if (!items.length && loaded) parts.push(h('p', {}, 'No memories yet.'), h('a', { class: 'row', href: '#/new' }, icon('plus'), 'Write a memory'), h('a', { class: 'row', href: '#/ais' }, icon('plug'), 'Connect an AI'));
  moreRows ??= moreButton(list, loadMore);
  moreRows.hidden = !more;
  list.replaceChildren(...parts, moreRows);
  list.scrollTop = top;
  if (focused) list.querySelector(`[href="${focused}"]`)?.focus();
  mark();
}

async function loadMore() {
  if (!more) return;
  const page = await get(`/memories?offset=${items.length}&limit=50`);
  const seen = new Set(items.map(i => i.id));
  items = items.concat(page.items.filter(i => !seen.has(i.id)));
  more = page.more;
  drawList();
}

// Reload the newest 50 and keep the older ones already on screen.
async function refreshList() {
  const page = await get('/memories?offset=0&limit=50');
  const seen = new Set(page.items.map(i => i.id));
  const edge = page.items.at(-1)?.updated ?? 0;
  const older = page.more && items.length > page.items.length ? items.filter(i => !seen.has(i.id) && i.updated < edge) : [];
  more = older.length ? more : page.more;
  items = page.items.concat(older);
  loaded = true;
  drawList();
}

async function refresh() {
  if (document.body.classList.contains('out')) return;
  await Promise.all([
    refreshList().catch(error => {
      if (loaded) return;
      list.replaceChildren(h('p', {}, error.message), h('button', { class: 'row', onclick: refresh }, 'Try again'));
    }),
    get('/trash?offset=0').then(t => { trashCount.textContent = t.total || ''; }, () => {}),
    get('/connections').then(c => { aiCount.textContent = c.items.filter(i => !i.off).length || ''; }, () => {}),
  ]);
}

window.addEventListener('memories-changed', event => {
  if (event.detail?.gone) items = items.filter(i => i.id !== event.detail.gone);
  refresh();
});
document.addEventListener('visibilitychange', () => { if (!document.hidden) refresh(); });

/* Routes */
const PAGES = {
  memory: './pages/memory.js', new: './pages/memory.js', map: './map.js', changes: './pages/changes.js',
  ais: './pages/ais.js', paste: './pages/paste.js', copy: './pages/copy.js', trash: './pages/trash.js', settings: './pages/settings.js',
};
const TITLES = { new: 'New memory', map: 'Map', changes: 'Changes', ais: 'Connected AIs', paste: 'Paste a chat', copy: 'Copy for an AI', trash: 'Trash', settings: 'Settings', memories: 'Memories', more: 'More' };

function parse() {
  const [path, search = ''] = location.hash.replace(/^#\/?/, '').split('?');
  const parts = path.split('/').filter(Boolean);
  const params = Object.fromEntries(new URLSearchParams(search));
  if (parts[0] === 'memory') Object.assign(params, { id: Number(parts[1]), edit: parts[2] === 'edit' });
  return { name: parts[0] || '', params };
}

let current = { root: null, cleanup: null, hash: null };
let turn = 0;
let first = true;

function mark() {
  const { name, params } = parse();
  const here = name === 'memory' || name === '' ? 'memories' : name;
  const inMore = !['memories', 'map'].includes(here);
  for (const el of document.querySelectorAll('[data-to], [data-memory]')) {
    const on = el.dataset.memory ? name === 'memory' && Number(el.dataset.memory) === params.id
      : el.parentElement === bottom ? el.dataset.to === (inMore ? 'more' : here) : el.dataset.to === name;
    on ? el.setAttribute('aria-current', 'page') : el.removeAttribute('aria-current');
  }
}

function leave() {
  if (typeof current.cleanup === 'function') current.cleanup();
  current = { root: null, cleanup: null, hash: null };
}

function place(root) {
  leave();
  main.replaceChildren(root);
  current.root = root;
}

function welcome(root) {
  document.title = 'Arivu';
  root.append(h('div', { class: 'in' },
    h('h1', {}, 'Your memory is empty'),
    h('p', { class: 'd' }, 'Arivu is one memory that all your AI apps share. Connect an AI so it can save and find things here, or write the first memory yourself.'),
    h('div', { class: 'acts start' }, h('a', { class: 'btn p', href: '#/ais' }, 'Connect an AI'), h('a', { class: 'btn', href: '#/new' }, 'Write a memory'))));
}

function focusScreen() {
  if (first) { first = false; return; }
  if (current.root?.contains(document.activeElement)) return;
  const heading = current.root?.querySelector('h1');
  if (heading) { heading.tabIndex = -1; heading.focus({ preventScroll: true }); }
  else main.focus({ preventScroll: true });
}

async function route() {
  const mine = ++turn;
  let { name, params } = parse();
  document.body.dataset.screen = '';
  if ((name === 'memories' || name === 'more') && !phone.matches) {
    history.replaceState(null, '', '#/');
    name = '';
  }
  if (name === 'memories' || name === 'more') {
    leave();
    main.replaceChildren();
    document.body.dataset.screen = name === 'more' ? 'more' : 'list';
    document.title = `${TITLES[name]} - Arivu`;
    first = false;
    mark();
    refresh();
    return;
  }
  const root = h('div', { class: 'page' });
  const waiting = h('p', { class: 'loading' }, 'Loading…');
  place(root);
  main.append(waiting);
  current.hash = location.hash;
  mark();
  refresh();
  document.title = TITLES[name] ? `${TITLES[name]} - Arivu` : 'Arivu';
  try {
    if (name === '') {
      const newest = await get('/memories?offset=0&limit=1');
      if (mine !== turn) return;
      if (!newest.items.length) welcome(root);
      else {
        // A wide screen opens the newest memory; a phone opens the list.
        history.replaceState(null, '', phone.matches ? '#/memories' : `#/memory/${newest.items[0].id}`);
        return route();
      }
    } else if (PAGES[name]) {
      const page = await import(PAGES[name]);
      if (mine !== turn) return;
      const cleanup = await page.show(root, params);
      if (mine !== turn) { if (typeof cleanup === 'function') cleanup(); return; }
      current.cleanup = cleanup;
    } else {
      root.append(notice('There is no such page', 'Check the address, or go back to your memories.', { label: 'Go to your memories', run: () => { location.hash = '#/'; } }));
    }
  } catch (error) {
    if (mine !== turn || error.code === 'signed_out') return;
    console.warn(error);
    // A page module that cannot be fetched has no code of its own: ask whether Arivu is there.
    const why = error.code ? error : await get('/session').then(() => null, failure => failure);
    if (mine !== turn) return;
    root.replaceChildren(notice('This screen did not open', why?.message || 'Reload the page and try again.', { label: 'Reload', run: () => location.reload() }));
  } finally {
    waiting.remove();
  }
  mark();
  focusScreen();
}

/* Unsaved text: a screen says so with root.unsaved(). */
const unsaved = () => Boolean(current.root?.unsaved?.());
const ask = () => confirmBox({ title: 'Leave without saving?', text: 'Your text has not been saved. A draft stays in this browser.', yes: 'Leave', danger: false });

window.addEventListener('hashchange', async () => {
  if (document.body.classList.contains('out')) return;
  if (location.hash === current.hash) return;
  if (unsaved()) {
    const wanted = location.hash;
    history.replaceState(null, '', current.hash);
    if (!await ask()) return;
    history.pushState(null, '', wanted);
  }
  document.querySelectorAll('dialog[open]').forEach(d => d.close());
  route();
});
window.addEventListener('beforeunload', event => { if (unsaved()) event.preventDefault(); });
phone.addEventListener('change', () => {
  // Do not rebuild a screen with text being written.
  if (!document.body.classList.contains('out') && !unsaved()) route();
});

document.addEventListener('keydown', event => {
  if (document.body.classList.contains('out') || event.defaultPrevented) return;
  if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === 'k') {
    event.preventDefault();
    if (!document.querySelector('dialog[open]')) search();
  } else if (event.altKey && !event.ctrlKey && !event.metaKey && event.code === 'KeyN' && !document.querySelector('dialog[open]')) {
    event.preventDefault();
    location.hash = '#/new';
  }
});

document.querySelector('.skip').addEventListener('click', event => { event.preventDefault(); main.focus(); });

/* Signing in and out */
async function signOut() {
  if (unsaved() && !await ask()) return;
  try { await post('/logout'); }
  catch (error) { if (error.code !== 'signed_out') return toast(error.message); }
  history.replaceState(null, '', '#/');
  signIn({ signed_in: false, password_set: true });
}

async function signIn(session) {
  if (document.body.classList.contains('out') && main.querySelector('.signin')) return;
  const mine = ++turn;
  document.body.classList.add('out');
  document.querySelectorAll('dialog[open]').forEach(d => d.close());
  list.replaceChildren();
  items = [];
  loaded = false;
  const root = h('div', { class: 'page' });
  place(root);
  const page = await import('./pages/signin.js');
  if (mine !== turn) return;
  current.cleanup = await page.show(root, { passwordSet: session?.password_set !== false, done: enter });
}

function enter() {
  document.body.classList.remove('out');
  first = false;
  route();
}

window.addEventListener('signed-out', () => signIn());

async function start() {
  buildSide();
  try {
    const session = await get('/session');
    if (!session.signed_in) return signIn(session);
    document.body.classList.remove('out');
    route();
  } catch (error) {
    main.replaceChildren(notice('Arivu did not answer', error.message, { label: 'Try again', run: start }));
  }
}
start();
