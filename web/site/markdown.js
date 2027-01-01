// Markdown to page elements. Everything is built with createElement and text
// nodes, so raw HTML in a memory shows as plain text.
//
// What counts as a [[link]], a code span and a code fence is a port of the
// server's rules (core/markdown.blood), so the page and the server agree. The
// renderer takes all three from `scan` and never decides them again.

const BLANK = c => c === ' ' || c === '\t' || c === '\r' || c === '\n';
const SPACE = /\p{White_Space}/u;
const PUNCT = /^[!-/:-@[-`{-~]$/;
const BAD_TITLE = /[\u0000-\u001f\u007f-\u009f\u2028\u2029[\]|#`\u200b\u2060\ufeff\u200e\u200f\u202a-\u202e\u2066-\u2069]/;
const ANY = 1048576 * 64;

// ---- The server's rules ---------------------------------------------------

const skipSpaces = (t, i, to) => { while (i < to && (t[i] === ' ' || t[i] === '\t')) i++; return i; };
const runEnd = (t, i, to, mark) => { while (i < to && t[i] === mark) i++; return i; };
const allBlank = (t, i, to) => { for (; i < to; i++) if (!BLANK(t[i])) return false; return true; };
const lineEnd = (t, i) => { const n = t.indexOf('\n', i); return n < 0 ? t.length : n + 1; };

function stripQuotes(t, at, to, most) {
  let count = 0;
  while (count < most) {
    let i = at;
    while (i < to && i < at + 3 && t[i] === ' ') i++;
    if (i >= to || t[i] !== '>') break;
    i++;
    if (i < to && t[i] === ' ') i++;
    at = i;
    count++;
  }
  return [at, count];
}

function fenceOpen(t, from, to) {
  const i = skipSpaces(t, from, to);
  const mark = i < to ? t[i] : '';
  if (mark !== '`' && mark !== '~') return null;
  const stop = runEnd(t, i, to, mark);
  if (stop - i < 3) return null;
  if (mark === '`') for (let k = stop; k < to; k++) if (t[k] === '`') return null;
  return { indent: i - from, mark, len: stop - i, info: stop };
}

function bareFence(t, from, to) {
  const i = skipSpaces(t, from, to);
  const mark = i < to ? t[i] : '';
  if (mark !== '`' && mark !== '~') return null;
  const stop = runEnd(t, i, to, mark);
  return stop - i >= 3 && allBlank(t, stop, to) ? { mark, len: stop - i } : null;
}

function closes(t, from, to, fence) {
  const i = skipSpaces(t, from, to);
  if (i - from > fence.most) return false;
  const stop = runEnd(t, i, to, fence.mark);
  return stop - i >= fence.len && allBlank(t, stop, to);
}

/** Starts of the lines that open a deeply indented fence that is closed later. */
function closedOpeners(t) {
  const starts = [];
  for (let at = 0; at < t.length; at = lineEnd(t, at)) starts.push(at);
  const below = [];
  const found = new Set();
  for (let i = starts.length - 1; i >= 0; i--) {
    const start = starts[i];
    const end = lineEnd(t, start);
    const [rest, quotes] = stripQuotes(t, start, end, ANY);
    while (below.length && below[below.length - 1].quotes > quotes) below.pop();
    let top = below[below.length - 1];
    const here = !!top && top.quotes === quotes;
    if (here) {
      const open = fenceOpen(t, listItem(t, rest, end) ?? rest, end);
      if (open && open.indent > 3 && top[open.mark] >= open.len) found.add(start);
    }
    const bare = bareFence(t, rest, end);
    if (bare) {
      if (!here) below.push(top = { quotes, '`': 0, '~': 0 });
      top[bare.mark] = Math.max(top[bare.mark], bare.len);
    }
  }
  return found;
}

function atxLevel(t, from, to) {
  const i = skipSpaces(t, from, to);
  if (i - from > 3) return null;
  const stop = runEnd(t, i, to, '#');
  const level = stop - i;
  if (level === 0 || level > 6 || (stop < to && !BLANK(t[stop]))) return null;
  return { level, from: stop };
}

function setextLevel(t, from, to) {
  const i = skipSpaces(t, from, to);
  if (i - from > 3 || i >= to || (t[i] !== '=' && t[i] !== '-')) return 0;
  return allBlank(t, runEnd(t, i, to, t[i]), to) ? (t[i] === '=' ? 1 : 2) : 0;
}

function isRule(t, from, to) {
  let i = skipSpaces(t, from, to);
  const mark = i < to ? t[i] : '';
  if (mark !== '-' && mark !== '*' && mark !== '_') return false;
  let count = 0;
  for (; i < to; i++) {
    if (t[i] === mark) count++;
    else if (!BLANK(t[i])) return false;
  }
  return count >= 3;
}

const digit = c => c >= '0' && c <= '9';

/** Where the content of a list item starts, or null if the line is not one. */
function listItem(t, from, to) {
  let i = skipSpaces(t, from, to);
  if (i >= to) return null;
  if (digit(t[i])) {
    while (i < to && digit(t[i])) i++;
    if (i >= to || (t[i] !== '.' && t[i] !== ')')) return null;
  } else if (t[i] !== '-' && t[i] !== '*' && t[i] !== '+') return null;
  i++;
  if (i >= to || !BLANK(t[i])) return null;
  return skipSpaces(t, i, to);
}

/** Unicode trim, by hand: the regex form is slow on long runs of spaces. */
function trimSpan(t, from, to) {
  while (from < to && SPACE.test(t[from])) from++;
  while (to > from && SPACE.test(t[to - 1])) to--;
  return [from, to];
}

function linkAt(t, open, to) {
  const from = open + 2;
  let i = from;
  let cut = -1;
  while (i < to) {
    const c = t[i];
    if (c === ']' || c === '[' || c === '\n') break;
    if (cut < 0 && (c === '|' || c === '#')) cut = i;
    i++;
  }
  if (i + 1 >= to || t[i] !== ']' || t[i + 1] !== ']') return null;
  let stop = cut < 0 ? i : cut;
  // A table cell writes the label separator as `\|`.
  if (stop < i && t[stop] === '|' && stop > from && t[stop - 1] === '\\') stop--;
  const [a, b] = trimSpan(t, from, stop);
  // 200 characters are at most 400 units.
  if (a === b || b - a > 400) return null;
  const written = t.slice(a, b);
  if (BAD_TITLE.test(written) || written.endsWith('\\') || [...written].length > 200) return null;
  return { written, open, close: i + 2 };
}

/** One block of running text: its links and code spans. */
function scanInline(t, from, to, out) {
  const runs = new Map();
  // The next backtick is remembered: searching again for every short block
  // would read the whole text each time. Blocks come in order.
  if (out.tick < from) {
    const n = t.indexOf('`', from);
    out.tick = n < 0 ? t.length : n;
  }
  for (let i = out.tick, n; i >= 0 && i < to; n = t.indexOf('`', i), i = n) {
    const stop = runEnd(t, i, to, '`');
    const list = runs.get(stop - i);
    if (list) list.push(i); else runs.set(stop - i, [i]);
    i = stop;
  }
  const passed = new Map();
  let i = from;
  while (i < to) {
    const c = t[i];
    if (c === '\\' && i + 1 < to && PUNCT.test(t[i + 1])) i += 2;
    else if (c === '`') {
      const stop = runEnd(t, i, to, '`');
      const len = stop - i;
      const found = runs.get(len);
      let skip = passed.get(len) || 0;
      let closer = -1;
      if (found) {
        while (skip < found.length && found[skip] < stop) skip++;
        if (skip < found.length) closer = found[skip];
      }
      passed.set(len, skip);
      if (closer < 0) i = stop;
      else {
        out.code.set(i, { len, end: closer + len });
        i = closer + len;
      }
    } else if (c === '[' && i + 1 < to && t[i + 1] === '[') {
      const link = linkAt(t, i, to);
      if (link) { out.links.push(link); i = link.close; } else i++;
    } else i++;
  }
}

function scan(t) {
  const out = { links: [], code: new Map(), fences: new Map(), tick: -1 };
  let deep = null;
  let fence = null;
  let above = 'blank';
  let open = -1;
  let depth = 0;
  const flush = to => { if (open >= 0) scanInline(t, open, to, out); open = -1; };
  for (let start = 0, end; start < t.length; start = end) {
    end = lineEnd(t, start);
    if (fence) {
      const [rest, quotes] = stripQuotes(t, start, end, fence.quotes);
      if (quotes === fence.quotes) {
        if (closes(t, rest, end, fence)) { out.fences.set(start, { kind: 'close' }); fence = null; }
        else out.fences.set(start, { kind: 'body' });
        continue;
      }
      fence = null;
    }
    const [rest, quotes] = stripQuotes(t, start, end, ANY);
    if (quotes > depth) { flush(start); above = 'other'; }
    depth = quotes;
    const item = listItem(t, rest, end);
    const found = fenceOpen(t, item ?? rest, end);
    if (found && (found.indent <= 3 || (deep ??= closedOpeners(t)).has(start))) {
      // Inside a list item the closer may line up with the item's text.
      const most = found.indent <= 3 ? (item ?? rest) - rest + 3 : ANY;
      flush(start);
      fence = { mark: found.mark, len: found.len, quotes, most };
      out.fences.set(start, { kind: 'open', indent: found.indent, info: found.info });
      above = 'blank';
      continue;
    }
    if (allBlank(t, rest, end)) { flush(start); above = 'blank'; continue; }
    if (quotes === 0) {
      if (atxLevel(t, rest, end)) {
        flush(start);
        scanInline(t, start, end, out);
        above = 'blank';
        continue;
      }
      if (above === 'paragraph' && setextLevel(t, rest, end)) { flush(start); above = 'blank'; continue; }
    }
    if (isRule(t, rest, end)) { flush(start); above = 'blank'; continue; }
    if (item !== null) { flush(start); above = 'other'; }
    else if (above === 'blank') {
      const first = skipSpaces(t, rest, end);
      above = quotes > 0 || first - rest > 3 || t[first] === '|' ? 'other' : 'paragraph';
    }
    if (open < 0) open = start;
  }
  flush(t.length);
  return out;
}

/** The titles `text` links to, in order, each as often as it is written. */
export function links(text) {
  return scan(String(text ?? '')).links.map(l => l.written);
}

// ---- Rendering --------------------------------------------------------------

const MAX_DEPTH = 32;
const MAX_ELEMENTS = 60000;
const SAFE_URL = /^(?:https?:|mailto:)/i;
const WORD = /[\p{L}\p{N}\p{M}]/u;

export function render(text, { resolve, missing } = {}) {
  const t = String(text ?? '');
  const out = document.createDocumentFragment();
  const found = scan(t);
  const ctx = {
    t,
    resolve,
    missing,
    made: 0,
    seen: new Map(),
    code: found.code,
    fences: found.fences,
    links: new Map(found.links.map(l => [l.open, l])),
  };
  const lines = [];
  for (let s = 0, next; s < t.length; s = next) {
    next = lineEnd(t, s);
    let e = next;
    while (e > s && (t[e - 1] === '\n' || t[e - 1] === '\r')) e--;
    lines.push({ s, e, a: s });
  }
  blocks(ctx, lines, out, 0);
  return out;
}

function el(ctx, tag, cls) {
  ctx.made++;
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  return node;
}

const words = s => document.createTextNode(s);
const full = ctx => ctx.made >= MAX_ELEMENTS;

/** The list marker at the start of a line, matched in place. */
function itemAt(ctx, line) {
  const t = ctx.t;
  let i = line.a;
  while (i < line.e && t[i] === ' ') i++;
  const indent = i - line.a;
  let ordered = false;
  let number = 1;
  if (digit(t[i])) {
    const from = i;
    while (i < line.e && i - from < 9 && digit(t[i])) i++;
    if (t[i] !== '.' && t[i] !== ')') return null;
    ordered = true;
    number = Number(t.slice(from, i));
  } else if (t[i] !== '-' && t[i] !== '*' && t[i] !== '+') return null;
  i++;
  if (i < line.e && t[i] !== ' ' && t[i] !== '\t') return null;
  return { indent, ordered, number, content: skipSpaces(t, i, line.e) };
}

const isBlank = (ctx, line) => allBlank(ctx.t, line.a, line.e);
const indentOf = (ctx, line) => skipSpaces(ctx.t, line.a, line.e) - line.a;
const quoted = (ctx, line) => stripQuotes(ctx.t, line.a, line.e, 1);

/** Does this line start something that ends a paragraph? */
function startsBlock(ctx, line) {
  if (isBlank(ctx, line)) return true;
  if (ctx.fences.get(line.s)?.kind === 'open') return true;
  if (atxLevel(ctx.t, line.a, line.e) || isRule(ctx.t, line.a, line.e)) return true;
  if (quoted(ctx, line)[1]) return true;
  const item = itemAt(ctx, line);
  return !!item && item.content < line.e && (!item.ordered || item.number === 1);
}

function blocks(ctx, lines, parent, depth) {
  const t = ctx.t;
  for (let i = 0; i < lines.length;) {
    const line = lines[i];
    if (full(ctx)) {
      // Very long text: the rest stays readable, as plain text.
      const rest = el(ctx, 'pre', 'md-rest');
      rest.append(words(lines.slice(i).map(l => t.slice(l.a, l.e)).join('\n')));
      parent.append(rest);
      return;
    }
    if (isBlank(ctx, line) && !ctx.fences.has(line.s)) { i++; continue; }

    const fence = ctx.fences.get(line.s);
    if (fence?.kind === 'open' && itemAt(ctx, line) === null && !quoted(ctx, line)[1]) {
      const body = [];
      let j = i + 1;
      for (; j < lines.length; j++) {
        const kind = ctx.fences.get(lines[j].s)?.kind;
        if (kind === 'close') { j++; break; }
        if (kind !== 'body') break;
        let a = lines[j].a;
        for (let k = 0; k < fence.indent && t[a] === ' '; k++) a++;
        body.push(t.slice(a, lines[j].e));
      }
      const pre = el(ctx, 'pre');
      const code = el(ctx, 'code');
      const lang = t.slice(fence.info, Math.min(line.e, fence.info + 40)).trim().split(/\s/)[0];
      if (lang) code.setAttribute('data-lang', lang);
      code.append(words(body.join('\n')));
      pre.setAttribute('tabindex', '0');
      pre.append(code);
      parent.append(pre);
      i = j;
      continue;
    }

    const head = atxLevel(t, line.a, line.e);
    if (head) {
      const node = el(ctx, `h${Math.min(6, head.level + 1)}`);
      let [a, b] = trimSpan(t, head.from, line.e);
      let k = b;
      while (k > a && t[k - 1] === '#') k--;
      if (k === a) b = a;
      else if (k < b && (t[k - 1] === ' ' || t[k - 1] === '\t')) b = trimSpan(t, a, k)[1];
      inline(ctx, [{ s: line.s, a, e: b }], node);
      parent.append(node);
      i++;
      continue;
    }

    if (isRule(t, line.a, line.e)) { parent.append(el(ctx, 'hr')); i++; continue; }

    if (depth < MAX_DEPTH && quoted(ctx, line)[1]) {
      const inner = [];
      let lazy = false;
      let j = i;
      for (; j < lines.length; j++) {
        const [rest, count] = quoted(ctx, lines[j]);
        if (count) {
          const next = { s: lines[j].s, e: lines[j].e, a: rest };
          inner.push(next);
          lazy = !isBlank(ctx, next) && !ctx.fences.has(next.s);
        } else if (lazy && !startsBlock(ctx, lines[j]) && !ctx.fences.has(lines[j].s)) inner.push(lines[j]);
        else break;
      }
      const node = el(ctx, 'blockquote');
      blocks(ctx, inner, node, depth + 1);
      parent.append(node);
      i = j;
      continue;
    }

    const first = depth < MAX_DEPTH ? itemAt(ctx, line) : null;
    if (first) { i = list(ctx, lines, i, first, parent, depth); continue; }

    const aligns = i + 1 < lines.length ? delimiterRow(ctx, lines[i + 1]) : null;
    if (aligns) {
      const header = cells(ctx, line);
      if (header && header.length === aligns.length) { i = table(ctx, lines, i, header, aligns, parent); continue; }
    }

    // A paragraph, or a heading underlined with = or -.
    const para = [line];
    let level = 0;
    let j = i + 1;
    for (; j < lines.length; j++) {
      level = setextLevel(t, lines[j].a, lines[j].e);
      if (level) { j++; break; }
      if (startsBlock(ctx, lines[j])) break;
      if (j + 1 < lines.length && delimiterRow(ctx, lines[j + 1]) && cells(ctx, lines[j])) break;
    }
    for (let k = i + 1; k < (level ? j - 1 : j); k++) para.push(lines[k]);
    const node = el(ctx, level ? `h${level + 1}` : 'p');
    inline(ctx, para.map(l => {
      const [a, e] = trimSpan(t, l.a, l.e);
      return { s: l.s, a, e };
    }), node);
    parent.append(node);
    i = j;
  }
}

function list(ctx, lines, i, first, parent, depth) {
  const node = el(ctx, first.ordered ? 'ol' : 'ul');
  if (first.ordered && first.number !== 1) node.setAttribute('start', String(first.number));
  parent.append(node);
  let loose = false;
  let item = first;
  while (item) {
    const head = lines[i];
    const column = Math.min(item.content - head.a, item.indent + 4);
    const inner = [{ s: head.s, e: head.e, a: item.content }];
    let lazy = item.content < head.e;
    let j = i + 1;
    while (j < lines.length) {
      const line = lines[j];
      const kind = ctx.fences.get(line.s)?.kind;
      const indent = indentOf(ctx, line);
      if (kind === 'body' || kind === 'close') {
        inner.push({ s: line.s, e: line.e, a: line.a + Math.min(indent, column) });
      } else if (isBlank(ctx, line)) {
        let k = j + 1;
        while (k < lines.length && isBlank(ctx, lines[k]) && !ctx.fences.has(lines[k].s)) k++;
        if (k >= lines.length || indentOf(ctx, lines[k]) < item.indent + 2) break;
        for (; j < k; j++) inner.push({ s: lines[j].s, e: lines[j].e, a: lines[j].e });
        loose = true;
        continue;
      } else if (indent >= item.indent + 2) {
        inner.push({ s: line.s, e: line.e, a: line.a + Math.min(indent, column) });
        lazy = true;
      } else if (lazy && !startsBlock(ctx, line) && !itemAt(ctx, line)) inner.push(line);
      else break;
      j++;
    }
    const li = el(ctx, 'li');
    const head0 = inner[0];
    const mark = ctx.t.slice(head0.a, Math.min(head0.e, head0.a + 4));
    if (/^\[[ xX]\](?: |$)/.test(mark)) {
      const done = mark[1] !== ' ';
      const box = el(ctx, 'input');
      box.setAttribute('type', 'checkbox');
      box.setAttribute('disabled', '');
      box.setAttribute('aria-label', done ? 'Done' : 'Not done');
      if (done) box.setAttribute('checked', '');
      li.className = 'md-task';
      li.append(box);
      head0.a = Math.min(head0.e, head0.a + 4);
    }
    blocks(ctx, inner, li, depth + 1);
    node.append(li);
    i = j;
    // The next item of the same list, possibly after blank lines.
    let k = i;
    while (k < lines.length && isBlank(ctx, lines[k]) && !ctx.fences.has(lines[k].s)) k++;
    const next = k < lines.length && !full(ctx) && !isRule(ctx.t, lines[k].a, lines[k].e) ? itemAt(ctx, lines[k]) : null;
    if (next && next.ordered === first.ordered && next.indent < item.indent + 2) {
      if (k > i) loose = true;
      i = k;
      item = next;
    } else item = null;
  }
  if (!loose) node.className = 'md-tight';
  return i;
}

const MAX_COLUMNS = 64;

/** The cells of a table row as {a, e} spans, or null without a separator. */
function cells(ctx, line) {
  const t = ctx.t;
  let [a, e] = trimSpan(t, line.a, line.e);
  const out = [];
  let from = a;
  let split = false;
  for (let i = a; i < e && out.length <= MAX_COLUMNS;) {
    const c = t[i];
    const link = c === '[' && ctx.links.get(i);
    const code = c === '`' && ctx.code.get(i);
    if (c === '\\') i += 2;
    else if (link) i = link.close;
    else if (code && code.end <= e) i = code.end;
    else if (c === '|') {
      split = true;
      if (i > a) out.push({ s: line.s, a: from, e: i });
      from = ++i;
    } else i++;
  }
  if (from < e) out.push({ s: line.s, a: from, e });
  return split && out.length <= MAX_COLUMNS ? out : null;
}

function delimiterRow(ctx, line) {
  const [a, e] = trimSpan(ctx.t, line.a, line.e);
  if (e - a > 2000 || a === e) return null;
  const row = ctx.t.slice(a, e);
  if (!row.includes('-') || !/^[-:| \t]+$/.test(row)) return null;
  const parts = row.replace(/^\|/, '').replace(/\|$/, '').split('|').map(p => p.trim());
  if (parts.length > MAX_COLUMNS || !parts.every(p => /^:?-+:?$/.test(p))) return null;
  if (parts.length === 1 && !row.includes('|')) return null;
  return parts.map(p => (p.endsWith(':') ? (p.startsWith(':') ? 'md-c' : 'md-r') : ''));
}

function table(ctx, lines, i, header, aligns, parent) {
  const wrap = el(ctx, 'div', 'md-table');
  wrap.setAttribute('tabindex', '0');
  const node = el(ctx, 'table');
  const row = (section, tag, spans) => {
    const tr = el(ctx, 'tr');
    // Short rows are not padded: hostile text could ask for millions of cells.
    for (let c = 0; c < Math.min(spans.length, aligns.length); c++) {
      const cell = el(ctx, tag, aligns[c]);
      const [a, e] = trimSpan(ctx.t, spans[c].a, spans[c].e);
      inline(ctx, [{ s: spans[c].s, a, e }], cell);
      tr.append(cell);
    }
    section.append(tr);
  };
  const thead = el(ctx, 'thead');
  row(thead, 'th', header);
  const tbody = el(ctx, 'tbody');
  let j = i + 2;
  for (; j < lines.length && !full(ctx) && !startsBlock(ctx, lines[j]); j++) {
    const spans = cells(ctx, lines[j]);
    if (!spans) break;
    row(tbody, 'td', spans);
  }
  node.append(thead, tbody);
  wrap.append(node);
  parent.append(wrap);
  return j;
}

function encode(s) {
  return encodeURIComponent(s.replace(/\p{Surrogate}/gu, '\ufffd'));
}

function wikiLink(ctx, link) {
  const raw = ctx.t.slice(link.open + 2, link.close - 2);
  const bar = raw.indexOf('|');
  let label = bar < 0 ? '' : raw.slice(bar + 1).trim();
  if (!label) {
    const name = bar < 0 ? raw : raw.slice(0, bar).replace(/\\$/, '');
    const hash = name.indexOf('#');
    const heading = hash < 0 ? '' : name.slice(hash + 1).trim();
    label = heading ? `${link.written} › ${heading}` : link.written;
  }
  let id = ctx.seen.get(link.written);
  if (id === undefined) {
    try { id = ctx.resolve?.(link.written) ?? null; } catch { id = null; }
    ctx.seen.set(link.written, id);
  }
  const a = el(ctx, 'a', id === null ? 'wiki missing' : 'wiki');
  if (id !== null) a.setAttribute('href', `#/memory/${encode(String(id))}`);
  else {
    const own = typeof missing === 'function' ? ctx.missing(link.written) : null;
    a.setAttribute('href', own || `#/new?title=${encode(link.written)}`);
    a.setAttribute('title', 'Not written yet');
  }
  a.append(words(label));
  return a;
}

function outside(ctx, url, cls) {
  const a = el(ctx, 'a', cls);
  a.setAttribute('href', url);
  a.setAttribute('rel', 'noopener noreferrer');
  a.setAttribute('target', '_blank');
  return a;
}

/** `(url)` or `(url "title")` at `i`. Returns {url, end} or null. */
function destination(s, i) {
  if (s[i] !== '(') return null;
  let j = i + 1;
  while (s[j] === ' ') j++;
  const from = j;
  let open = 0;
  for (; j < s.length; j++) {
    const c = s[j];
    if (c === ' ' || c === '\n' || c === '\t' || c === '[' || c === '<') break;
    if (c === '(') open++;
    else if (c === ')') { if (!open) break; open--; }
  }
  const url = s.slice(from, j);
  while (s[j] === ' ') j++;
  if (s[j] === '"') {
    const close = s.slice(j + 1, j + 300).indexOf('"');
    if (close < 0) return null;
    j += close + 2;
    while (s[j] === ' ') j++;
  }
  return s[j] === ')' ? { url, end: j + 1 } : null;
}

/** Inline text of one block. `segments` are its lines as {s, a, e}. */
function inline(ctx, segments, parent) {
  const t = ctx.t;
  // The block as one string, and where each part of it sits in the source.
  const at = [];
  let length = 0;
  const parts = segments.map(seg => {
    at.push(length);
    length += seg.e - seg.a + 1;
    return t.slice(seg.a, seg.e);
  });
  const s = parts.join('\n');

  let seg = 0;
  const source = p => {
    while (seg + 1 < at.length && at[seg + 1] <= p) seg++;
    while (seg > 0 && at[seg] > p) seg--;
    return segments[seg].a + p - at[seg];
  };
  const position = src => {
    let lo = 0;
    let hi = segments.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (segments[mid].a <= src) lo = mid; else hi = mid - 1;
    }
    const here = segments[lo];
    return src >= here.a && src <= here.e ? at[lo] + src - here.a : -1;
  };

  const out = [];         // Strings and elements, in order.
  const open = [];        // Delimiters waiting for their partner, capped.
  let from = 0;           // Start of the plain text not yet pushed.
  const text = to => { if (to > from) out.push(s.slice(from, to)); };
  const put = (p, node, end) => { text(p); out.push(node); from = end; };
  const remember = entry => { open.push(entry); if (open.length > MAX_DEPTH) open.shift(); };
  const fill = (node, list) => {
    let run = '';
    for (const item of list) {
      if (typeof item === 'string') run += item;
      else {
        if (run) node.append(words(run));
        run = '';
        node.append(item);
      }
    }
    if (run) node.append(words(run));
  };

  let i = 0;
  while (i < s.length && !full(ctx)) {
    const c = s[i];
    if (c === '\n') {
      put(i, el(ctx, 'br'), i + 1);
      i++;
    } else if (c === '\\' && PUNCT.test(s[i + 1] ?? '')) {
      text(i);
      from = i + 1;
      i += 2;
    } else if (c === '`') {
      const src = source(i);
      const span = ctx.code.get(src);
      const close = span ? position(span.end - span.len) : -1;
      if (close >= 0) {
        let body = s.slice(i + span.len, close).replace(/\n/g, ' ');
        if (body.length > 2 && body.startsWith(' ') && body.endsWith(' ') && body.trim()) body = body.slice(1, -1);
        const code = el(ctx, 'code');
        code.append(words(body));
        put(i, code, close + span.len);
        i = from;
      } else i = runEnd(s, i, s.length, '`');
    } else if (c === '[' && s[i + 1] === '[' && ctx.links.has(source(i))) {
      const link = ctx.links.get(source(i));
      const end = i + link.close - link.open;
      put(i, wikiLink(ctx, link), end);
      // A link inside [a label](url) would nest links: drop the outer opener.
      for (let k = open.length - 1; k >= 0; k--) if (open[k].mark === '[') open.splice(k, 1);
      i = end;
    } else if (c === '[' || (c === '!' && s[i + 1] === '[' && s[i + 2] !== '[')) {
      const size = c === '!' ? 2 : 1;
      text(i);
      remember({ mark: '[', image: c === '!', node: out.length });
      out.push(s.slice(i, i + size));
      from = i += size;
    } else if (c === ']') {
      let k = open.length - 1;
      while (k >= 0 && open[k].mark !== '[') k--;
      const dest = k >= 0 ? destination(s, i + 1) : null;
      if (k >= 0 && dest && SAFE_URL.test(dest.url)) {
        const start = open[k];
        text(i);
        const inside = out.splice(start.node).slice(1);
        const a = outside(ctx, dest.url, start.image ? 'md-image' : '');
        // A bare address inside the label must not become a link in a link.
        if (inside.length) fill(a, inside.map(x => (x.tagName === 'A' ? x.textContent : x))); else a.append(words(dest.url));
        out.push(a);
        open.length = k;
        from = i = dest.end;
      } else {
        // Not a link we open: it stays as written.
        if (k >= 0) open.length = k;
        i = dest ? dest.end : i + 1;
      }
    } else if (c === '*' || c === '_' || c === '~') {
      const end = runEnd(s, i, s.length, c);
      const before = s[i - 1] ?? ' ';
      const after = s[end] ?? ' ';
      let canOpen = !SPACE.test(after);
      let canClose = !SPACE.test(before);
      if (c === '_') {
        canOpen &&= !WORD.test(before);
        canClose &&= !WORD.test(after);
      }
      let n = end - i;
      let p = i;
      if (n <= 3 && (c !== '~' || n === 2)) {
        while (canClose && n) {
          let k = open.length - 1;
          while (k >= 0 && !(open[k].char === c && open[k].size <= n && open[k].end < p)) k--;
          if (k < 0) break;
          const start = open[k];
          text(p);
          const inside = out.splice(start.node).slice(1);
          const node = el(ctx, c === '~' ? 'del' : start.size === 2 ? 'strong' : 'em');
          fill(node, inside);
          out.push(node);
          open.length = k;
          n -= start.size;
          from = p += start.size;
        }
        while (canOpen && n) {
          const size = n >= 2 ? 2 : 1;
          text(p);
          remember({ mark: s.slice(p, p + size), char: c, size, end: p + size, node: out.length });
          out.push(s.slice(p, p + size));
          n -= size;
          from = p += size;
        }
      }
      i = end;
    } else if (c === 'h' && !WORD.test(s[i - 1] ?? ' ') && (s.startsWith('https://', i) || s.startsWith('http://', i))) {
      let end = i;
      let balance = 0;
      while (end < s.length) {
        const d = s[end];
        if (SPACE.test(d) || d === '<' || d === '>' || d === '"' || d === '`' || (d === '[' && s[end + 1] === '[')) break;
        if (d === '(') balance++;
        if (d === ')') balance--;
        if (d === ']' && s[end + 1] === '(') break;
        end++;
      }
      while (end > i && ('.,;:!?\'*_~'.includes(s[end - 1]) || (s[end - 1] === ')' && balance < 0))) {
        if (s[end - 1] === ')') balance++;
        end--;
      }
      const url = s.slice(i, end);
      if (url.length > url.indexOf('//') + 2) {
        const a = outside(ctx, url);
        a.append(words(url));
        put(i, a, end);
        i = end;
      } else i++;
    } else i++;
  }
  text(s.length);
  fill(parent, out);
}
