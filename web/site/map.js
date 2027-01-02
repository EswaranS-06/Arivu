// The Map page, drawn on canvas.
import { get } from './api.js';
import { h, notice, toast } from './ui.js';
import { FONT, short, colours, prepare, onLook, taken, label } from './minimap.js';

export { miniMap } from './minimap.js';

const LARGE = 500;         // Above this the map starts from one memory.
const MORE = 300;          // How many "Show more" adds.
const KEEP = 'arivu-map-suggested';
const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
const radius = degree => Math.min(15, 3.5 + Math.sqrt(degree) * 1.7);
const count = (n, one, many = `${one}s`) => `${n.toLocaleString('en')} ${n === 1 ? one : many}`;

// ---- Layout -----------------------------------------------------------------

/**
 * A force layout: linked memories pull together, all memories push apart
 * (through a quadtree, so 3,000 stay quick) and a weak pull keeps the centre.
 */
export function layout(n, edges, x, y, tall = false) {
  // A stronger pull one way keeps the picture the shape of the screen.
  const pullX = tall ? .045 : .025;
  const pullY = tall ? .022 : .04;
  const vx = new Float64Array(n);
  const vy = new Float64Array(n);
  const degree = new Float64Array(n);
  for (const [a, b] of edges) { degree[a]++; degree[b]++; }
  let cap = 0;
  let child, mass, sx, sy, body;
  let used = 0;
  const grow = size => {
    const next = (Type, old, per) => { const a = new Type(size * per); if (old) a.set(old); return a; };
    child = next(Int32Array, child, 4);
    mass = next(Float64Array, mass, 1);
    sx = next(Float64Array, sx, 1);
    sy = next(Float64Array, sy, 1);
    body = next(Int32Array, body, 1);
    cap = size;
  };
  const cell = () => {
    if (used === cap) grow(cap * 2);
    child.fill(0, used * 4, used * 4 + 4);
    mass[used] = sx[used] = sy[used] = 0;
    body[used] = -1;
    return used++;
  };
  grow(Math.max(64, n * 3));

  function insert(i, cx, cy, half) {
    let c = 0;
    for (let depth = 0; ; depth++) {
      const empty = mass[c] === 0;
      mass[c]++; sx[c] += x[i]; sy[c] += y[i];
      if (empty) { body[c] = i; return; }
      if (depth > 18) return;
      // A cell with one memory is split, and that memory moved down.
      const old = body[c];
      if (old >= 0) {
        body[c] = -1;
        const q = (x[old] > cx ? 1 : 0) + (y[old] > cy ? 2 : 0);
        const next = cell();
        child[c * 4 + q] = next;
        mass[next] = 1; sx[next] = x[old]; sy[next] = y[old]; body[next] = old;
      }
      half /= 2;
      const right = x[i] > cx;
      const down = y[i] > cy;
      cx += right ? half : -half;
      cy += down ? half : -half;
      const q = (right ? 1 : 0) + (down ? 2 : 0);
      if (!child[c * 4 + q]) { const next = cell(); child[c * 4 + q] = next; }
      c = child[c * 4 + q];
    }
  }

  const stack = new Int32Array(128);
  const widths = new Float64Array(128);

  /** One step. `heat` goes from 1 down to 0. */
  return function step(heat) {
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (let i = 0; i < n; i++) {
      if (x[i] < minX) minX = x[i];
      if (x[i] > maxX) maxX = x[i];
      if (y[i] < minY) minY = y[i];
      if (y[i] > maxY) maxY = y[i];
    }
    const size = Math.max(maxX - minX, maxY - minY, 1);
    used = 0;
    cell();
    for (let i = 0; i < n; i++) insert(i, minX + size / 2, minY + size / 2, size / 2);

    for (let i = 0; i < n; i++) {
      let top = 0;
      stack[0] = 0;
      widths[0] = size;
      while (top >= 0) {
        const c = stack[top];
        const width = widths[top--];
        if (body[c] === i && mass[c] === 1) continue;
        const dx = x[i] - sx[c] / mass[c];
        const dy = y[i] - sy[c] / mass[c];
        let d2 = dx * dx + dy * dy;
        if (body[c] < 0 && width * width > d2 * .8 && (child[c * 4] || child[c * 4 + 1] || child[c * 4 + 2] || child[c * 4 + 3])) {
          for (let q = 0; q < 4; q++) {
            if (child[c * 4 + q]) { stack[++top] = child[c * 4 + q]; widths[top] = width / 2; }
          }
        } else if (d2 < 160000) {
          if (d2 < 100) d2 = 100;
          const push = 900 * mass[c] * heat / d2;
          vx[i] += (dx || (i % 7) - 3) * push;
          vy[i] += (dy || (i % 5) - 2) * push;
        }
      }
    }
    for (const [a, b] of edges) {
      const dx = x[b] + vx[b] - x[a] - vx[a];
      const dy = y[b] + vy[b] - y[a] - vy[a];
      const d = Math.hypot(dx, dy) || 1;
      const pull = (d - 70) / d * heat * .7 / Math.min(degree[a], degree[b]);
      const share = degree[a] / (degree[a] + degree[b]);
      vx[b] -= dx * pull * share; vy[b] -= dy * pull * share;
      vx[a] += dx * pull * (1 - share); vy[a] += dy * pull * (1 - share);
    }
    for (let i = 0; i < n; i++) {
      vx[i] -= x[i] * pullX * heat;
      vy[i] -= y[i] * pullY * heat;
      vx[i] *= .6;
      vy[i] *= .6;
      x[i] += Math.max(-40, Math.min(40, vx[i]));
      y[i] += Math.max(-40, Math.min(40, vy[i]));
    }
  };
}

// ---- The Map page -------------------------------------------------------------

export async function show(root, params = {}) {
  document.title = 'Map - Arivu';
  root.classList.add('mp');
  const heading = h('h1', {}, 'Map');
  root.append(h('div', { class: 'bar' }, heading));
  let data;
  let suggest = false;             // Draw suggested links too.
  try { suggest = localStorage.getItem(KEEP) === '1'; } catch { /* Storage is turned off. */ }
  try {
    data = await get(suggest ? '/graph?suggested=1' : '/graph');
  } catch (error) {
    if (error.code === 'signed_out') return;
    root.append(notice('The map did not load', error.message, { label: 'Try again', run: () => { root.replaceChildren(); show(root, params); } }));
    return;
  }
  if (!data.nodes.length) {
    root.append(notice('Nothing to map yet', 'Write a memory, or connect an AI. Memories that link to each other with [[Title]] appear here joined by lines.',
      { label: 'New memory', run: () => { location.hash = '#/new'; } }));
    return;
  }

  /* The whole graph */
  const nodes = data.nodes;
  const index = new Map(nodes.map((node, i) => [node.id, i]));
  const near = nodes.map(() => new Set());
  for (const [from, to] of data.edges) {
    const a = index.get(from);
    const b = index.get(to);
    if (a === undefined || b === undefined || a === b) continue;
    near[a].add(b);
    near[b].add(a);
  }
  // Suggestions are kept apart: they are not links and are not counted as links.
  const hints = nodes.map(() => new Set());
  let fetched = false;
  function readHints(pairs) {
    fetched = true;
    for (const [from, to] of pairs ?? []) {
      const a = index.get(from);
      const b = index.get(to);
      if (a === undefined || b === undefined || a === b || near[a].has(b)) continue;
      hints[a].add(b);
      hints[b].add(a);
    }
  }
  if (suggest) readHints(data.suggested);
  const hinted = g => suggest && hints[g].size > 0;
  const visible = g => singles || near[g].size > 0 || hinted(g);
  const suggestions = () => hints.reduce((sum, s) => sum + s.size, 0) / 2;
  const total = { links: near.reduce((sum, s) => sum + s.size, 0) / 2, single: near.filter(s => !s.size).length };
  const newestFirst = nodes.map((_, i) => i).sort((a, b) => nodes[b].id - nodes[a].id);

  /* What is on screen */
  let singles = !total.links;      // With no links at all, singles are the map.
  let start = newestFirst.find(i => near[i].size) ?? newestFirst[0];
  let limit = 0;                   // 0: the start and its neighbours.
  let shown = [];                  // Indexes into `nodes`.
  let local = new Map();           // Index in `nodes` to index in `shown`.
  let edges = [];                  // Pairs of indexes in `shown`.
  let dashed = [];                 // Suggested pairs of indexes in `shown`.
  let linked = [];                 // For each shown memory, its shown neighbours.
  let order = [];                  // Shown memories, most linked first.
  let x = new Float64Array(0);
  let y = new Float64Array(0);
  const places = new Map();        // Where each memory was, to keep the picture.
  let step = null;
  let heat = 0;
  let focus = -1;                  // Index in `nodes`.
  let hover = -1;                  // Index in `shown`.
  let view = { s: 1, x: 0, y: 0 };
  let touched = false;             // The owner moved the view: stop fitting it.
  let follow = -1;                 // Index in `nodes` to keep in the middle.
  let frame = 0;
  let listing = false;

  /** Memories in the order "Show more" brings them: outwards from the start. */
  function spread(candidates) {
    const out = [];
    const seen = new Set();
    let first = 0;                 // Size of the start and its neighbours.
    for (const seed of [start, ...newestFirst]) {
      if (seen.has(seed) || (!near[seed].size && seed !== start)) continue;
      let head = out.length;
      seen.add(seed);
      out.push(seed);
      while (head < out.length) {
        for (const next of near[out[head]]) {
          if (!seen.has(next)) { seen.add(next); out.push(next); }
        }
        if (!first) first = out.length;
        head++;
      }
    }
    for (const i of candidates) if (!seen.has(i)) out.push(i);
    return { out, first: first || 1 };
  }

  function choose() {
    const candidates = newestFirst.filter(i => visible(i) || i === start);
    if (candidates.length <= LARGE || limit === Infinity) shown = candidates;
    else {
      const { out, first } = spread(candidates);
      if (!limit) limit = Math.max(30, Math.min(first, LARGE));
      shown = out.slice(0, limit);
    }
    local = new Map(shown.map((g, i) => [g, i]));
    edges = [];
    linked = shown.map(() => []);
    shown.forEach((g, i) => {
      for (const other of near[g]) {
        const k = local.get(other);
        if (k === undefined) continue;
        linked[i].push(k);
        if (k > i) edges.push([i, k]);
      }
    });
    dashed = [];
    if (suggest) shown.forEach((g, i) => {
      for (const other of hints[g]) {
        const k = local.get(other);
        if (k > i) dashed.push([i, k]);
      }
    });
    order = shown.map((_, i) => i).sort((a, b) => linked[b].length - linked[a].length);
    x = new Float64Array(shown.length);
    y = new Float64Array(shown.length);
    let fresh = 0;
    shown.forEach((g, i) => {
      let at = places.get(g);
      if (!at) {
        fresh++;
        // Beside a neighbour that has a place, else on a spiral.
        const by = [...near[g]].map(o => places.get(o)).find(Boolean);
        const angle = i * 2.399963;
        const far = by ? 30 : 22 * Math.sqrt(i + 1);
        at = [(by ? by[0] : 0) + Math.cos(angle) * far, (by ? by[1] : 0) + Math.sin(angle) * far];
        places.set(g, at);
      }
      [x[i], y[i]] = at;
    });
    hover = -1;
    // A memory with no links of its own is drawn near what it might belong with.
    const pulls = edges.concat(dashed.filter(([a, b]) => !linked[a].length || !linked[b].length));
    const move = layout(shown.length, pulls, x, y, canvas.clientHeight > canvas.clientWidth);
    step = warmth => {
      move(warmth);
      // Keep the memory being looked for in the middle while the layout moves.
      const i = local.get(follow);
      if (i !== undefined) { view.x = canvas.clientWidth / 2 - x[i] * view.s; view.y = canvas.clientHeight / 2 - y[i] * view.s; }
    };
    heat = fresh ? 1 : .3;
    update();
    run();
  }

  /* Drawing */
  const canvas = h('canvas', { class: 'mp-canvas', tabindex: '0', role: 'img' });
  const working = h('p', { class: 'mp-working', role: 'status' });
  const limits = h('div', { class: 'mp-limits' });
  const stage = h('div', { class: 'mp-stage' }, canvas, working, limits);
  const widths = new Map();
  const names = new Map();       // Cut titles: cutting is too slow to repeat.
  const name = (g, most) => {
    const key = g * 2 + (most > 28);
    let text = names.get(key);
    if (text === undefined) names.set(key, text = short(nodes[g].title, most));
    return text;
  };

  function width(ctx, text, font) {
    const key = font + text;
    let w = widths.get(key);
    if (w === undefined) { ctx.font = font; widths.set(key, w = ctx.measureText(text).width); }
    return w;
  }

  const screenRadius = i => radius(near[shown[i]].size) * Math.max(.4, Math.min(view.s, 1.5));

  function fit() {
    if (!shown.length || !canvas.clientWidth) return;
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (let i = 0; i < shown.length; i++) {
      minX = Math.min(minX, x[i]); maxX = Math.max(maxX, x[i]);
      minY = Math.min(minY, y[i]); maxY = Math.max(maxY, y[i]);
    }
    const w = canvas.clientWidth;
    const h2 = canvas.clientHeight;
    const s = Math.min(1.3, (w - Math.min(140, w * .12)) / Math.max(1, maxX - minX), (h2 - 90) / Math.max(1, maxY - minY));
    view = { s, x: w / 2 - (minX + maxX) / 2 * s, y: h2 / 2 - (minY + maxY) / 2 * s - 8 };
  }

  function draw() {
    if (!touched) fit();
    const { ctx, width: w, height } = prepare(canvas);
    const c = colours();
    const px = i => x[i] * view.s + view.x;
    const py = i => y[i] * view.s + view.y;
    const centre = local.get(focus) ?? -1;
    const lead = hover >= 0 ? hover : centre;
    const close = new Set(lead >= 0 ? linked[lead] : []);

    // Above 1px, thousands of lines are many times slower to draw.
    ctx.lineWidth = edges.length > 2000 ? 1 : 1.2;
    const strokeEdges = (colour, want) => {
      ctx.strokeStyle = colour;
      ctx.beginPath();
      // Stroked in batches: one path with thousands of lines is far slower.
      let held = 0;
      for (const [a, b] of edges) {
        if ((a === lead || b === lead) !== want) continue;
        const ax = px(a), ay = py(a), bx = px(b), by = py(b);
        if ((ax < 0 && bx < 0) || (ax > w && bx > w) || (ay < 0 && by < 0) || (ay > height && by > height)) continue;
        ctx.moveTo(ax, ay);
        ctx.lineTo(bx, by);
        if (++held === 64) { ctx.stroke(); ctx.beginPath(); held = 0; }
      }
      ctx.stroke();
    };
    // Suggested links: dashed, under the real ones.
    ctx.setLineDash([4, 4]);
    for (const [a, b] of dashed) {
      const strong = a === lead || b === lead;
      ctx.globalAlpha = hover >= 0 && !strong ? .45 : 1;
      ctx.strokeStyle = strong ? c.link : c.dot;
      ctx.beginPath();
      ctx.moveTo(px(a), py(a));
      ctx.lineTo(px(b), py(b));
      ctx.stroke();
    }
    ctx.setLineDash([]);

    ctx.globalAlpha = hover >= 0 ? .45 : 1;
    strokeEdges(c.wire, false);
    ctx.globalAlpha = 1;
    strokeEdges(c.link, true);

    const onScreen = [];
    for (const i of order) {
      const a = px(i), b = py(i);
      if (a > -150 && a < w + 150 && b > -30 && b < height + 30) onScreen.push(i);
    }
    const dots = (colour, alpha, want) => {
      ctx.globalAlpha = alpha;
      ctx.fillStyle = colour;
      ctx.beginPath();
      for (const i of onScreen) {
        if (!want(i)) continue;
        const r = screenRadius(i);
        ctx.moveTo(px(i) + r, py(i));
        ctx.arc(px(i), py(i), r, 0, 7);
      }
      ctx.fill();
      ctx.globalAlpha = 1;
    };
    dots(c.dot, hover >= 0 ? .45 : 1, i => i !== centre && i !== hover && !close.has(i));
    dots(c.dot, 1, i => i !== centre && (i === hover || close.has(i)));
    dots(c.link, 1, i => i === centre);

    // A large map is named once it has nearly settled: text is the slow part.
    if (heat > .1 && shown.length > 1000 && hover < 0) return;

    // Labels: the memory in hand first, then its neighbours, then by links.
    const busy = taken();
    const dotted = taken();
    if (onScreen.length <= 700) {
      for (const i of onScreen) {
        const r = screenRadius(i);
        dotted.add([px(i) - r, py(i) - r, px(i) + r, py(i) + r]);
      }
    }
    const first = [lead, centre, ...close].filter(i => i >= 0);
    const done = new Set();
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    let placed = 0;
    for (const i of [...first, ...onScreen]) {
      if (placed > 250) break;
      if (done.has(i)) continue;
      done.add(i);
      const strong = i === lead || i === centre;
      const important = strong || close.has(i);
      // Zoomed far out, only a few and then only well linked memories are named.
      if (!important && placed >= 8 && view.s < .7 && linked[i].length * view.s < 2) continue;
      const font = `${strong ? '600 13px' : '400 12px'} ${FONT}`;
      const r = screenRadius(i);
      // A dot outside the canvas gets no name; one near a side has it moved in.
      if (!strong && (px(i) < 0 || px(i) > w)) continue;
      let text = name(shown[i], strong ? 48 : 28);
      let half = width(ctx, text, font) / 2;
      for (let most = 24; half * 2 > w - 12 && most > 4; most -= 4) {
        text = short(nodes[shown[i]].title, most);
        half = width(ctx, text, font) / 2;
      }
      const a = Math.max(half + 6, Math.min(w - half - 6, px(i)));
      // Labels never overlap. The few best linked may cover a dot.
      const clear = box => busy.free(box) && (placed < 8 || dotted.free(box));
      let b = py(i) + r + 3;
      let box = [a - half - 3, b, a + half + 3, b + 16];
      if (!clear(box)) {
        b = py(i) - r - 19;
        box = [box[0], b, box[2], b + 16];
        if (!clear(box) && i !== lead) continue;
      }
      busy.add(box);
      placed++;
      ctx.font = font;
      ctx.globalAlpha = hover >= 0 && !important ? .45 : 1;
      label(ctx, text, a, b + 1, important ? c.ink : c.soft, c.page);
      ctx.globalAlpha = 1;
    }
  }

  /* The loop runs only while something moves or changed. */
  function tick() {
    frame = 0;
    if (!root.isConnected || listing) return;
    const quiet = still();
    if (heat > 0) {
      const until = performance.now() + (quiet ? 40 : 10);
      do {
        step(heat);
        // Large maps cool faster: each step costs more, and they need no polish.
        heat *= shown.length > 1500 ? .965 : .978;
        if (heat < .02) heat = 0;
      } while (heat > 0 && performance.now() < until);
      shown.forEach((g, i) => { const at = places.get(g); at[0] = x[i]; at[1] = y[i]; });
    }
    working.textContent = heat > 0 && quiet ? 'Laying out the map…' : '';
    if (!(heat > 0 && quiet)) draw();
    if (heat > 0) run();
  }
  function run() { frame ||= requestAnimationFrame(tick); }

  /* Moving around */
  function zoom(factor, cx = canvas.clientWidth / 2, cy = canvas.clientHeight / 2) {
    const s = Math.max(.05, Math.min(4, view.s * factor));
    view = { s, x: cx - (cx - view.x) * s / view.s, y: cy - (cy - view.y) * s / view.s };
    touched = true;
    run();
  }
  function pan(dx, dy) { view.x += dx; view.y += dy; touched = true; run(); }
  const at = e => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  function hit([cx, cy], slack) {
    let best = -1;
    let bestDistance = Infinity;
    for (let i = 0; i < shown.length; i++) {
      const d = Math.hypot(x[i] * view.s + view.x - cx, y[i] * view.s + view.y - cy);
      if (d < screenRadius(i) + slack && d < bestDistance) { best = i; bestDistance = d; }
    }
    return best;
  }

  const pointers = new Map();
  let moved = 0;
  canvas.addEventListener('pointerdown', e => {
    if (e.button > 0) return;
    canvas.setPointerCapture(e.pointerId);
    if (!pointers.size) moved = 0;
    pointers.set(e.pointerId, at(e));
    if (pointers.size > 1) moved = 100;
  });
  canvas.addEventListener('pointermove', e => {
    const now = at(e);
    const old = pointers.get(e.pointerId);
    if (!old) {
      const next = hit(now, 6);
      if (next !== hover) { hover = next; canvas.classList.toggle('over', next >= 0); run(); }
      return;
    }
    const other = [...pointers].find(([id]) => id !== e.pointerId)?.[1];
    pointers.set(e.pointerId, now);
    moved += Math.hypot(now[0] - old[0], now[1] - old[1]);
    if (other) {
      // Two fingers: zoom about their middle and follow it.
      const before = Math.hypot(old[0] - other[0], old[1] - other[1]);
      const after = Math.hypot(now[0] - other[0], now[1] - other[1]);
      pan((now[0] - old[0]) / 2, (now[1] - old[1]) / 2);
      if (before > 0) zoom(after / before, (now[0] + other[0]) / 2, (now[1] + other[1]) / 2);
    } else if (moved > 5) {
      canvas.classList.add('drag');
      pan(now[0] - old[0], now[1] - old[1]);
    }
  });
  const release = e => {
    const had = pointers.delete(e.pointerId);
    canvas.classList.remove('drag');
    if (!had || e.type !== 'pointerup' || pointers.size || moved > 5) return;
    const i = hit(at(e), e.pointerType === 'touch' ? 16 : 6);
    if (i >= 0) location.hash = `#/memory/${nodes[shown[i]].id}`;
  };
  canvas.addEventListener('pointerup', release);
  canvas.addEventListener('pointercancel', release);
  canvas.addEventListener('pointerleave', () => { if (hover >= 0) { hover = -1; run(); } });
  canvas.addEventListener('wheel', e => {
    e.preventDefault();
    const unit = e.deltaMode === 1 ? 16 : 1;
    zoom(Math.exp(-e.deltaY * unit * (e.ctrlKey ? .01 : .0015)), ...at(e));
  }, { passive: false });
  canvas.addEventListener('keydown', e => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const act = {
      ArrowLeft: () => pan(60, 0), ArrowRight: () => pan(-60, 0), ArrowUp: () => pan(0, 60), ArrowDown: () => pan(0, -60),
      '+': () => zoom(1.25), '=': () => zoom(1.25), '-': () => zoom(.8), 0: () => { touched = false; run(); },
    }[e.key];
    if (act) { e.preventDefault(); act(); }
  });

  /* Finding a memory */
  const titles = h('datalist', { id: 'mp-titles' }, newestFirst.map(i => h('option', { value: nodes[i].title })));
  const search = h('input', { type: 'search', class: 'mp-search', list: 'mp-titles', placeholder: 'Find on the map', 'aria-label': 'Find a memory on the map', autocomplete: 'off' });
  const found = h('p', { class: 'off-screen', role: 'status' });

  function focusOn(g) {
    focus = g;
    if (!visible(g)) { singles = true; singlesButton.setAttribute('aria-pressed', 'true'); }
    if (!local.has(g)) {
      // Not among those shown: start again from it.
      start = g;
      limit = 0;
      choose();
      const i = local.get(g);
      if (i === undefined) { limit = Infinity; choose(); }
    }
    const i = local.get(g);
    const s = Math.max(1, view.s);
    view = { s, x: canvas.clientWidth / 2 - x[i] * s, y: canvas.clientHeight / 2 - y[i] * s };
    // While the layout still moves, the memory in hand stays in the middle.
    touched = true;
    follow = heat > 0 ? g : -1;
    found.textContent = `${nodes[g].title}: ${count(near[g].size, 'link')}.`;
    run();
  }

  function seek() {
    const want = search.value.trim().toLowerCase();
    if (!want) { focus = -1; found.textContent = ''; return listing ? drawList() : run(); }
    if (listing) return drawList();
    const lower = newestFirst.map(i => [i, nodes[i].title.toLowerCase()]);
    const best = lower.find(([, t]) => t === want) ?? lower.find(([, t]) => t.startsWith(want)) ?? lower.find(([, t]) => t.includes(want));
    if (best) focusOn(best[0]);
    else found.textContent = 'No memory has this in its title.';
  }
  search.addEventListener('change', seek);
  search.addEventListener('keydown', e => { if (e.key === 'Enter' && !e.isComposing) seek(); });
  search.addEventListener('input', () => { if (listing) drawList(); });

  /* The same as a list */
  const listBox = h('div', { class: 'mp-list', hidden: true });
  let most = 100;

  function row(g) {
    const others = [...near[g]];
    const link = o => h('a', { href: `#/memory/${nodes[o].id}` }, nodes[o].title);
    const inner = h('ul', {});
    const maybe = suggest ? [...hints[g]] : [];
    const details = others.length && h('details', {}, h('summary', { 'aria-label': `${count(others.length, 'link')} of ${nodes[g].title}` }, count(others.length, 'link')), inner);
    details?.addEventListener('toggle', () => {
      if (details.open && !inner.childElementCount) inner.append(...others.map(o => h('li', {}, link(o))));
    });
    return h('li', {}, link(g), details || h('span', { class: 'quiet' }, 'No links'),
      maybe.length > 0 && h('p', { class: 'mp-maybe' }, 'Might be related (not linked): ', maybe.map((o, i) => [i > 0 && ', ', link(o)])));
  }

  function drawList() {
    const want = search.value.trim().toLowerCase();
    const all = newestFirst
      .filter(g => visible(g) && (!want || nodes[g].title.toLowerCase().includes(want)))
      .sort((a, b) => near[b].size - near[a].size);
    const items = h('ul', { class: 'mp-items' }, all.slice(0, most).map(row));
    listBox.replaceChildren(h('div', { class: 'in' },
      h('p', { class: 'd' }, `${count(nodes.length, 'memory', 'memories')}, ${count(total.links, 'link')}, ${count(total.single, 'memory', 'memories')} with no links. Most linked first.`),
      suggest && h('p', { class: 'hint' }, suggestions() ? `${count(suggestions(), 'suggested link')}, dashed on the map, ${suggestions() === 1 ? 'is' : 'are'} listed here as “Might be related”.` : 'There are no suggested links now.'),
      !singles && total.single > 0 && h('p', { class: 'hint' }, 'Memories with no links are hidden. Turn on “Show single memories” to see them.'),
      all.length ? items : h('p', {}, want ? 'No memory has this in its title.' : 'No linked memories.'),
      all.length > most && h('button', { type: 'button', class: 'btn more', onclick: () => {
        const first = most;
        most += 100;
        drawList();
        listBox.querySelector(`.mp-items > li:nth-child(${first + 1}) a`)?.focus();
      } }, `Show more (${(all.length - most).toLocaleString('en')} left)`)));
  }

  /* Controls */
  function update() {
    const hidden = nodes.filter((_, g) => visible(g)).length - shown.length;
    const text = `Map of ${count(shown.length, 'memory', 'memories')} and ${count(edges.length, 'link')}${suggest ? `, with ${count(dashed.length, 'suggested link')} as dashed lines` : ''}. Arrow keys move, plus and minus zoom, 0 shows all. "View as list" has the same as text.`;
    canvas.setAttribute('aria-label', text);
    limits.replaceChildren(...hidden > 0 ? [
      h('span', {}, `${shown.length.toLocaleString('en')} of ${(shown.length + hidden).toLocaleString('en')} shown`),
      h('button', { type: 'button', class: 'btn', onclick: () => { limit = shown.length + MORE; touched = false; follow = -1; choose(); } }, 'Show more'),
      h('button', { type: 'button', class: 'btn', onclick: () => { limit = Infinity; touched = false; follow = -1; choose(); canvas.focus(); } }, 'Show all'),
    ] : !shown.length ? [h('span', {}, 'No memories link to each other yet.')] : []);
    limits.hidden = !limits.childElementCount;
  }

  const singlesButton = h('button', { type: 'button', class: 'ib', 'aria-pressed': String(singles), onclick: () => {
    singles = !singles;
    singlesButton.setAttribute('aria-pressed', String(singles));
    touched = false;
    follow = -1;
    choose();
    if (listing) drawList();
  } }, 'Show single memories');
  const suggestButton = h('button', { type: 'button', class: 'ib', 'aria-pressed': String(suggest), title: 'Dashed lines: memories that might be related but are not linked', onclick: async () => {
    if (!suggest && !fetched) {
      suggestButton.disabled = true;
      try { readHints((await get('/graph?suggested=1')).suggested); }
      catch (error) { if (error.code !== 'signed_out') toast(error.message); return; }
      finally { suggestButton.disabled = false; }
      if (!root.isConnected) return;
    }
    suggest = !suggest;
    try { localStorage.setItem(KEEP, suggest ? '1' : '0'); } catch { /* Not remembered. */ }
    suggestButton.setAttribute('aria-pressed', String(suggest));
    touched = false;
    follow = -1;
    choose();
    if (listing) drawList();
  } }, 'Show suggested links');
  const listButton = h('button', { type: 'button', class: 'ib', 'aria-pressed': 'false', onclick: () => {
    listing = !listing;
    listButton.setAttribute('aria-pressed', String(listing));
    stage.hidden = listing;
    listBox.hidden = !listing;
    if (listing) drawList(); else run();
  } }, 'View as list');

  root.firstChild.append(h('span', { class: 'sp' }), search, titles, singlesButton, suggestButton, listButton);
  root.append(found, stage, listBox);

  const resize = new ResizeObserver(() => run());
  resize.observe(stage);
  const unwatch = onLook(() => { widths.clear(); run(); });
  const stopFollowing = () => { follow = -1; };
  canvas.addEventListener('pointerdown', stopFollowing);
  canvas.addEventListener('wheel', stopFollowing, { passive: true });

  choose();

  const wanted = index.get(Number(params?.focus ?? params?.get?.('focus')));
  if (wanted !== undefined) requestAnimationFrame(() => focusOn(wanted));

  return () => {
    cancelAnimationFrame(frame);
    frame = 0;
    heat = 0;
    resize.disconnect();
    unwatch();
  };
}
