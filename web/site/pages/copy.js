// "Copy for an AI": pick memories and copy them as plain Markdown, for AIs that cannot connect.
import { h, time, toast, copyText, notice, changed } from '../ui.js';
import { get, post, query } from '../api.js';
import { follow, duration } from '../job.js';

const PAGE_SIZE = 50;
const HEADER = 'My notes from Arivu:';
export async function show(root) {
  document.title = 'Copy for an AI - Arivu';
  const picks = new Map();      // id -> {id, title, text, failed}; text is null while it loads
  let term = '';
  let offset = 0;
  let more = false;
  let shown = [];               // memories in the results list
  let timer = null;

  const title = h('h1', { tabindex: '-1' }, 'Copy for an AI');
  const search = h('input', { id: 'find', type: 'search', autocomplete: 'off', 'aria-describedby': 'find-hint' });
  const results = h('div', { class: 'results', 'aria-live': 'polite' }, loading());
  const picked = h('section', { class: 'picked', 'aria-labelledby': 'picked-title' });
  const withTitles = h('input', { type: 'radio', name: 'format', id: 'fmt-titles', value: 'titles', checked: true });
  const textOnly = h('input', { type: 'radio', name: 'format', id: 'fmt-text', value: 'text' });
  const preview = h('pre', { class: 'preview', tabindex: '0', 'aria-labelledby': 'preview-title' });
  const total = h('p', { class: 'hint', 'aria-live': 'polite' });
  const status = h('p', { class: 'hint', role: 'status' });
  const copyButton = h('button', { class: 'btn p', onclick: () => copyText(output(), 'Copied. Paste it into the AI\u2019s chat.') }, 'Copy');
  const compact = compactPart(picks);

  root.replaceChildren(h('div', { class: 'in' }, title,
    h('p', { class: 'd' }, 'For AIs that cannot connect to Arivu. Pick memories, copy them as one text, and paste it into the AI\u2019s chat.'),
    h('form', { role: 'search', onsubmit: e => { e.preventDefault(); clearTimeout(timer); runSearch(); } },
      h('div', { class: 'find' },
        h('div', { class: 'field' },
          h('label', { for: 'find' }, 'Search memories'),
          search),
        h('button', { class: 'btn', type: 'submit' }, 'Search')),
      h('p', { id: 'find-hint', class: 'hint' }, 'Leave it empty to see the newest memories first.')),
    results,
    picked,
    h('fieldset', { class: 'choice' },
      h('legend', {}, 'What to copy'),
      h('label', { class: 'opt', for: 'fmt-titles' }, withTitles, h('span', {}, 'Titles and text')),
      h('label', { class: 'opt', for: 'fmt-text' }, textOnly, h('span', {}, 'Text only'))),
    h('section', { class: 'preview-box', 'aria-labelledby': 'preview-title' },
      h('h2', { id: 'preview-title', class: 'sec' }, 'Preview'),
      preview, total, status,
      h('div', { class: 'row-end' }, copyButton)),
    compact.node));
  title.focus();

  withTitles.addEventListener('change', refresh);
  textOnly.addEventListener('change', refresh);
  search.addEventListener('input', () => {
    clearTimeout(timer);
    timer = setTimeout(runSearch, 300);
  });
  runSearch();
  refresh();
  renderPicked();

  function output() {
    const blocks = [HEADER];
    for (const p of picks.values()) {
      const text = (p.text ?? '').replace(/\s+$/, '');
      if (withTitles.checked) blocks.push(`## ${p.title.replace(/\s+/g, ' ')}\n\n${text}`);
      else blocks.push(text);
    }
    return blocks.join('\n\n');
  }

  function refresh() {
    const list = [...picks.values()];
    const loadingNow = list.some(p => p.text === null && !p.failed);
    const broken = list.some(p => p.failed);
    const text = list.length && !loadingNow && !broken ? output() : '';
    preview.textContent = text || (list.length ? '' : 'Pick a memory to see the text here.');
    total.textContent = text ? `${text.length.toLocaleString('en')} characters in total` : '';
    status.textContent = !list.length ? 'Nothing is picked yet.'
      : loadingNow ? 'Getting the text…'
        : broken ? 'Some memories could not be loaded. Try them again or remove them.' : '';
    copyButton.disabled = !text;
    compact.picksChanged();
  }

  function renderPicked() {
    const list = [...picks.values()];
    picked.replaceChildren(
      h('h2', { id: 'picked-title', class: 'sec' }, `Picked (${list.length})`),
      list.length
        ? h('ul', { class: 'check-list' }, list.map(p => h('li', { class: 'picked-row' },
          h('span', {}, p.title, p.failed ? h('span', { class: 'err' }, ' · could not load') : null),
          h('span', { class: 'row-actions' },
            p.failed ? h('button', { class: 'btn', 'aria-label': `Try again: ${p.title}`, onclick: () => loadText(p.id) }, 'Try again') : null,
            h('button', { class: 'btn', 'aria-label': `Remove ${p.title}`, onclick: () => untick(p.id) }, 'Remove')))))
        : h('p', { class: 'hint' }, 'Tick a memory in the list above. It stays ticked while you search for others.'));
  }

  function untick(id) {
    picks.delete(id);
    const box = results.querySelector(`input[data-id="${id}"]`);
    if (box) box.checked = false;
    renderPicked();
    refresh();
  }

  async function loadText(id) {
    const p = picks.get(id);
    if (!p) return;
    p.failed = false;
    p.text = null;
    renderPicked();
    refresh();
    try {
      const memory = await get(`/memories/${id}`);
      if (picks.get(id) !== p) return;
      p.text = memory.text;
      p.title = memory.title;
    } catch (err) {
      if (picks.get(id) !== p) return;
      p.failed = true;
      toast(`Could not get "${p.title}". ${err.message}`);
    }
    renderPicked();
    refresh();
  }

  function tick(m, on) {
    if (on) {
      picks.set(m.id, { id: m.id, title: m.title, text: null, failed: false });
      renderPicked();
      loadText(m.id);
    } else {
      untick(m.id);
    }
  }

  async function runSearch(next = false) {
    term = search.value.trim();
    if (!next) {
      offset = 0;
      shown = [];
      results.replaceChildren(loading());
    }
    try {
      const data = await get('/memories' + query({ q: term, offset, limit: PAGE_SIZE }));
      shown = next ? shown.concat(data.items) : data.items;
      more = data.more;
      offset = shown.length;
      drawResults();
    } catch (err) {
      results.replaceChildren(failure(err, () => runSearch(next)));
    }
  }

  function drawResults() {
    if (!shown.length) {
      results.replaceChildren(h('p', { class: 'hint' }, term
        ? `No memory matches "${term}". Try other words.`
        : 'Arivu has no memories yet.'));
      return;
    }
    results.replaceChildren(
      h('ul', { class: 'check-list', 'aria-label': 'Memories' }, shown.map(m => h('li', {},
        h('label', { class: 'pick' },
          h('input', { type: 'checkbox', 'data-id': m.id, checked: picks.has(m.id), onchange: e => tick(m, e.target.checked) }),
          h('span', {}, h('b', {}, m.title), h('span', { class: 'hint' }, m.snippet ? ` ${m.snippet.replace(/\[\[|\]\]/g, '')} ` : ' ', time(m.updated))))))),
      more ? h('button', { class: 'btn', onclick: () => runSearch(true) }, 'Show more') : '');
  }

  return compact.stop;
}

// "Compact": the AI service chosen in Settings shortens the picked memories.
// The job runs on the server, so leaving the page does not stop it.
function compactPart(picks) {
  let info = null;              // GET /api/compact
  let job = null;               // the latest job, as the server gives it
  let sending = false;
  let gone = false;
  let stopJob = null;

  const focus = h('input', { id: 'compact-focus', type: 'text', maxlength: 500, autocomplete: 'off' });
  const size = h('input', { id: 'compact-words', type: 'range', step: 50 });
  const sizeShown = h('output', { for: 'compact-words' });
  const instruction = h('textarea', { id: 'compact-instruction', rows: 8, maxlength: 2000 });
  const button = h('button', { class: 'btn p', type: 'submit', disabled: true }, 'Compact');
  const why = h('p', { id: 'compact-why', class: 'hint' });
  const problem = h('p', { class: 'err', role: 'alert' });
  const form = h('form', { onsubmit: e => { e.preventDefault(); start(); } },
    h('div', { class: 'field' },
      h('label', { for: 'compact-focus' }, 'Focus on (optional)'), focus),
    h('div', { class: 'field' },
      h('label', { for: 'compact-words' }, 'Size: ', sizeShown), size),
    h('details', { class: 'fold' },
      h('summary', {}, 'Change the instruction'),
      h('div', { class: 'field' },
        h('label', { for: 'compact-instruction' }, 'Instruction for the model'), instruction),
      h('button', { class: 'btn', type: 'button', onclick: () => { instruction.value = info.instruction; toast('The instruction is back to the default.'); } }, 'Reset')),
    problem, why,
    h('div', { class: 'row-end' }, button));
  const said = h('p', { class: 'sr-only', role: 'status' });
  const outcome = h('div', { class: 'outcome' });
  const body = h('div', {}, loading());
  const about = h('p', { class: 'hint' }, 'An AI service writes a shorter version of the picked memories.');
  const node = h('section', { class: 'compact', 'aria-labelledby': 'compact-title' },
    h('h2', { id: 'compact-title', class: 'sec' }, 'Compact'),
    about,
    body);
  button.setAttribute('aria-describedby', 'compact-why');
  size.addEventListener('input', showSize);

  load();

  function showSize() {
    sizeShown.textContent = `about ${Number(size.value).toLocaleString('en')} words`;
    size.setAttribute('aria-valuetext', `${size.value} words`);
  }

  async function load() {
    body.replaceChildren(loading());
    try {
      const data = await get('/compact');
      if (gone) return;
      const first = !info;
      info = data;
      if (first) {
        size.min = info.words.min;
        size.max = info.words.max;
        size.value = info.words.default;
        instruction.value = info.instruction;
        showSize();
      }
      about.textContent = info.ready
        ? `The picked memories are sent to ${info.provider} (model ${info.model}), which writes a shorter version of them.`
        : 'An AI service writes a shorter version of the picked memories.';
      const setup = info.ready ? form : h('p', { class: 'banner' },
        h('span', {}, 'Compact is not set up yet. Choose an AI service and add its key.'),
        h('a', { class: 'btn', href: '#/settings' }, 'Open Settings'));
      body.replaceChildren(setup, said, outcome);
      take(info.job);
    } catch (err) {
      if (!gone) body.replaceChildren(failure(err, load, 'Compact did not load'));
    }
  }

  function pickedBytes() {
    const encoder = new TextEncoder();
    let bytes = 0;
    for (const p of picks.values()) bytes += encoder.encode(`## ${p.title}\n\n${p.text ?? ''}\n\n`).length;
    return bytes;
  }

  function picksChanged() {
    const list = [...picks.values()];
    const running = job?.state === 'running';
    let reason = '';
    if (running) reason = 'Wait for the running job to finish.';
    else if (!list.length) reason = 'Pick at least one memory first.';
    else if (list.some(p => p.failed)) reason = 'Some memories could not be loaded. Try them again or remove them.';
    else if (list.some(p => p.text === null)) reason = 'Getting the text…';
    else if (info && pickedBytes() > info.max_bytes) reason = 'That is too much text for one go. Pick fewer memories.';
    why.textContent = reason;
    problem.textContent = '';
    button.disabled = sending || !info || !!reason;
  }

  async function start() {
    if (button.disabled) return;
    const words = Number(size.value);
    const request = { ids: [...picks.keys()], words };
    if (focus.value.trim()) request.focus = focus.value.trim();
    if (instruction.value.trim() && instruction.value !== info.instruction) request.instruction = instruction.value;
    sending = true;
    button.disabled = true;
    problem.textContent = '';
    try {
      const { id } = await post('/compact', request);
      sending = false;
      if (!gone) take({ id, state: 'running', seconds: 0 });
    } catch (err) {
      sending = false;
      if (gone) return;
      if (err.code === 'busy' || err.code === 'not_set_up') await load();
      else picksChanged();
      problem.textContent = err.message;
    }
  }

  // Draws a job and keeps asking about it while it runs.
  function take(next) {
    const before = job;
    job = next;
    stopJob?.();
    picksChanged();
    if (!job) { outcome.replaceChildren(); return; }
    if (job.state === 'running') {
      const passed = h('p', {});
      const lost = h('p', { class: 'err', role: 'status' });
      outcome.replaceChildren(passed, h('p', { class: 'hint' }, 'This can take a few minutes. You can leave this page and come back.'), lost);
      said.textContent = 'Compacting has started.';
      stopJob = follow(job, {
        tick: (seconds, trouble) => { passed.textContent = `Compacting… ${duration(seconds)} so far.`; lost.textContent = trouble; },
        end: take,
        gone: load,
      });
    } else if (job.state === 'done') {
      outcome.replaceChildren(result(job));
      if (before?.state === 'running') said.textContent = 'The shorter version is ready.';
    } else {
      outcome.replaceChildren(h('p', { class: 'err', role: 'alert' }, `Compacting did not work. ${job.message}`));
      said.textContent = '';
    }
  }

  function result(done) {
    const save = h('button', { class: 'btn', onclick: () => keep() }, 'Save as a memory');
    const saved = h('p', { class: 'hint', role: 'status' });
    async function keep() {
      save.disabled = true;
      const now = new Date();
      const day = now.toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric' });
      const clock = now.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
      const name = `Compacted notes, ${day}, ${clock}`;
      for (let n = 1; ; n++) {
        try {
          const made = await post('/memories', { title: n > 1 ? `${name} (${n})` : name, text: done.text });
          changed();
          saved.replaceChildren('Saved. ', h('a', { href: `#/memory/${made.id}` }, 'Open the new memory'));
          return;
        } catch (err) {
          if (err.code === 'title_taken' && n < 20) continue;
          save.disabled = false;
          toast(`Could not save. ${err.message}`);
          return;
        }
      }
    }
    return h('div', {},
      h('h3', { id: 'compact-result' }, 'Shorter version'),
      done.cut ? h('p', { class: 'banner' }, h('span', {}, 'The answer reached the size limit, so its end is missing. Ask for more words, or pick fewer memories.')) : null,
      h('pre', { class: 'preview', tabindex: '0', 'aria-labelledby': 'compact-result' }, done.text),
      h('p', { class: 'hint' }, `${done.text.length.toLocaleString('en')} characters, made in ${duration(done.seconds)}.`),
      saved,
      h('div', { class: 'row-end' }, save,
        h('button', { class: 'btn p', onclick: () => copyText(done.text, 'Copied. Paste it into the AI\u2019s chat.') }, 'Copy')));
  }

  function stop() {
    gone = true;
    stopJob?.();
  }

  return { node, picksChanged, stop };
}

function loading() {
  return h('p', { class: 'loading', role: 'status' }, 'Loading…');
}

function failure(err, retry, title = 'The memories did not load') {
  if (err.code === 'offline') {
    return notice('You are offline', 'Arivu cannot be reached. Check that it is running and that you are on its network.', { label: 'Try again', run: retry });
  }
  return notice(title, err.message, { label: 'Try again', run: retry });
}
