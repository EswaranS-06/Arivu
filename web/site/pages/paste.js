// "Paste a chat": save a chat exactly as it is. The text waits in this browser until it is saved.
import { h, copyText } from '../ui.js';
import { post } from '../api.js';
import { organizePart } from './organize.js';

const DRAFT = 'arivu.paste';
const LIMIT = 1024 * 1024; // 1 MB, counted in bytes
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

export async function show(root) {
  document.title = 'Paste a chat - Arivu';
  const title = h('h1', { tabindex: '-1' }, 'Paste a chat');
  const body = h('div', {}, h('p', { class: 'loading', role: 'status' }, 'Loading…'));
  root.replaceChildren(h('div', { class: 'in' }, title,
    h('p', { class: 'd' }, 'Paste a chat from another AI here. Save it exactly as it is, or have short memories made from it.'),
    body));
  // app.js asks this before it leaves the page: true while text is not saved yet.
  const state = { pending: false };
  root.unsaved = () => state.pending;
  const organize = organizePart(state);
  body.replaceChildren(form(readDraft(), body, state, organize), organize.node);
  title.focus();
  return organize.stop;
}

function defaultTitle(when = new Date()) {
  const pad = n => String(n).padStart(2, '0');
  return `Pasted chat, ${when.getDate()} ${MONTHS[when.getMonth()]} ${when.getFullYear()}, ${pad(when.getHours())}:${pad(when.getMinutes())}`;
}

function readDraft() {
  try {
    const saved = JSON.parse(localStorage.getItem(DRAFT));
    if (saved && typeof saved.text === 'string') return saved;
  } catch {
    // Storage is off or the saved text is damaged. Start with an empty page.
  }
  return { title: defaultTitle(), text: '' };
}

function writeDraft(draft) {
  try {
    localStorage.setItem(DRAFT, JSON.stringify(draft));
  } catch {
    // Storage is full or off. The text is still on the page.
  }
}

function dropDraft() {
  try {
    localStorage.removeItem(DRAFT);
  } catch {
    // Nothing to remove.
  }
}

function form(draft, body, state, organize) {
  const titleBox = h('input', { id: 'chat-title', type: 'text', maxlength: '200', value: draft.title, 'aria-describedby': 'chat-title-hint' });
  const text = h('textarea', { id: 'chat-text', class: 'big', rows: '18', spellcheck: 'false', value: draft.text, 'aria-describedby': 'chat-count chat-limit' });
  const count = h('p', { id: 'chat-count', class: 'hint' });
  const tooBig = h('p', { id: 'chat-limit', class: 'err', role: 'alert' });
  const message = h('p', { class: 'err', role: 'alert' });
  const save = h('button', { class: 'btn', type: 'submit' }, 'Save as it is');

  function refresh() {
    const bytes = new TextEncoder().encode(text.value).length;
    count.textContent = `${text.value.length.toLocaleString('en')} characters. The limit is 1 MB.`;
    const over = bytes > LIMIT;
    tooBig.textContent = over ? 'This chat is too big. The limit is 1 MB. Save only part of it, or cut the older part.' : '';
    save.disabled = over;
    // Text already sent to "Make memories" is kept, so leaving needs no question.
    state.pending = text.value.length > 0 && text.value !== organize.sent();
    organize.textChanged();
    writeDraft({ title: titleBox.value, text: text.value });
  }

  async function saveChat(event) {
    event.preventDefault();
    if (!text.value) {
      message.textContent = 'Paste some text first.';
      text.focus();
      return;
    }
    const name = titleBox.value.trim() || defaultTitle();
    message.textContent = '';
    save.disabled = true;
    save.textContent = 'Saving…';
    save.setAttribute('aria-busy', 'true');
    try {
      const made = await post('/memories', { title: name, text: text.value });
      dropDraft();
      state.pending = false;
      done(made, name);
    } catch (err) {
      message.textContent = err.code === 'offline'
        ? 'You are offline. Your text is kept in this browser. Save again when Arivu can be reached.'
        : err.message;
      save.disabled = false;
      save.textContent = 'Save as it is';
      save.removeAttribute('aria-busy');
    }
  }

  function done(made, name) {
    const heading = h('h2', { id: 'done-title', tabindex: '-1' }, 'Saved');
    const request = `Tidy the chat I pasted into Arivu, titled "${name}".`;
    body.replaceChildren(h('section', { 'aria-labelledby': 'done-title' },
      heading,
      h('p', {}, `"${name}" is now in your memory.`),
      h('p', {}, h('a', { href: `#/memory/${made.id}` }, 'Open the memory')),
      h('h2', { class: 'sec' }, 'Tidy it with an AI'),
      h('p', {}, 'If you want the chat tidied, copy this and give it to an AI that is connected to Arivu:'),
      h('div', { class: 'code' },
        h('code', {}, request),
        h('button', { class: 'btn p', 'aria-label': 'Copy the request', onclick: () => copyText(request) }, 'Copy')),
      h('p', { class: 'hint' }, 'Your saved text does not change unless the AI saves a change to it.'),
      h('button', { class: 'btn', onclick: () => reset() }, 'Paste another chat')));
    heading.focus();
  }

  function reset() {
    const fresh = { title: defaultTitle(), text: '' };
    writeDraft(fresh);
    body.replaceChildren(form(fresh, body, state, organize), organize.node);
    body.querySelector('#chat-title').focus();
  }

  organize.use(() => ({ title: titleBox.value.trim() || defaultTitle(), text: text.value }), refresh, reset);
  text.addEventListener('input', refresh);
  titleBox.addEventListener('input', refresh);
  refresh();

  return h('form', { onsubmit: saveChat, novalidate: true },
    h('div', { class: 'field' },
      h('label', { for: 'chat-title' }, 'Title'),
      titleBox,
      h('p', { id: 'chat-title-hint', class: 'hint' }, 'You can change it. Leave it as it is to use the date and time.')),
    h('div', { class: 'field' },
      h('label', { for: 'chat-text' }, 'Chat text'),
      text, count, tooBig),
    message,
    h('div', { class: 'row-end' }, save, organize.button),
    organize.about);
}
