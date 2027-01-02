// Who did what and when, newest first, with Undo.
import { get, post } from '../api.js';
import { h, time, toast, notice, changed, moreButton } from '../ui.js';

const VERBS = {
  create: 'Created', update: 'Changed', alter: 'Edited part of the text', append: 'Added text', rename: 'Renamed',
  link_add: 'Added a link', link_remove: 'Removed a link', merge: 'Merged', remove: 'Moved to Trash',
  restore: 'Brought back from Trash', purge: 'Deleted for good', empty_trash: 'Emptied Trash', undo: 'Undid a change',
};

function dayOf(seconds) {
  const date = new Date(seconds * 1000);
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(date).setHours(0, 0, 0, 0)) / 86400000);
  if (days === 0) return 'Today';
  if (days === 1) return 'Yesterday';
  return date.toLocaleDateString('en', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
}

function subject(c) {
  if (c.kind === 'empty_trash') return [h('b', {}, `${c.count} ${c.count === 1 ? 'memory' : 'memories'}`)];
  if (!c.memories.length) return [h('b', {}, 'A deleted memory')];
  const names = c.memories.map((m, i) => [i ? ', ' : '', c.kind === 'purge' ? h('b', {}, m.title) : h('a', { class: 'title', href: `#/memory/${m.id}` }, m.title)]);
  if (c.count > c.memories.length) names.push(h('span', { class: 'quiet' }, ` and ${c.count - c.memories.length} more`));
  return names;
}

export async function show(root) {
  document.title = 'Changes - Arivu';
  let offset, body, day, dayName, seen, undone, more, table;

  function row(c) {
    const verb = VERBS[c.kind] || 'Changed';
    const who = c.by ?? 'You';
    const name = c.memories[0]?.title ?? 'a deleted memory';
    const end = h('td');
    if (undone.has(c.id)) end.append(h('span', { class: 'quiet' }, 'Undone'));
    else if (c.can_undo) end.append(h('button', { class: 'btn', 'aria-label': `Undo: ${verb}, ${name}`, onclick: event => undo(c, event.currentTarget) }, 'Undo'));
    else end.append(h('span', { class: 'quiet' }, 'No undo'));
    if (c.undoes) undone.add(c.undoes);
    return h('tr', {},
      h('td', {}, subject(c), h('span', { class: 'narrow' }, `${verb} · ${who} · `, time(c.time))),
      h('td', { class: 'hide' }, verb),
      h('td', { class: 'hide' }, who),
      h('td', { class: 'hide' }, time(c.time)),
      end);
  }

  async function undo(c, button) {
    button.disabled = true;
    try {
      await post(`/changes/${c.id}/undo`);
      changed();
      toast('Undone');
      await reload();
    } catch (error) {
      if (error.code === 'signed_out') return;
      if (error.code !== 'changed_since') { button.disabled = false; return toast(error.message); }
      button.replaceWith(h('span', { class: 'said', role: 'alert' }, 'Changed again since. ',
        c.memories[0] ? h('a', { href: `#/memory/${c.memories[0].id}` }, 'Open it and use History') : ''));
      toast(error.message);
    }
  }

  async function load() {
    const page = await get(`/changes?offset=${offset}`);
    offset += page.items.length;
    for (const c of page.items) {
      if (seen.has(c.id)) continue;
      seen.add(c.id);
      const name = dayOf(c.time);
      if (name !== dayName) {
        day = h('tbody', {}, h('tr', { class: 'day' }, h('th', { colspan: 5, scope: 'colgroup' }, dayName = name)));
        table.append(day);
      }
      day.append(row(c));
    }
    more.hidden = !page.more;
    return page.items.length;
  }

  async function reload() {
    offset = 0; dayName = ''; seen = new Set(); undone = new Set();
    table = h('table', { class: 'changes' }, h('thead', {}, h('tr', {},
      h('th', {}, 'Memory'), h('th', { class: 'hide' }, 'What happened'), h('th', { class: 'hide' }, 'Who'), h('th', { class: 'hide' }, 'When'),
      h('th', {}, h('span', { class: 'off-screen' }, 'Undo')))));
    more = moreButton(root, load);
    more.hidden = true;
    body = h('div', {}, h('p', { class: 'loading' }, 'Loading…'));
    const page = h('div', { class: 'in' }, h('h1', {}, 'Changes'), h('p', { class: 'd' }, 'Everything you and your AIs did. Undo brings the old version back.'), body);
    const top = root.scrollTop;
    // Keep the old list on screen until the new one is ready.
    if (!root.firstChild) root.append(page);
    let count;
    try { count = await load(); }
    catch (error) {
      if (error.code === 'signed_out') return;
      root.replaceChildren(page);
      body.replaceChildren(notice('Changes could not be loaded', error.message, { label: 'Try again', run: () => { root.replaceChildren(); reload(); } }));
      return;
    }
    body.replaceChildren(...(count ? [table, more] : [h('p', {}, 'Nothing has happened yet. Changes show here when you or an AI write a memory.')]));
    root.replaceChildren(page);
    root.scrollTop = top;
  }

  await reload();
}
