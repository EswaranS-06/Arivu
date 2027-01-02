// The setup guide: a tab for each app with its steps and the instruction prompt.
// Used by "Connected AIs" and by the permission page, so it loads only ui.js and
// guides.js, which the public name serves too.
import { h, copyText } from './ui.js';
import { GUIDES } from './guides.js';

const number = new Intl.NumberFormat('en');

/** The tab for the host an app sends the browser back to. */
export function guideFor(host) {
  return GUIDES.find(g => g.hosts.includes(host))?.id ?? 'other';
}

// A command or settings text inside a step, which gets its own box and button.
const CODE = /^([^]*?:)[ \n]+((?:export |claude mcp |codex mcp |opencode mcp |\{|\[mcp)[^]*?)(?:\s{3,}([^]*))?$/;

function codeBox(text, name) {
  return h('div', { class: 'code' }, h('code', {}, text),
    h('button', { type: 'button', class: 'btn', 'aria-label': `Copy ${name}`, onclick: () => copyText(text) }, 'Copy'));
}

// Plain text to elements: https addresses become links.
function linked(text) {
  return text.split(/(https:\/\/[^\s{}"']*[^\s{}"'.,;:)])/).map((part, i) =>
    i % 2 ? h('a', { href: part, target: '_blank', rel: 'noopener noreferrer' }, part) : part);
}

function line(template, values) {
  const fill = text => text.replaceAll('{URL}', values.url).replaceAll('{KEY}', values.key);
  const found = template.match(CODE);
  if (!found) {
    // Link first, then fill: the owner's own address is not a link to follow.
    return linked(template).map(part => (typeof part === 'string' ? fill(part) : part));
  }
  const [, before, code, after] = found;
  return [line(before, values), codeBox(fill(code), 'this'), after ? h('span', {}, line(after, values)) : null];
}

/**
 * Tabs with one panel. `values(guide)` gives {url, key, hint} for that app.
 * `level` is the heading level inside the panel. `onChoose(id)` hears the tab.
 */
export function guideTabs({ selected, values, level = 3, onChoose }) {
  const panel = h('div', { role: 'tabpanel', id: 'guide-panel', tabindex: '0' });
  const buttons = GUIDES.map((guide, i) => h('button', {
    type: 'button', role: 'tab', id: `guide-tab-${guide.id}`, 'aria-controls': 'guide-panel',
    onclick: () => choose(i), onkeydown: keys,
  }, guide.name));

  function choose(i) {
    buttons.forEach((b, j) => {
      b.setAttribute('aria-selected', String(i === j));
      b.tabIndex = i === j ? 0 : -1;
    });
    panel.setAttribute('aria-labelledby', buttons[i].id);
    panel.replaceChildren(...content(GUIDES[i], values(GUIDES[i]), level));
    onChoose?.(GUIDES[i].id);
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

  choose(Math.max(0, GUIDES.findIndex(g => g.id === selected)));
  return h('div', { class: 'guide' },
    h('div', { class: 'tabs', role: 'tablist', 'aria-label': 'Choose your app' }, buttons), panel);
}

function content(guide, values, level) {
  const heading = text => h(`h${level}`, {}, text);
  const steps = list => h('ol', { class: 'steps' }, list.map(step => h('li', {}, line(step, values))));
  const length = [...guide.prompt].length;
  const size = guide.limit
    ? `${number.format(length)} characters. The box takes ${number.format(guide.limit)}.`
    : `${number.format(length)} characters. No limit is published.`;
  return [
    heading('1. Connect Arivu'),
    h('p', { class: 'address' }, 'Address of your Arivu'),
    codeBox(values.url, 'the address'),
    values.hint ? h('p', { class: 'hint' }, values.hint) : null,
    steps(guide.connect),
    heading('2. Add the instruction prompt'),
    h('p', {}, h('b', {}, 'Where: '), guide.where),
    steps(guide.install),
    h('div', { class: 'prompt' },
      h('pre', { class: 'preview', tabindex: '0', role: 'region', 'aria-label': `Instruction prompt for ${guide.name}` }, guide.prompt),
      h('div', { class: 'prompt-end' },
        h('span', { class: 'hint' }, size,
          guide.limitSource ? [' ', h('a', { href: guide.limitSource, target: '_blank', rel: 'noopener noreferrer' }, 'Source')] : null),
        h('button', { type: 'button', class: 'btn p', onclick: () => copyText(guide.prompt, 'Prompt copied') }, 'Copy prompt'))),
    guide.notes.length ? [heading('Good to know'), h('ul', { class: 'notes' }, guide.notes.map(note => h('li', {}, line(note, values))))] : null,
  ].flat(Infinity).filter(Boolean);
}
