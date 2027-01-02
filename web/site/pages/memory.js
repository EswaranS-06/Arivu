// One memory: reading it, its history, and the screens to write or change it.
import { get, post, put } from '../api.js';
import { h, icon, time, toast, copyText, notice, changed, moreButton, bringBack } from '../ui.js';

const home = () => { location.hash = '#/'; };

export async function show(root, params) {
  if (!params.id && location.hash.startsWith('#/new')) return write(root, null, params.title || '');
  let cleanups = [];
  const clean = () => { cleanups.forEach(run => run()); cleanups = []; };

  async function open(focus) {
    let memory;
    try { memory = await get(`/memories/${params.id}`); }
    catch (error) {
      if (error.code === 'signed_out') return;
      clean();
      root.className = 'page';
      document.title = 'Memory - Arivu';
      root.replaceChildren(error.status === 404 || !params.id
        ? notice('This memory does not exist', 'It may have been deleted for good, or the address is wrong.', { label: 'Go to your memories', run: home })
        : notice('This memory could not be loaded', error.message, { label: 'Try again', run: () => open(true) }));
      return;
    }
    if (!root.isConnected) return;
    clean();
    if (params.edit && !memory.trashed) return write(root, memory);
    await read(memory);
    if (focus) focusHeading();
  }

  const focusHeading = () => {
    const heading = root.querySelector('h1');
    if (heading) { heading.tabIndex = -1; heading.focus({ preventScroll: true }); }
  };

  async function act(run) {
    try { await run(); }
    catch (error) {
      if (error.code === 'signed_out') return;
      toast(error.code === 'conflict' ? 'This memory changed in the meantime. Look at it again, then repeat.' : error.message);
      if (error.code === 'conflict' || error.code === 'changed_since') await open(true);
    }
  }

  const undo = memory => act(async () => {
    await post(`/changes/${memory.change}/undo`);
    changed();
    toast('Undone');
    await open(true);
  });

  const restore = memory => act(async () => {
    if (!await bringBack(post, memory.id, memory.title)) return;
    changed();
    toast('Brought back');
    await open(true);
  });

  const remove = memory => act(async () => {
    await post(`/memories/${memory.id}/remove`, { version: memory.version });
    changed(memory.id);
    await open(true);
    toast('Moved to Trash', { label: 'Undo', run: () => act(async () => {
      if (!await bringBack(post, memory.id, memory.title)) return;
      changed();
      // The owner may have moved on while the message was showing.
      if (root.isConnected) await open(true);
      else location.hash = `#/memory/${memory.id}`;
    }) });
  });

  // Memories that might belong with this one. Extra help: if it cannot be had,
  // the page stays as it is.
  async function suggest(memory, aside, before) {
    let items;
    try { ({ items } = await get(`/memories/${memory.id}/related`)); }
    catch { return; }
    if (!aside.isConnected || !items?.length) return;
    aside.insertBefore(h('section', {}, h('h2', {}, 'Might be related'), items.map(item => {
      const button = h('button', { class: 'btn', 'aria-label': `Link ${item.title}`, onclick: () => link(memory, item, button) }, 'Link');
      return h('div', { class: 'sg' },
        h('div', {}, h('a', { class: 'a', href: `#/memory/${item.id}` }, item.title), WHY[item.why] && h('small', {}, WHY[item.why])),
        button);
    })), before);
  }

  // Draws the memory again without moving the reader from where they were.
  const refresh = async () => {
    const places = () => [root, root.querySelector('.doc')];
    const tops = places().map(el => el?.scrollTop ?? 0);
    await open(true);
    places().forEach((el, i) => { if (el) el.scrollTop = tops[i]; });
  };

  const link = (memory, item, button) => act(async () => {
    button.disabled = true;
    let saved;
    try { saved = await post(`/memories/${memory.id}/link`, { version: memory.version, title: item.title }); }
    catch (error) {
      button.disabled = false;
      if (error.code !== 'conflict') throw error;
      toast('This memory changed in the meantime, so nothing was linked. It is up to date now: press Link again.');
      if (root.isConnected) await refresh();
      return;
    }
    changed();
    toast(`Linked to “${item.title}”`, { label: 'Undo', run: () => act(async () => {
      await post(`/changes/${saved.change}/undo`);
      changed();
      toast('Link removed');
      if (root.isConnected) await refresh();
    }) });
    if (root.isConnected) await refresh();
  });

  async function read(memory) {
    const { render } = await import('../markdown.js');
    // A memory that names itself is not a link worth listing.
    const out = memory.links.out.filter(l => l.id !== memory.id);
    const incoming = memory.links.incoming.filter(l => l.id !== memory.id);
    const ids = new Map(memory.links.out.map(l => [l.title.toLowerCase(), l.id]));
    const resolve = title => ids.get(title.trim().toLowerCase()) ?? null;
    const body = text => h('div', { class: 'body' }, render(text, { resolve }));

    document.title = `${memory.title} - Arivu`;
    const article = h('article', { class: 'txt' });
    let historyOpen = false;

    const current = () => {
      const who = memory.by ?? 'you';
      const merged = memory.merged_into;
      article.replaceChildren(
        h('h1', {}, memory.title),
        h('p', { class: 'meta' },
          h('span', {}, `${memory.version === 1 ? 'Created' : 'Changed'} by ${who} `, time(memory.updated)),
          !memory.trashed && memory.change && h('button', { class: 'a', onclick: () => undo(memory), title: 'Undo the latest change' }, 'Undo'),
          h('span', {}, `Version ${memory.version}`)),
        memory.trashed ? h('div', { class: 'banner' },
          h('span', {}, 'This memory is in Trash. Moved ', time(memory.trashed), '.',
            merged && [' It was merged into ', h('a', { href: `#/memory/${merged.id ?? merged}` }, merged.title ?? 'another memory'), '.']),
          h('button', { class: 'btn p', onclick: () => restore(memory) }, 'Bring back')) : '',
        memory.text.trim() ? body(memory.text) : h('p', { class: 'quiet' }, 'This memory has no text yet.'));
    };

    const versions = async () => {
      const rows = h('ul', { class: 'rows' });
      let offset = 0;
      let more;
      const load = async () => {
        const page = await get(`/memories/${memory.id}/history?offset=${offset}`);
        offset += page.items.length;
        rows.append(...page.items.map(v => h('li', {},
          h('div', { class: 'what' }, h('b', {}, `Version ${v.version}`),
            h('p', {}, `${KINDS[v.kind] || 'Changed'} by ${v.by ?? 'you'} `, time(v.time), v.title !== memory.title && `, titled “${v.title}”`)),
          v.version === memory.version ? h('span', { class: 'quiet' }, 'Latest')
            : h('button', { class: 'btn', onclick: () => old(v.version), 'aria-label': `View version ${v.version}` }, 'View'))));
        more.hidden = !page.more;
      };
      article.replaceChildren(h('h1', {}, 'History'), h('p', { class: 'meta' }, h('span', {}, memory.title)), rows);
      more = moreButton(root.querySelector('.doc'), load);
      more.hidden = true;
      article.append(more);
      try { await load(); }
      catch (error) { if (error.code !== 'signed_out') article.append(h('p', { class: 'err', role: 'alert' }, error.message)); }
      focusHeading();
    };

    const old = n => act(async () => {
      const v = await get(`/memories/${memory.id}/versions/${n}`);
      article.replaceChildren(
        h('h1', {}, v.title),
        h('div', { class: 'banner' },
          h('span', {}, `Version ${v.version}, saved by ${v.by ?? 'you'} `, time(v.time), '. This is not the latest.'),
          h('button', { class: 'btn', onclick: versions }, 'Back to History'),
          !memory.trashed && h('button', { class: 'btn p', onclick: () => revert(v) }, 'Bring this version back')),
        body(v.text));
      focusHeading();
    });

    const revert = v => act(async () => {
      await put(`/memories/${memory.id}`, { version: memory.version, title: v.title, text: v.text });
      changed();
      toast(`Version ${v.version} is back`);
      await open(true);
    });

    const historyButton = h('button', { class: 'ib', 'aria-pressed': 'false', onclick: () => {
      historyOpen = !historyOpen;
      historyButton.setAttribute('aria-pressed', String(historyOpen));
      if (historyOpen) versions();
      else { current(); focusHeading(); }
    } }, icon('clock'), 'History');

    current();

    const doc = h('div', { class: 'doc' },
      h('div', { class: 'bar' }, h('span', { class: 'sp' }),
        !memory.trashed && h('a', { class: 'ib', href: `#/memory/${memory.id}/edit` }, icon('edit'), 'Edit'),
        h('button', { class: 'ib', title: 'Copy as Markdown', onclick: () => copyText(`# ${memory.title}\n\n${memory.text}`, 'Copied as Markdown') }, icon('copy'), 'Copy'),
        historyButton,
        !memory.trashed && h('button', { class: 'ib', onclick: () => remove(memory) }, icon('trash'), 'Move to Trash')),
      article);

    const links = (title, list) => list.length && h('section', {}, h('h2', {}, title),
      list.map(l => h('a', { class: 'bl', href: `#/memory/${l.id}` }, h('b', {}, l.title))));
    const unwritten = memory.links.not_written;
    const nearby = (out.length || incoming.length) && h('section', {}, h('h2', {}, 'Nearby'), h('div', { class: 'near' }));
    const aside = h('aside', { class: 'right', 'aria-label': 'Links of this memory' },
      links('Linked from', incoming) || '',
      links('Links to', out) || '',
      unwritten.length ? h('section', {}, h('h2', {}, 'Not written yet'),
        unwritten.map(title => h('a', { class: 'bl', href: `#/new?title=${encodeURIComponent(title)}`, title: `Write “${title}”` }, h('b', {}, title), h('span', {}, 'Write this memory')))) : '',
      nearby || '');
    if (!aside.childElementCount) aside.append(h('p', { class: 'quiet' }, 'No links yet. Write [[Title]] in the text to link another memory.'));

    root.className = 'page note';
    root.replaceChildren(doc, aside);
    root.scrollTop = 0;
    if (!memory.trashed) suggest(memory, aside, nearby || null);

    if (nearby) {
      try {
        const { miniMap } = await import('../minimap.js');
        const stop = await miniMap(nearby.lastChild, memory);
        if (typeof stop === 'function') cleanups.push(stop);
      } catch (error) {
        console.warn(error);
        nearby.remove();
      }
    }
  }

  await open(false);
  return clean;
}

const WHY = { names: 'This text names it', named: 'Its text names this one', similar: 'Close in meaning' };

const KINDS = { create: 'Created', update: 'Changed', alter: 'Edited', append: 'Added to', rename: 'Renamed', link_add: 'Link added',
  link_remove: 'Link removed', merge: 'Merged', remove: 'Moved to Trash', restore: 'Brought back', undo: 'Undone' };

// A new memory (memory is null) or a change to one. The editor keeps the draft,
// puts the cursor in place and asks before Cancel throws text away.
async function write(root, memory, title = '') {
  const { editor } = await import('../editor.js');
  const box = editor({
    id: memory?.id ?? null,
    version: memory?.version ?? null,
    title: memory?.title ?? title,
    text: memory?.text ?? '',
    draftKey: `arivu-draft:${memory ? memory.id : title ? `new:${title}` : 'new'}`,
    onSaved: saved => { changed(); location.hash = `#/memory/${saved.id}`; },
    onCancel: () => { location.hash = memory ? `#/memory/${memory.id}` : '#/'; },
  });
  const heading = memory ? `Edit ${memory.title}` : 'New memory';
  document.title = `${heading} - Arivu`;
  root.className = 'page';
  root.unsaved = box.unsaved;
  root.replaceChildren(h('div', { class: 'in' }, h('h1', { class: 'off-screen' }, heading), box));
}
