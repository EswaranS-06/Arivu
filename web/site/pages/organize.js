// "Make memories" on Paste a chat: the AI service proposes memories, the owner
// edits and ticks them, and only "Save ticked" saves anything.
import { h, toast, confirmBox, changed } from '../ui.js';
import { get, post, put } from '../api.js';
import { follow, duration } from '../job.js';

const STORE = 'arivu.organize';   // what was sent, the owner's edits and what is saved

function read() {
  try { return JSON.parse(localStorage.getItem(STORE)) ?? {}; } catch { return {}; }
}
function write(record) {
  try { localStorage.setItem(STORE, JSON.stringify(record)); } catch { /* storage is off or full */ }
}

const same = (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** Points [[old]] links, with or without a label, at the new title. */
function relink(text, renames) {
  return text.replace(/\[\[([^\[\]|#\n]+)([#|][^\[\]\n]*)?\]\]/g, (all, name, rest = '') => {
    const to = renames.get(name.trim().toLowerCase());
    return to ? `[[${to}${rest}]]` : all;
  });
}

export function organizePart(state) {
  let info = null;              // GET /api/organize
  let job = null;
  let record = read();          // {id, sig, sent, title, edits, saved, chat, dismissed}
  let chat = () => ({ title: '', text: '' });
  let textSaved = () => {};
  let pasteAnother = () => {};
  let sending = false;
  let saving = false;
  let gone = false;
  let stopJob = null;

  const button = h('button', { class: 'btn p', type: 'button', disabled: true, 'aria-describedby': 'organize-about', onclick: () => start() }, 'Make memories');
  const about = h('p', { id: 'organize-about', class: 'hint' });
  const problem = h('p', { class: 'err', role: 'alert' });
  const said = h('p', { class: 'sr-only', role: 'status' });
  const outcome = h('div', {});
  const node = h('div', { class: 'organize' }, problem, said, outcome);

  load();

  async function load() {
    about.textContent = '';
    outcome.replaceChildren();
    try {
      const data = await get('/organize');
      if (gone) return;
      info = data;
      take(info.job);
    } catch (error) {
      if (gone || error.code === 'signed_out') return;
      outcome.replaceChildren(h('p', { class: 'err' }, `Make memories did not load. ${error.message}`),
        h('button', { class: 'btn', type: 'button', onclick: load }, 'Try again'));
    }
  }

  function textChanged() {
    const { text } = chat();
    const tooBig = info && new TextEncoder().encode(text).length > info.max_bytes;
    button.disabled = sending || saving || !info?.ready || !text.trim() || tooBig || job?.state === 'running';
    problem.textContent = '';
    if (!info) return;
    if (!info.ready) {
      about.replaceChildren('To make memories, first choose an AI service in ', h('a', { href: '#/settings' }, 'Settings'), '.');
    } else if (tooBig) {
      about.textContent = `This chat is too long to make memories from. The limit is ${Math.round(info.max_bytes / 1000)} KB. Paste it in parts.`;
    } else {
      about.textContent = `Make memories sends the chat, and the titles of related memories, to ${info.provider} (model ${info.model}). Nothing is saved until you press Save.`;
    }
  }

  const unsavedProposals = () => job?.state === 'done' && !record.dismissed && job.memories.some((m, i) => record.saved?.[i] === undefined);

  async function start() {
    const { title, text } = chat();
    if (button.disabled) return;
    if (unsavedProposals() && !await confirmBox({ title: 'Replace the proposed memories?', text: 'The ones you have not saved will be lost.', yes: 'Replace', danger: false })) return;
    sending = true;
    button.disabled = true;
    problem.textContent = '';
    try {
      const { id } = await post('/organize', { text });
      record = { id, sent: text, title, edits: {}, saved: {} };
      write(record);
      sending = false;
      state.pending = false;
      if (!gone) take({ id, state: 'running', seconds: 0 });
    } catch (error) {
      sending = false;
      if (gone) return;
      if (error.code === 'busy' || error.code === 'not_set_up') await load();
      else textChanged();
      problem.textContent = error.message;
    }
  }

  function take(next) {
    const before = job;
    job = next;
    stopJob?.();
    textChanged();
    if (!job) { outcome.replaceChildren(); return; }
    if (job.state === 'running') {
      const passed = h('p', {});
      const lost = h('p', { class: 'err', role: 'status' });
      outcome.replaceChildren(passed, h('p', { class: 'hint' }, 'This can take a few minutes. You can leave this page and come back.'), lost);
      said.textContent = 'Making memories has started.';
      stopJob = follow(job, {
        tick: (seconds, trouble) => { passed.textContent = `Making memories… ${duration(seconds)} so far.`; lost.textContent = trouble; },
        end: take,
        gone: load,
      });
    } else if (job.state === 'done') {
      proposals();
      if (before?.state === 'running') said.textContent = 'The proposed memories are ready.';
    } else {
      said.textContent = '';
      outcome.replaceChildren(h('p', { class: 'err', role: 'alert' }, `Making memories did not work. ${job.message}`));
    }
  }

  function proposals() {
    // Job numbers start again when Arivu restarts, so compare the titles too.
    const sig = JSON.stringify(job.memories.map(m => m.title));
    if (record.id !== job.id || (record.sig && record.sig !== sig)) record = { id: job.id, edits: {}, saved: {} };
    record.sig = sig;
    write(record);
    if (record.dismissed) { outcome.replaceChildren(); return; }
    if (!job.memories.length) {
      outcome.replaceChildren(h('p', {}, 'The AI found nothing in this chat to remember.'));
      return;
    }

    const rows = job.memories.map((memory, i) => proposal(memory, i));
    const whole = h('input', { type: 'checkbox', id: 'keep-chat', checked: record.chat !== undefined, disabled: record.chat !== undefined || !record.sent });
    const result = h('p', { class: 'result', role: 'status' });
    const save = h('button', { class: 'btn p', type: 'button', onclick: saveTicked }, 'Save ticked');
    const dismiss = h('button', { class: 'btn', type: 'button', onclick: discard }, 'Discard');
    const again = h('button', { class: 'btn', type: 'button', onclick: () => { discardNow(); pasteAnother(); } }, 'Paste another chat');

    function count() {
      const open = rows.filter(r => !r.isSaved());
      save.disabled = saving || (!open.some(r => r.box.checked) && !(whole.checked && record.chat === undefined));
      save.hidden = !open.length && whole.disabled;
      dismiss.hidden = !open.length;
      again.hidden = Boolean(open.length);
    }

    function discardNow() {
      record.dismissed = true;
      write(record);
      outcome.replaceChildren();
    }

    async function discard() {
      if (!await confirmBox({ title: 'Discard the proposed memories?', text: 'The ones you have not saved will be lost. Your pasted text stays.', yes: 'Discard' })) return;
      discardNow();
      textChanged();
      button.focus();
    }

    async function saveTicked() {
      saving = true;
      save.textContent = 'Saving…';
      result.textContent = '';
      count();
      textChanged();
      const chosen = rows.filter(r => !r.isSaved() && r.box.checked);
      // A new memory saved under another title: point the other memories' links at it.
      const renames = new Map(rows.filter(r => !r.memory.existing && r.title() && !same(r.title(), r.memory.title))
        .map(r => [r.memory.title.trim().toLowerCase(), r.title()]));
      let failed = 0;
      for (const row of chosen) if (!await row.save(renames)) failed++;
      if (whole.checked && record.chat === undefined && !await saveChat()) failed++;
      saving = false;
      save.textContent = 'Save ticked';
      changed();
      count();
      textChanged();
      if (failed) result.textContent = `${failed} could not be saved. See above, then try again.`;
      else {
        result.textContent = 'Saved.';
        if (!rows.some(r => !r.isSaved())) state.pending = false;
        textSaved();
      }
    }

    const chatPlace = h('p', { class: 'saved-chat' });
    function showChat() {
      if (record.chat) chatPlace.replaceChildren('The whole chat is saved: ', h('a', { href: `#/memory/${record.chat.id}` }, record.chat.title));
    }

    async function saveChat() {
      const name = record.title;
      for (let n = 1; ; n++) {
        const title = n > 1 ? `${name} (${n})` : name;
        try {
          const made = await post('/memories', { title, text: record.sent });
          record.chat = { id: made.id, title };
          write(record);
          whole.disabled = true;
          showChat();
          return true;
        } catch (error) {
          if (error.code === 'title_taken' && n < 20) continue;
          chatPlace.replaceChildren(h('span', { class: 'err' }, `The whole chat was not saved. ${error.message}`));
          return false;
        }
      }
    }

    whole.addEventListener('change', count);
    for (const row of rows) row.box.addEventListener('change', count);
    showChat();
    count();
    outcome.replaceChildren(h('section', { 'aria-labelledby': 'proposed-title' },
      h('h2', { id: 'proposed-title', class: 'sec' }, `Proposed memories (${rows.length})`),
      h('p', { class: 'hint' }, 'Read them before you save: an AI can drop or mix up facts. Untick what you do not want. Additions to memories you already have start unticked.'),
      h('ul', { class: 'proposals' }, rows.map(r => r.node)),
      h('label', { class: 'opt', for: 'keep-chat' }, whole, h('span', {}, 'Also keep the whole chat')),
      chatPlace, result,
      h('div', { class: 'row-end' }, dismiss, again, save)));
  }

  function proposal(memory, i) {
    const edit = record.edits[i] ?? {};
    // Additions to a memory start unticked: a pasted chat must not change what you have unless you choose it,
    // and a result already saved elsewhere must not be added twice.
    const box = h('input', { type: 'checkbox', checked: edit.on ?? !memory.existing });
    const title = h('input', { type: 'text', id: `p-title-${i}`, maxlength: 200, autocomplete: 'off', value: edit.title ?? memory.title });
    const text = h('textarea', { id: `p-text-${i}`, rows: 6, value: edit.text ?? memory.text });
    const mark = h('span', { class: 'mark' });
    const error = h('p', { class: 'err', role: 'alert' });
    const node = h('li', {});
    // Another title for an addition makes it a memory of its own.
    const adds = () => memory.existing && same(title.value, memory.title);
    const label = () => {
      mark.textContent = adds() ? `Adds to ${memory.title}` : 'New';
      box.setAttribute('aria-label', `${mark.textContent}. Save ${title.value || 'this memory'}`);
    };
    const keep = () => {
      label();
      record.edits[i] = { on: box.checked, title: title.value, text: text.value };
      write(record);
    };

    function done(id) {
      const name = record.edits[i]?.title?.trim() || memory.title;
      node.replaceChildren(h('p', { class: 'kept' }, h('span', { class: 'mark' }, adds() ? 'Added to' : 'Saved'), h('a', { href: `#/memory/${id}` }, name)));
    }

    async function append(add) {
      let current = await get(`/memories/${memory.existing.id}`);
      for (let attempt = 1; ; attempt++) {
        if (current.trashed) throw new Error('That memory is now in Trash. Change the title to save this as a new memory.');
        try {
          await put(`/memories/${memory.existing.id}`, { version: current.version, text: `${current.text.replace(/\s+$/, '')}\n\n${add}` });
          return memory.existing.id;
        } catch (failure) {
          if (failure.code !== 'conflict') throw failure;
          if (attempt > 1) throw new Error('That memory keeps changing, so nothing was added to it. Try again.');
          current = await get(`/memories/${memory.existing.id}`);
        }
      }
    }

    async function save(renames) {
      error.textContent = '';
      const name = title.value.trim();
      const body = relink(text.value.trim(), renames);
      if (!name) { error.textContent = 'Write a title first.'; return false; }
      if (!body) { error.textContent = 'There is no text to save.'; return false; }
      keep();
      try {
        const id = adds() ? await append(body) : (await post('/memories', { title: name, text: body })).id;
        record.saved[i] = id;
        write(record);
        done(id);
        return true;
      } catch (failure) {
        error.textContent = failure.code === 'title_taken' ? 'Another memory already has this title. Change the title.' : failure.message;
        return false;
      }
    }

    if (record.saved[i] !== undefined) done(record.saved[i]);
    else {
      label();
      for (const input of [box, title, text]) input.addEventListener(input === box ? 'change' : 'input', keep);
      node.append(
        h('label', { class: 'tick' }, box, mark),
        h('div', { class: 'what' },
          h('div', { class: 'field' }, h('label', { for: `p-title-${i}` }, 'Title'), title),
          h('div', { class: 'field' }, h('label', { for: `p-text-${i}` }, memory.existing ? 'Text to add' : 'Text'), text),
          error));
    }
    return { memory, node, box, save, title: () => title.value.trim(), isSaved: () => record.saved[i] !== undefined };
  }

  return {
    node, button, about, textChanged,
    /** The text last sent, which is safe in this browser. */
    sent: () => record.sent,
    /** The form tells where the chat is and what to do after saving. */
    use(read, afterSave, another) { chat = read; textSaved = afterSave; pasteAnother = another; },
    stop() { gone = true; stopJob?.(); },
  };
}
