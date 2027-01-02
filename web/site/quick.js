// The Ctrl K window: one field that finds memories by words and runs commands.
import { get, query } from './api.js';
import { h, icon } from './ui.js';

const go = hash => () => { location.hash = hash; };
const COMMANDS = [
  ['New memory', 'plus', go('#/new')],
  ['Map', 'map', go('#/map')],
  ['Changes', 'clock', go('#/changes')],
  ['Connected AIs', 'plug', go('#/ais')],
  ['Paste a chat', 'paste', go('#/paste')],
  ['Copy for an AI', 'copy', go('#/copy')],
  ['Trash', 'trash', go('#/trash')],
  ['Switch light or dark', 'theme', () => dispatchEvent(new Event('toggle-theme'))],
];

let open = null;

/** The text with each searched word marked. */
function marked(text, words) {
  if (!words.length) return [text];
  const any = new RegExp(`(${words.map(w => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|')})`, 'giu');
  return text.split(any).map((part, i) => (i % 2 ? h('mark', {}, part) : part));
}

export function openQuick() {
  if (open?.isConnected && open.open) return;
  const back = document.activeElement;
  let options = [];          // {element, run}
  let active = 0;
  let asked = 0;
  let timer = 0;
  let chose = false;

  const field = h('input', {
    type: 'text', class: 'q-field', role: 'combobox', 'aria-expanded': 'true', 'aria-controls': 'q-list', 'aria-autocomplete': 'list',
    'aria-label': 'Find a memory or a command', placeholder: 'Find a memory or a command', autocomplete: 'off', spellcheck: 'false',
  });
  const list = h('div', { class: 'q-list', id: 'q-list', role: 'listbox', 'aria-label': 'Results' });
  const status = h('p', { class: 'q-status', role: 'status' }, 'Loading…');
  const box = h('dialog', { class: 'quick', 'aria-label': 'Search' },
    h('div', { class: 'q-top' }, icon('search'), field,
      h('button', { type: 'button', class: 'ib q-close', onclick: () => box.close() }, 'Close')),
    status, list,
    h('p', { class: 'q-keys' }, 'Enter opens. Ctrl Enter writes a new memory with this title. Esc closes.'));

  function select(i, scroll = true) {
    if (!options.length) return field.removeAttribute('aria-activedescendant');
    options[active]?.element.setAttribute('aria-selected', 'false');
    active = (i + options.length) % options.length;
    const { element } = options[active];
    element.setAttribute('aria-selected', 'true');
    field.setAttribute('aria-activedescendant', element.id);
    if (scroll) element.scrollIntoView({ block: 'nearest' });
  }

  function run(option) {
    if (!option) return;
    chose = true;
    box.close();
    option.run();
  }

  const create = () => {
    const title = field.value.trim();
    run({ run: go(title ? `#/new?title=${encodeURIComponent(title.replace(/\p{Surrogate}/gu, ''))}` : '#/new') });
  };

  function draw(memories, typed) {
    const words = typed.split(/\s+/).filter(Boolean);
    options = [];
    const option = (action, ...content) => {
      const i = options.length;
      const element = h('div', {
        class: 'q-option', id: `q-option-${i}`, role: 'option', 'aria-selected': 'false',
        onmousedown: e => e.preventDefault(), onmousemove: () => { if (active !== i) select(i, false); },
        onclick: () => run(options[i]),
      }, ...content);
      options.push({ element, run: action });
      return element;
    };
    const group = (name, items) => items.length
      && h('div', { role: 'group', 'aria-label': name }, h('div', { class: 'q-group', 'aria-hidden': 'true' }, name), items);

    const lower = typed.toLowerCase();
    const commands = COMMANDS.filter(([name]) => words.every(w => name.toLowerCase().includes(w.toLowerCase())));
    // A command goes first when what was typed is how its name begins.
    const first = typed && commands.some(([name]) => name.toLowerCase().startsWith(lower));
    const commandRows = () => group('Commands', commands.map(([name, symbol, action]) => option(action, icon(symbol), h('span', {}, name))));
    const memoryRows = () => group(typed ? 'Memories' : 'Newest memories', memories.map(m => option(go(`#/memory/${m.id}`),
      h('div', { class: 'q-memory' },
        h('b', {}, marked(m.title, words)),
        m.snippet && h('span', {}, marked(m.snippet.replace(/\[\[|\]\]/g, ''), words))))));

    let groups = first ? [commandRows(), memoryRows()] : [memoryRows(), commandRows()];
    if (typed && !memories.length) {
      groups = [...groups, group('New', [option(create, icon('plus'), h('span', {}, `New memory “${typed}”`))])];
    }
    list.replaceChildren(...groups.filter(Boolean));
    status.textContent = memories.length ? '' : typed ? 'No memory has these words.' : 'No memories yet.';
    active = 0;
    select(0);
    list.scrollTop = 0;
  }

  async function find() {
    const mine = ++asked;
    const typed = field.value.trim();
    try {
      const answer = await get(`/memories${query(typed ? { q: typed, limit: 20 } : { limit: 8 })}`);
      if (mine === asked) draw(answer.items, typed);
    } catch (error) {
      if (mine !== asked) return;
      draw([], typed);
      status.textContent = error.message;
    }
  }

  field.addEventListener('input', () => {
    asked++;                 // An answer on its way is now old.
    clearTimeout(timer);
    timer = setTimeout(find, 120);
  });
  box.addEventListener('keydown', e => {
    if (e.isComposing) return;
    if (e.key === 'ArrowDown') select(active + 1);
    else if (e.key === 'ArrowUp') select(active - 1);
    else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) create();
    else if (e.key === 'Enter' && e.target === field) run(options[active]);
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') box.close();
    else return;
    e.preventDefault();
  });
  // A click on the dimmed page around the window closes it.
  box.addEventListener('click', e => { if (e.target === box) box.close(); });
  box.addEventListener('close', () => {
    asked++;
    clearTimeout(timer);
    box.remove();
    open = null;
    // After a choice the next screen takes the focus.
    if (!chose && back?.isConnected) back.focus();
  });

  open = box;
  document.body.append(box);
  box.showModal();
  field.focus();
  find();
}
