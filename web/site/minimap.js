// The small "Nearby" map of one memory and its direct links, and the drawing
// helpers it shares with the Map page (map.js). Apart, so that opening a memory
// does not load the whole map.
import { h } from './ui.js';

export const FONT = "'Schibsted Grotesk', system-ui, sans-serif";

const segments = new Intl.Segmenter();
/** A title cut to `most` letters as a reader counts them (Tamil included). */
export function short(title, most = 28) {
  let out = '';
  let n = 0;
  for (const { segment } of segments.segment(title)) {
    if (++n > most) return `${out.trimEnd()}…`;
    out += segment;
  }
  return out;
}

export function colours() {
  const css = getComputedStyle(document.documentElement);
  const value = name => css.getPropertyValue(name).trim();
  return { page: value('--page'), ink: value('--ink'), soft: value('--soft'), link: value('--link'), dot: value('--dot'), wire: value('--wire') };
}

/** Sizes the canvas for sharp drawing and returns its context in CSS pixels. */
export function prepare(canvas) {
  const ratio = window.devicePixelRatio || 1;
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
  }
  const ctx = canvas.getContext('2d');
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.clearRect(0, 0, width, height);
  return { ctx, width, height };
}

/** Calls `redraw` when the colours, the screen density or the font change. */
export function onLook(redraw) {
  const theme = new MutationObserver(redraw);
  theme.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class'] });
  const dark = matchMedia('(prefers-color-scheme: dark)');
  dark.addEventListener('change', redraw);
  document.fonts?.ready.then(redraw);
  return () => { theme.disconnect(); dark.removeEventListener('change', redraw); };
}

/** Rectangles already taken, in a grid, so that labels never overlap. */
export function taken() {
  const cells = new Map();
  const each = (r, run) => {
    for (let x = Math.floor(r[0] / 80); x <= Math.floor(r[2] / 80); x++) {
      for (let y = Math.floor(r[1] / 24); y <= Math.floor(r[3] / 24); y++) if (run(x * 4096 + y)) return true;
    }
    return false;
  };
  return {
    add: r => { each(r, k => { const list = cells.get(k); if (list) list.push(r); else cells.set(k, [r]); }); },
    free: r => !each(r, k => cells.get(k)?.some(o => r[0] < o[2] && r[2] > o[0] && r[1] < o[3] && r[3] > o[1])),
  };
}

/** Text with an outline in the page colour, so it reads over lines. */
export function label(ctx, text, x, y, fill, halo) {
  ctx.strokeStyle = halo;
  ctx.lineWidth = 4;
  ctx.lineJoin = 'round';
  ctx.strokeText(text, x, y);
  ctx.fillStyle = fill;
  ctx.fillText(text, x, y);
}

const MOST_NEAR = 10;

export function miniMap(element, memory) {
  const seen = new Set([memory.id]);
  const all = [...(memory.links?.out ?? []), ...(memory.links?.incoming ?? [])].filter(m => !seen.has(m.id) && seen.add(m.id));
  if (!all.length) {
    const none = h('p', { class: 'hint' }, 'No other memory is linked with this one.');
    element.append(none);
    return () => none.remove();
  }
  const others = all.slice(0, MOST_NEAR);
  const canvas = h('canvas', { class: 'mini', role: 'img',
    'aria-label': `${memory.title} is linked with ${all.map(m => m.title).slice(0, 20).join(', ')}${all.length > 20 ? ' and more' : ''}.` });
  const rest = all.length - others.length;
  const box = h('div', { class: 'mini-box' }, canvas, rest > 0 && h('p', { class: 'hint' }, `and ${rest} more`));
  element.append(box);
  let dots = [];

  function draw() {
    if (!canvas.clientWidth) return;
    const { ctx, width, height } = prepare(canvas);
    const c = colours();
    const cx = width / 2, cy = height / 2 - 8;
    const rx = Math.max(20, width / 2 - 56), ry = height / 2 - 34;
    const turn = others.length === 1 ? -Math.PI / 2 : others.length === 2 ? -Math.PI * .8 : -Math.PI / 2 + .35;
    dots = [{ m: memory, x: cx, y: cy, r: 6.5 }, ...others.map((m, i) => {
      const angle = turn + i / others.length * Math.PI * 2;
      return { m, x: cx + Math.cos(angle) * rx, y: cy + Math.sin(angle) * ry, r: 4.5 };
    })];
    ctx.strokeStyle = c.link;
    ctx.lineWidth = 1.2;
    ctx.beginPath();
    for (const d of dots.slice(1)) { ctx.moveTo(cx, cy); ctx.lineTo(d.x, d.y); }
    ctx.stroke();
    const busy = taken();
    for (const d of dots) {
      ctx.fillStyle = d === dots[0] ? c.link : c.dot;
      ctx.beginPath();
      ctx.arc(d.x, d.y, d.r, 0, 7);
      ctx.fill();
      busy.add([d.x - d.r, d.y - d.r, d.x + d.r, d.y + d.r]);
    }
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    dots.forEach((d, i) => {
      ctx.font = `${i ? '400 12px' : '600 13px'} ${FONT}`;
      // Cut until it fits: half the width, more for the memory itself.
      let most = 30;
      let text = short(d.m.title, most);
      while (most > 4 && ctx.measureText(text).width > Math.max(90, width * (i ? .46 : .8))) text = short(d.m.title, most -= 2);
      const half = ctx.measureText(text).width / 2;
      const x = Math.max(half + 2, Math.min(width - half - 2, d.x));
      // Away from the lines first: above for the dots above the middle.
      const below = d.y + d.r + 3, above = d.y - d.r - 18;
      for (const y of [...(i && d.y < cy ? [above, below] : [below, above]), below + 16]) {
        const spot = [x - half - 2, y, x + half + 2, y + 15];
        if (y < 0 || spot[3] > height || !busy.free(spot)) continue;
        busy.add(spot);
        label(ctx, text, x, y, c.ink, c.page);
        break;
      }
    });
  }

  const under = e => {
    const r = canvas.getBoundingClientRect();
    return dots.slice(1).find(d => Math.hypot(d.x - e.clientX + r.left, d.y - e.clientY + r.top) < 22);
  };
  canvas.addEventListener('pointermove', e => canvas.classList.toggle('over', !!under(e)));
  canvas.addEventListener('click', e => { const d = under(e); if (d) location.hash = `#/memory/${d.m.id}`; });

  const resize = new ResizeObserver(draw);
  resize.observe(canvas);
  const unwatch = onLook(draw);
  return () => { resize.disconnect(); unwatch(); box.remove(); };
}
