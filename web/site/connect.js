// The permission page: an app (Claude, ChatGPT) asks to use Arivu. Everything the
// app sent is untrusted, so it is only ever shown as text. See docs/WEB.md.
import { h, logo } from './ui.js';
import { guideTabs, guideFor } from './guide.js';

const main = document.getElementById('main');
const request = location.search.slice(1);

// An answer without an address means this page is older than the server.
function leave(url) {
  if (typeof url === 'string' && url) location.assign(url);
  else location.reload();
}

async function send(path, body) {
  let response;
  try {
    response = await fetch(`/api${path}`, {
      method: 'POST', credentials: 'same-origin', cache: 'no-store',
      headers: { 'X-Arivu': '1', 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    });
  } catch {
    throw { message: 'Cannot reach Arivu. Check your connection and try again.' };
  }
  const answer = await response.json().catch(() => null);
  if (response.ok && answer) return answer;
  throw {
    code: answer?.error?.code,
    message: answer?.error?.message || 'Something went wrong. Try again.',
    seconds: answer?.seconds,
    back: answer?.back,
  };
}

function failed(error) {
  main.replaceChildren(h('div', { class: 'page' }, h('div', { class: 'notice' },
    h('h1', { tabindex: '-1' }, 'This app cannot be connected'),
    h('p', {}, error.message),
    error.back && h('div', { class: 'acts' }, h('button', { class: 'btn', onclick: () => location.assign(error.back) }, 'Go back to the app')))));
  main.querySelector('h1').focus();
}

function choice(value, label, checked) {
  return h('label', { class: 'opt' }, h('input', { type: 'radio', name: 'access', value, checked }), h('span', {}, label));
}

// Allowed, but nothing is given to the app yet: first the owner reads how to set
// it up. The code is made when Continue is pressed.
function guide(app, ticket) {
  const go = h('button', { class: 'btn p', type: 'button' }, `Continue to ${app.app}`);
  const cancel = h('button', { class: 'btn', type: 'button' }, 'Cancel');
  const said = h('p', { class: 'err', role: 'alert' });

  async function answer(extra) {
    go.disabled = cancel.disabled = true;
    said.textContent = '';
    try {
      const done = await send('/login/continue', { request, ticket, ...extra });
      leave(done.redirect);
    } catch (error) {
      if (error.code === 'bad_app') return failed(error);
      if (error.code === 'expired') {
        // Cancelling needs no ticket.
        if (extra.cancel) return send('/login/connect', { request, deny: true }).then(d => leave(d.redirect), failed);
        return form(app, error.message);
      }
      go.disabled = cancel.disabled = false;
      said.textContent = error.message;
    }
  }
  go.addEventListener('click', () => answer({}));
  cancel.addEventListener('click', () => answer({ cancel: true }));

  const url = `${location.origin}/mcp`;
  main.replaceChildren(h('div', { class: 'page' }, h('div', { class: 'in' },
    h('h1', { tabindex: '-1' }, 'Before you go back'),
    h('p', { class: 'd' }, 'Give your app the instruction prompt, so that it reads and saves memories by itself. Copy it now, then press Continue. ',
      'The app gets access only when you press Continue. This page waits for 10 minutes.'),
    guideTabs({ selected: guideFor(app.host), level: 2, values: () => ({ url, key: 'YOUR_KEY' }) }),
    h('div', { class: 'go-bar' }, said, h('div', { class: 'acts' }, cancel, go)))));
  document.title = 'Set up your app - Arivu';
  main.querySelector('h1').focus();
}

function form(app, message = '') {
  const password = h('input', { type: 'password', id: 'password', autocomplete: 'current-password', required: true, 'aria-describedby': 'said' });
  const allow = h('button', { class: 'btn p', type: 'submit' }, 'Allow');
  const deny = h('button', { class: 'btn', type: 'button' }, 'Do not allow');
  const said = h('p', { class: 'err', id: 'said', role: 'alert' }, message);
  const access = h('fieldset', { class: 'choice' },
    h('legend', {}, 'What may it do?'),
    app.may_write ? choice('write', 'Read and change your memories', false) : null,
    choice('read', 'Read your memories only', true));

  function busy(on) {
    allow.disabled = on;
    deny.disabled = on;
  }

  async function answer(body) {
    busy(true);
    said.textContent = '';
    try {
      const done = await send('/login/connect', { request, ...body });
      if (done.ticket) return guide(app, done.ticket);
      leave(done.redirect);
    } catch (error) {
      busy(false);
      if (error.code === 'bad_app') return failed(error);
      said.textContent = error.code === 'wrong_password' ? 'That password is not right. Try again.' : error.message;
      password.select();
    }
  }

  deny.addEventListener('click', () => answer({ deny: true }));
  const submit = event => {
    event.preventDefault();
    if (allow.disabled) return;
    if (!password.value) { said.textContent = 'Type your Arivu password to allow this app.'; password.focus(); return; }
    answer({ password: password.value, access: access.querySelector('input:checked').value });
  };

  let warning = null;
  if (app.local) warning = 'This app is a program on the device you are using now. Any program there can ask under any name.';
  else if (!app.known) warning = 'Arivu does not know this address. An app can call itself any name.';

  document.title = 'Connect an app - Arivu';
  main.replaceChildren(h('div', { class: 'page' }, h('form', { class: 'notice', onsubmit: submit, novalidate: true },
    logo(),
    h('h1', { tabindex: '-1' }, 'Let an app use your memories?'),
    h('p', {}, 'An app that calls itself ', h('b', {}, app.app), ' is asking. After you answer, your browser goes to ', h('b', {}, app.host), '.'),
    warning && h('p', { class: 'err' }, warning),
    h('p', {}, 'Allow it only if you started this yourself just now.'),
    h('p', {}, 'Reading means searching and reading every memory. Changing also means adding, editing, joining and moving to Trash. You can undo changes, and turn the app off under Connected AIs.'),
    access,
    h('label', { class: 'field', for: 'password' }, 'Your Arivu password', password),
    said,
    h('div', { class: 'acts' }, deny, allow))));
  main.querySelector('h1').focus();
}

document.title = 'Connect an app - Arivu';
send('/oauth/ask', { request }).then(form, failed);
