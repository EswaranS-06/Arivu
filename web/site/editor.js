// The editor: a title, a plain text box that grows, [[ suggestions, a preview,
// a draft kept in this browser, and what to do when two people changed one memory.
import { get, post, put, query } from './api.js';
import { h, confirmBox, time } from './ui.js';
import { render, links } from './markdown.js';

let editors = 0;

/** What the server would accept as a title. It still has the last word. */
const usable = title => title.trim() && [...title.trim()].length <= 200 && !/[\u0000-\u001f[\]|#`]|\\$/.test(title.trim());

export function editor({ id = null, version = null, title = '', text = '', draftKey, onSaved, onCancel } = {}) {
  const n = ++editors;
  const key = draftKey || `arivu-draft:${id ?? 'new'}`;
  // A text box keeps only \n, so compare like with like.
  const plain = s => String(s ?? '').replace(/\r\n?/g, '\n');
  let base = { title: String(title ?? ''), text: plain(text) };   // What is saved now.
  let saveAs = version;                                           // The version a save replaces.
  let draftVersion = version;                                     // The version the writing began from.
  let busy = false;
  let waiting = null;                                             // An old draft not yet dealt with.
  let draftTimer = 0;

  /* Parts */
  // A text box, so that a long title wraps. It never holds a line break.
  const titleBox = h('textarea', { class: 'ed-title', rows: '1', autocomplete: 'off', maxlength: '400', placeholder: 'Title', 'aria-label': 'Title' });
  titleBox.value = base.title;
  const titleGrow = h('div', { class: 'ed-grow-title' }, titleBox);
  const titleError = h('p', { class: 'err', id: `ed-title-error-${n}`, role: 'alert' });
  const area = h('textarea', { class: 'ed-text', rows: '12', 'aria-label': 'Text', placeholder: 'Write here. Type [[ to link another memory.' });
  area.value = base.text;
  const grow = h('div', { class: 'ed-grow' }, area);
  const preview = h('div', { class: 'txt ed-preview', hidden: true, tabindex: '-1' });
  const said = h('p', { class: 'ed-status', role: 'status' });
  const draftBar = h('div', { class: 'banner', hidden: true });
  const conflictBox = h('section', { class: 'ed-conflict', hidden: true, 'aria-labelledby': `ed-conflict-${n}` });
  const listbox = h('ul', { class: 'ed-suggest', id: `ed-suggest-${n}`, role: 'listbox', 'aria-label': 'Memory titles', hidden: true });
  const heard = h('p', { class: 'off-screen', 'aria-live': 'polite' });

  const tool = (label, hint, run) => h('button', { type: 'button', class: 'ib', title: hint, onmousedown: e => e.preventDefault(), onclick: run }, label);
  const tools = h('div', { class: 'ed-tools', role: 'group', 'aria-label': 'Formatting' },
    tool('Heading', 'Make this line a heading', () => prefix('## ', /^#{1,6} /)),
    tool('Bold', 'Bold (Ctrl B)', bold),
    tool('List', 'Make these lines a list', () => prefix('- ', /^[-*+] /)),
    tool('Link', 'Link to a memory or a web address', link));
  const previewButton = h('button', { type: 'button', class: 'ib', 'aria-pressed': 'false', onclick: () => showPreview(preview.hidden) }, 'Preview');
  const saveButton = h('button', { type: 'button', class: 'btn p', title: 'Save (Ctrl S)', onclick: () => save() }, 'Save');
  const cancelButton = h('button', { type: 'button', class: 'btn', onclick: cancel }, 'Cancel');

  const root = h('div', { class: 'editor' },
    h('div', { class: 'ed-bar' }, tools, previewButton, h('span', { class: 'sp' }), cancelButton, saveButton),
    draftBar, conflictBox, titleGrow, titleError, grow, preview, said, listbox, heard);

  /* Unsaved state and the draft */
  const dirty = () => titleBox.value !== base.title || area.value !== base.text;
  const flag = () => { window.arivuUnsaved = dirty(); };
  const readDraft = () => {
    try {
      const d = JSON.parse(localStorage.getItem(key));
      return d && typeof d.title === 'string' && typeof d.text === 'string' ? d : null;
    } catch { return null; }
  };
  const dropDraft = () => {
    clearTimeout(draftTimer);
    try { localStorage.removeItem(key); } catch { /* storage is off */ }
  };
  function keepDraft() {
    clearTimeout(draftTimer);
    if (waiting) return;
    if (!dirty()) return dropDraft();
    try {
      localStorage.setItem(key, JSON.stringify({ title: titleBox.value, text: area.value, version: draftVersion, time: Math.floor(Date.now() / 1000) }));
    } catch {
      said.textContent = 'This browser cannot keep a draft. Save often.';
    }
  }
  function changed() {
    grow.setAttribute('data-copy', area.value);
    titleGrow.setAttribute('data-copy', titleBox.value);
    flag();
    clearTimeout(draftTimer);
    draftTimer = setTimeout(keepDraft, 300);
  }
  const lock = on => { titleBox.readOnly = area.readOnly = on; saveButton.disabled = on; };

  function offerDraft() {
    const draft = readDraft();
    if (!draft || (draft.title === base.title && draft.text === base.text)) { if (draft) dropDraft(); return; }
    waiting = draft;
    lock(true);
    const done = () => { waiting = null; draftBar.hidden = true; lock(false); area.focus(); };
    draftBar.replaceChildren(
      h('span', {}, 'You have writing that was not saved, from ', time(draft.time || 0), '.'),
      h('button', { type: 'button', class: 'btn p', onclick: () => {
        done();
        titleBox.value = draft.title;
        area.value = draft.text;
        // Saving with the draft's version shows what changed in the meantime.
        if (draft.version !== undefined) saveAs = draftVersion = draft.version;
        changed();
      } }, 'Restore it'),
      h('button', { type: 'button', class: 'btn', onclick: () => { done(); dropDraft(); } }, 'Discard it'));
    draftBar.hidden = false;
  }

  /* Changing the text so that the browser's own undo still works */
  function replace(from, to, insert, selectFrom, selectTo = selectFrom) {
    if (area.readOnly) return;
    area.focus();
    area.setSelectionRange(from, to);
    const ok = insert ? document.execCommand('insertText', false, insert) : from === to || document.execCommand('delete');
    if (!ok) area.setRangeText(insert, from, to, 'end');
    if (selectFrom !== undefined) area.setSelectionRange(selectFrom, selectTo);
    changed();
  }

  function prefix(mark, existing) {
    const value = area.value;
    const from = value.lastIndexOf('\n', area.selectionStart - 1) + 1;
    const end = value.indexOf('\n', Math.max(area.selectionEnd - (area.selectionEnd > area.selectionStart ? 1 : 0), from));
    const to = end < 0 ? value.length : end;
    const lines = value.slice(from, to).split('\n');
    const remove = lines.every(l => existing.test(l));
    const next = lines.map(l => (remove ? l.replace(existing, '') : mark + l.replace(existing, ''))).join('\n');
    replace(from, to, next, lines.length > 1 ? from : from + next.length, from + next.length);
  }

  function bold() {
    const { selectionStart: a, selectionEnd: b, value } = area;
    const chosen = value.slice(a, b);
    if (value.slice(a - 2, a) === '**' && value.slice(b, b + 2) === '**') replace(a - 2, b + 2, chosen, a - 2, b - 2);
    else replace(a, b, `**${chosen}**`, a + 2, b + 2);
  }

  function link() {
    const { selectionStart: a, selectionEnd: b, value } = area;
    const chosen = value.slice(a, b);
    if (/^(https?:\/\/|mailto:)\S+$/.test(chosen)) return replace(a, b, `[](${chosen})`, a + 1);
    replace(a, b, `[[${chosen}`, a + 2 + chosen.length);
    suggest();
  }

  /* [[ suggestions */
  let options = [];
  let active = 0;
  let typed = null;        // {from, query}: the title being typed.
  let dismissed = -1;
  let asked = 0;
  let suggestTimer = 0;

  function linkBeingTyped() {
    const caret = area.selectionStart;
    if (caret !== area.selectionEnd) return null;
    const line = area.value.slice(area.value.lastIndexOf('\n', caret - 1) + 1, caret);
    const at = line.lastIndexOf('[[');
    const words = line.slice(at + 2);
    if (at < 0 || words.length > 200 || /[[\]|#`]/.test(words)) return null;
    return { from: caret - words.length, query: words };
  }

  function close() {
    asked++;
    clearTimeout(suggestTimer);
    options = [];
    typed = null;
    listbox.hidden = true;
    heard.textContent = '';
    for (const a of ['role', 'aria-expanded', 'aria-controls', 'aria-activedescendant', 'aria-autocomplete']) area.removeAttribute(a);
  }

  function suggest() {
    const now = !area.readOnly && linkBeingTyped();
    if (!now) { dismissed = -1; return close(); }
    if (now.from === dismissed) return;
    if (typed && typed.from === now.from && typed.query === now.query) return;
    typed = now;
    const mine = ++asked;
    clearTimeout(suggestTimer);
    suggestTimer = setTimeout(async () => {
      let found = [];
      let failed = false;
      try { found = (await get(`/titles${query({ q: now.query.trim(), limit: 8 })}`)).items; }
      catch { failed = true; }
      if (mine !== asked) return;
      const word = now.query.trim();
      options = found.filter(m => m.id !== id).map(m => ({ title: m.title, note: '' }));
      if (usable(word) && !found.some(m => m.title.toLowerCase() === word.toLowerCase())) {
        options.push({ title: word, note: failed ? 'Use this title' : 'New title' });
      }
      if (!options.length) { listbox.hidden = true; area.removeAttribute('aria-activedescendant'); return; }
      active = 0;
      drawSuggestions();
    }, 80);
  }

  function drawSuggestions() {
    listbox.replaceChildren(...options.map((o, i) => h('li', {
      id: `ed-option-${n}-${i}`, role: 'option', 'aria-selected': String(i === active),
      onmousedown: e => e.preventDefault(), onclick: () => accept(i),
    }, h('span', {}, o.title), o.note && h('small', {}, o.note))));
    listbox.hidden = false;
    area.setAttribute('role', 'combobox');
    area.setAttribute('aria-autocomplete', 'list');
    area.setAttribute('aria-expanded', 'true');
    area.setAttribute('aria-controls', listbox.id);
    area.setAttribute('aria-activedescendant', `ed-option-${n}-${active}`);
    heard.textContent = `${options.length} ${options.length === 1 ? 'suggestion' : 'suggestions'}`;
    place();
  }

  /** Puts the list under the caret, measured on a hidden copy of the text. */
  function place() {
    const mark = h('span', {}, '\u200b');
    const mirror = h('div', { class: 'ed-mirror', 'aria-hidden': 'true' }, area.value.slice(0, typed.from - 2), mark);
    grow.append(mirror);
    const at = { top: mark.offsetTop + mark.offsetHeight, left: mark.offsetLeft };
    mirror.remove();
    listbox.style.top = `${grow.offsetTop + at.top + 4}px`;
    listbox.style.left = `${Math.max(0, Math.min(grow.offsetLeft + at.left, root.clientWidth - listbox.offsetWidth - 8))}px`;
    listbox.scrollIntoView({ block: 'nearest' });
  }

  function choose(i) {
    active = (i + options.length) % options.length;
    [...listbox.children].forEach((li, k) => li.setAttribute('aria-selected', String(k === active)));
    area.setAttribute('aria-activedescendant', `ed-option-${n}-${active}`);
    listbox.children[active].scrollIntoView({ block: 'nearest' });
  }

  function accept(i) {
    const option = options[i];
    const now = linkBeingTyped();
    if (!option || !now) return close();
    const closed = area.value.slice(area.selectionStart, area.selectionStart + 2) === ']]';
    const end = now.from + option.title.length + 2;
    replace(now.from, area.selectionStart, option.title + (closed ? '' : ']]'), end);
    close();
  }

  /* Preview */
  async function showPreview(on) {
    close();
    previewButton.setAttribute('aria-pressed', String(on));
    preview.hidden = !on;
    grow.hidden = on;
    for (const b of tools.children) b.disabled = on;
    if (!on) return area.focus();
    const source = area.value;
    const ids = new Map();
    const draw = () => {
      const body = h('div', { class: 'body' });
      body.append(source.trim() ? render(source, { resolve: t => ids.get(t) ?? null }) : h('p', { class: 'hint' }, 'Nothing to show yet.'));
      preview.replaceChildren(body);
    };
    draw();
    const wanted = [...new Set(links(source))].slice(0, 50);
    await Promise.all(wanted.map(async t => {
      try { ids.set(t, (await get(`/find${query({ title: t })}`)).id); } catch { /* not written */ }
    }));
    if (ids.size && !preview.hidden && area.value === source) draw();
  }

  /* Saving */
  function titleProblem(message) {
    titleError.textContent = message;
    titleBox.setAttribute('aria-invalid', message ? 'true' : 'false');
    if (message) {
      titleBox.setAttribute('aria-describedby', titleError.id);
      titleBox.focus();
    } else titleBox.removeAttribute('aria-describedby');
  }

  function finish(answer) {
    base = { title: titleBox.value, text: area.value };
    saveAs = draftVersion = answer.version;
    dropDraft();
    flag();
    said.textContent = 'Saved';
    onSaved?.({ id, ...answer, title: base.title, text: base.text });
  }

  async function save() {
    if (busy || waiting) return;
    close();
    titleProblem('');
    said.classList.remove('err');
    if (!titleBox.value.trim()) return titleProblem('Give the memory a short title.');
    if (id !== null && !dirty() && conflictBox.hidden) return finish({ id, version: saveAs });
    busy = true;
    lock(true);
    said.textContent = 'Saving…';
    try {
      const body = { title: titleBox.value.trim(), text: area.value };
      const answer = id === null ? await post('/memories', body) : await put(`/memories/${id}`, { version: saveAs, ...body });
      id = answer.id ?? id;
      titleBox.value = body.title;
      conflictBox.hidden = true;
      saveButton.textContent = 'Save';
      finish(answer);
    } catch (error) {
      said.textContent = '';
      if (error.code === 'conflict' && error.current) conflict(error.current);
      else if (error.code === 'nothing_to_change') { conflictBox.hidden = true; finish({ id, version: saveAs }); }
      else if (String(error.code).startsWith('title')) titleProblem(error.message);
      else {
        said.textContent = `Not saved. ${error.message}`;
        said.classList.add('err');
        keepDraft();
      }
    } finally {
      busy = false;
      lock(false);
    }
  }

  function conflict(current) {
    const theirs = { title: String(current.title ?? ''), text: plain(current.text) };
    // The owner has now seen this version, so the next save replaces it.
    saveAs = current.version;
    keepDraft();
    const rows = difference(area.value, theirs.text);
    const same = !rows.some(r => r.kind);
    saveButton.textContent = 'Save my edited text';
    conflictBox.replaceChildren(...[
      h('h2', { id: `ed-conflict-${n}`, tabindex: '-1' }, 'This memory was changed while you were editing'),
      h('p', {}, 'Your text is below, untouched. Keep it, use the other version, or edit yours by hand and save.'),
      theirs.title !== titleBox.value && h('p', {}, 'Title in the other version: ', h('b', {}, theirs.title)),
      h('p', { class: 'hint' }, same ? 'The text is the same in both.' : '+ only in the other version. − only in yours.'),
      !same && h('ol', { class: 'ed-diff', tabindex: '0', 'aria-label': 'The other version, compared with yours' },
        rows.map(r => h('li', { class: r.kind === '+' ? 'add' : r.kind === '-' ? 'del' : null },
          h('span', { 'aria-hidden': 'true' }, r.kind === '-' ? '−' : r.kind || ' '),
          r.kind && h('span', { class: 'off-screen' }, r.kind === '+' ? 'Only in the other: ' : 'Only in yours: '),
          h('span', {}, r.line)))),
      h('div', { class: 'acts start' },
        h('button', { type: 'button', class: 'btn p', onclick: () => { draftVersion = saveAs; save(); } }, 'Keep mine'),
        h('button', { type: 'button', class: 'btn', onclick: () => {
          if (preview.hidden === false) showPreview(false);
          base = theirs;
          draftVersion = saveAs;
          titleBox.value = theirs.title;
          titleGrow.setAttribute('data-copy', theirs.title);
          replace(0, area.value.length, theirs.text);
          dropDraft();
          flag();
          conflictBox.hidden = true;
          saveButton.textContent = 'Save';
          said.textContent = 'This is now the other version. Ctrl Z in the text brings yours back.';
        } }, 'Use the other'))].filter(Boolean));
    conflictBox.hidden = false;
    root.classList.add('wide');
    conflictBox.firstChild.focus();
  }

  async function cancel() {
    if (dirty() && !await confirmBox({ title: 'Discard your changes?', text: 'What you wrote here will be lost.', yes: 'Discard changes' })) return;
    if (!waiting) dropDraft();
    base = { title: titleBox.value, text: area.value };
    flag();
    onCancel?.();
  }

  /* Events */
  area.addEventListener('input', () => { changed(); suggest(); });
  area.addEventListener('click', suggest);
  area.addEventListener('keyup', e => { if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) suggest(); });
  area.addEventListener('blur', close);
  titleBox.addEventListener('input', () => {
    if (/[\r\n]/.test(titleBox.value)) titleBox.value = titleBox.value.replace(/[\r\n]+/g, ' ');
    titleProblem('');
    changed();
  });
  titleBox.addEventListener('keydown', e => {
    if (e.key === 'Enter' && !e.ctrlKey && !e.metaKey && !e.isComposing) { e.preventDefault(); area.focus(); }
  });

  area.addEventListener('keydown', e => {
    if (listbox.hidden || e.isComposing) return;
    const moves = { ArrowDown: active + 1, ArrowUp: active - 1 };
    if (e.key in moves) choose(moves[e.key]);
    else if ((e.key === 'Enter' || e.key === 'Tab') && !e.ctrlKey && !e.metaKey && !e.shiftKey) accept(active);
    else if (e.key === 'Escape') { dismissed = typed.from; close(); }
    else return;
    e.preventDefault();
  });

  root.addEventListener('keydown', e => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const k = e.key.toLowerCase();
    if (k === 's' || e.key === 'Enter') { e.preventDefault(); save(); }
    else if (k === 'b' && e.target === area) { e.preventDefault(); bold(); }
  });

  /* Leaving: the app removes the element, so watch for that. */
  let shown = false;
  const watch = new MutationObserver(() => {
    if (root.isConnected) {
      if (!shown) {
        shown = true;
        if (id === null && !titleBox.value) titleBox.focus();
        else area.focus({ preventScroll: true });
      }
    } else if (shown) {
      if (dirty()) keepDraft();
      window.arivuUnsaved = false;
      watch.disconnect();
      removeEventListener('pagehide', keepDraft);
      clearTimeout(draftTimer);
    }
  });
  watch.observe(document.body, { childList: true, subtree: true });
  addEventListener('pagehide', keepDraft);

  /** For the app's "Leave without saving?" question. */
  root.unsaved = dirty;

  grow.setAttribute('data-copy', area.value);
  titleGrow.setAttribute('data-copy', titleBox.value);
  offerDraft();
  flag();
  return root;
}

/**
 * Lines of both texts in order. kind '' is in both, '+' only in `theirs`,
 * '-' only in `mine`. Very large differences are shown as one block each.
 */
function difference(mine, theirs) {
  const a = mine.split('\n');
  const b = theirs.split('\n');
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const x = a.slice(head, a.length - tail);
  const y = b.slice(head, b.length - tail);
  const rows = a.slice(0, head).map(line => ({ kind: '', line }));
  if (x.length * y.length <= 4e6) {
    // Longest common subsequence, filled from the end.
    const w = y.length + 1;
    const length = new Uint32Array((x.length + 1) * w);
    for (let i = x.length - 1; i >= 0; i--) {
      for (let j = y.length - 1; j >= 0; j--) {
        length[i * w + j] = x[i] === y[j] ? length[(i + 1) * w + j + 1] + 1 : Math.max(length[(i + 1) * w + j], length[i * w + j + 1]);
      }
    }
    for (let i = 0, j = 0; i < x.length || j < y.length;) {
      if (i < x.length && j < y.length && x[i] === y[j]) { rows.push({ kind: '', line: x[i] }); i++; j++; }
      else if (i < x.length && (j >= y.length || length[(i + 1) * w + j] >= length[i * w + j + 1])) rows.push({ kind: '-', line: x[i++] });
      else rows.push({ kind: '+', line: y[j++] });
    }
  } else {
    for (const line of x) rows.push({ kind: '-', line });
    for (const line of y) rows.push({ kind: '+', line });
  }
  for (const line of a.slice(a.length - tail)) rows.push({ kind: '', line });
  // Too many lines to draw: keep what differs and a little around it.
  if (rows.length <= 2000) return rows;
  const near = rows.map(() => false);
  rows.forEach((r, i) => { if (r.kind) for (let k = Math.max(0, i - 3); k <= Math.min(rows.length - 1, i + 3); k++) near[k] = true; });
  const short = [];
  rows.forEach((r, i) => {
    if (near[i]) short.push(r);
    else if (near[i - 1] || i === 0) short.push({ kind: '', line: '…' });
  });
  return short.slice(0, 4000);
}
