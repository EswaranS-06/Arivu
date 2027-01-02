// Helpers for every page. Elements are built one by one, never from HTML text,
// because memory text and names are untrusted.

const SVG = 'http://www.w3.org/2000/svg';

/** h('button', {class: 'btn', onclick: save}, 'Save'). Null children are skipped. */
export function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [name, value] of Object.entries(attrs)) {
    if (value === null || value === undefined || value === false) continue;
    if (name.startsWith('on')) el.addEventListener(name.slice(2), value);
    else if (name === 'value') el.value = value;
    else el.setAttribute(name, value === true ? '' : value);
  }
  el.append(...children.flat(Infinity).filter(c => c !== null && c !== undefined && c !== false));
  return el;
}

/** The Arivu logo, from icons.svg. Its colours come from .logo in style.css. */
export function logo() {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('class', 'logo');
  svg.setAttribute('role', 'img');
  svg.setAttribute('aria-label', 'Arivu');
  const use = document.createElementNS(SVG, 'use');
  use.setAttribute('href', '/icons.svg#logo');
  svg.append(use);
  return svg;
}

/** An icon from icons.svg. Decorative: the button around it needs its own words. */
export function icon(name) {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('class', 'i');
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(SVG, 'use');
  use.setAttribute('href', `/icons.svg#${name}`);
  svg.append(use);
  return svg;
}

const STEPS = [[60, 'second', 1], [3600, 'minute', 60], [86400, 'hour', 3600], [604800, 'day', 86400],
  [2629800, 'week', 604800], [31557600, 'month', 2629800], [Infinity, 'year', 31557600]];
const ago = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });

/** "2 minutes ago", with the full date as a tooltip. `seconds` is since 1970. */
export function time(seconds) {
  const gone = Math.max(0, Date.now() / 1000 - seconds);
  const [, unit, size] = STEPS.find(([limit]) => gone < limit);
  const words = gone < 45 ? 'just now' : ago.format(-Math.round(gone / size), unit);
  const date = new Date(seconds * 1000);
  return h('time', { datetime: date.toISOString(), title: date.toLocaleString('en', { dateStyle: 'full', timeStyle: 'short' }) }, words);
}

/** A short message at the bottom. `action` is {label, run}. Screen readers hear it. */
export function toast(message, action) {
  const place = document.getElementById('toast');
  const close = () => place.replaceChildren();
  place.replaceChildren(h('div', { class: 'toast' }, h('span', {}, message),
    action && h('button', { class: 'a', onclick: () => { close(); action.run(); } }, action.label)));
  clearTimeout(toast.timer);
  toast.timer = setTimeout(close, action ? 10000 : 5000);
}

/** Asks before something that cannot be taken back. Resolves to true or false. */
export function confirmBox({ title, text, yes, danger = true }) {
  return new Promise(done => {
    const box = h('dialog', { class: 'box', 'aria-labelledby': 'box-title' },
      h('h2', { id: 'box-title' }, title), h('p', {}, text),
      h('div', { class: 'acts' },
        h('button', { class: 'btn', onclick: () => box.close('no') }, 'Cancel'),
        h('button', { class: danger ? 'btn danger' : 'btn p', onclick: () => box.close('yes') }, yes)));
    box.addEventListener('close', () => { box.remove(); done(box.returnValue === 'yes'); });
    document.body.append(box);
    box.showModal();
  });
}

export async function copyText(text, said = 'Copied') {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // Browsers allow the clipboard only on https or localhost. Arivu may be on plain http.
    const area = h('textarea', { class: 'off-screen', readonly: true, 'aria-hidden': 'true' });
    area.value = text;
    (document.querySelector('dialog[open]') || document.body).append(area);
    area.select();
    const ok = document.execCommand('copy');
    area.remove();
    if (!ok) { toast('Could not copy. Select the text and copy it by hand.'); return false; }
  }
  toast(said);
  return true;
}

/** A failed or empty screen: what happened, and one thing to do about it. */
export function notice(title, text, action) {
  return h('div', { class: 'notice' }, h('h2', {}, title), text && h('p', {}, text),
    action && h('button', { class: 'btn', onclick: action.run }, action.label));
}

/** Asks for one line of text. Resolves to the text, or null if the owner cancels. */
export function askBox({ title, text, label, value = '', yes }) {
  return new Promise(done => {
    const input = h('input', { type: 'text', value, required: true });
    const box = h('dialog', { class: 'box', 'aria-labelledby': 'box-title' });
    box.append(h('form', { onsubmit: event => { event.preventDefault(); if (input.value.trim()) box.close('yes'); } },
      h('h2', { id: 'box-title' }, title), h('p', {}, text),
      h('label', { class: 'field' }, label, input),
      h('div', { class: 'acts' },
        h('button', { type: 'button', class: 'btn', onclick: () => box.close('no') }, 'Cancel'),
        h('button', { class: 'btn p' }, yes))));
    box.addEventListener('close', () => { box.remove(); done(box.returnValue === 'yes' ? input.value.trim() : null); });
    document.body.append(box);
    box.showModal();
    input.select();
  });
}

/** Tells app.js to reload the side bar. `gone` is the id of a memory that left the list. */
export function changed(gone) {
  window.dispatchEvent(new CustomEvent('memories-changed', { detail: { gone } }));
}

/** A "Show more" button that also works by itself when it scrolls into view. */
export function moreButton(scroller, load) {
  let busy = false;
  const button = h('button', { class: 'btn more', onclick: () => run() }, 'Show more');
  const run = async () => {
    if (busy) return;
    busy = true;
    try { await load(); button.textContent = 'Show more'; }
    catch (error) { button.textContent = 'Try again'; watch.unobserve(button); toast(error.message); busy = false; return; }
    busy = false;
    // Still in view after loading: look again.
    if (button.isConnected && !button.hidden) { watch.unobserve(button); watch.observe(button); }
  };
  const watch = new IntersectionObserver(seen => { if (seen.some(s => s.isIntersecting)) run(); }, { root: scroller, rootMargin: '200px' });
  watch.observe(button);
  return button;
}

/** Brings a memory back from Trash, asking for another title if its own is taken. Null if cancelled. */
export async function bringBack(post, id, title) {
  let body = {};
  for (;;) {
    try { return await post(`/memories/${id}/restore`, body); }
    catch (error) {
      if (!['title_taken', 'title_bad_char', 'title_empty'].includes(error.code)) throw error;
      const other = await askBox({ title: 'Choose another title', text: error.message, label: 'Title', value: body.title ?? `${title} 2`, yes: 'Bring back' });
      if (other === null) return null;
      body = { title: other };
    }
  }
}
