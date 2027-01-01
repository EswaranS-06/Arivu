// node tests/web/markdown_test.mjs
// Checks web/site/markdown.js: agreement with core/markdown.blood on [[links]],
// what the page builds, and speed on hostile text.
import assert from 'node:assert/strict';
import { links, render } from '../../web/site/markdown.js';

// A very small stand-in for the parts of the DOM the renderer uses.
class Node {
  constructor(tagName) { this.tagName = tagName; this.kids = []; this.attrs = {}; this.className = ''; }
  append(...more) {
    for (const m of more) {
      if (typeof m === 'string') this.kids.push({ text: m });
      else if (m.tagName === '#fragment') this.kids.push(...m.kids);
      else this.kids.push(m);
    }
  }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  get textContent() { return this.kids.map(k => k.text ?? k.textContent).join(''); }
}
globalThis.document = {
  createElement: tag => new Node(tag.toUpperCase()),
  createTextNode: text => ({ text }),
  createDocumentFragment: () => new Node('#fragment'),
};

const escape = s => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
function html(node) {
  if (node.text !== undefined) return escape(node.text);
  const inner = node.kids.map(html).join('');
  if (node.tagName === '#fragment') return inner;
  const tag = node.tagName.toLowerCase();
  const attrs = (node.className ? ` class="${node.className}"` : '') +
    Object.entries(node.attrs).map(([k, v]) => ` ${k}="${escape(v)}"`).join('');
  return ['br', 'hr', 'input'].includes(tag) ? `<${tag}${attrs}>` : `<${tag}${attrs}>${inner}</${tag}>`;
}
const known = { A: 1, B: 2, 'Home server': 3 };
const page = text => html(render(text, { resolve: t => known[t] ?? null }));
const all = (node, test, out = []) => {
  if (node.kids) { if (test(node)) out.push(node); node.kids.forEach(k => all(k, test, out)); }
  return out;
};
const wikis = text => all(render(text, { resolve: () => null }), n => n.tagName === 'A' && n.className.startsWith('wiki'))
  .map(a => decodeURIComponent(a.attrs.href.slice('#/new?title='.length)));

let passed = 0;
const test = (name, run) => {
  try { run(); passed++; } catch (e) { console.error(`FAIL ${name}\n${e.message}`); process.exitCode = 1; }
};

// The cases of core/rules_tests.blood and core/review_tests.blood (titles_in).
const server = [
  ['[[A]] [[B|label]] [[C#Head]] [[D#Head|label]] [[ E ]] | [[F\\|x]] |', 'A;B;C;D;E;F;'],
  ['[[]] [[#h]] [[ |x]] [[a[b]] [A] [[open\nclose]] \\[[no]]', ''],
  ['[[[G]]] [[தமிழ்]]', 'G;தமிழ்;'],
  ['`[[a]]` ``x ` [[b]]`` [[C]]', 'C;'],
  ['`one\n[[d]]\ntwo` [[E]]', 'E;'],
  ['lone ` tick [[F]]\n\nnext ` [[G]]', 'F;G;'],
  ['```\n[[a]]\n```\n[[B]]\n~~~~\n[[c]]\n~~~\n[[c]]\n~~~~\n[[D]]', 'B;D;'],
  ['```rust\n[[a]]\n', ''],
  ['> ```\n> [[a]]\n> ```\n> [[B]]\n```\n[[c]]\n```', 'B;'],
  ['> ```\n> [[a]]\n[[B]] after the quote ends', 'B;'],
  ['- item\n\n      ```\n      [[a]]\n      ```\n- [[B]]', 'B;'],
  ['    ```\n[[A]] a stray indented fence hides nothing', 'A;'],
  ['- ```\n  [[a]]\n  ```\n[[B]]', 'B;'],
  ['[[With `tick`]] and \\` [[H]] `', 'H;'],
  ['- ```\n      ```\n  [[a]]\n  ```\n[[b]]', 'b;'],
  ['10. ```\n    [[a]]\n    ```\n[[b]]', 'b;'],
  ['    ~~~\n>     ~~~\n>     [[code]]\n>     ~~~\n[[b]]', 'b;'],
  ['>     ~~~\n\n    ~~~\n    [[code]]\n    ~~~\n[[b]]', 'b;'],
  ['[[a`b]] [[c\\]] [[d]]', 'd;'],
  ['```\n    ```\n[[Old]]\n```\n[[Old]]\n', 'Old;'],
];
for (const [text, want] of server) {
  const shown = JSON.stringify(text);
  test(`links ${shown}`, () => assert.equal(links(text).map(t => `${t};`).join(''), want));
  // The page shows exactly the links the server counts.
  test(`page ${shown}`, () => assert.deepEqual(wikis(text), links(text)));
  test(`CRLF ${shown}`, () => assert.deepEqual(wikis(text.replace(/\n/g, '\r\n')), links(text)));
}

test('titles the server refuses are not links', () => {
  assert.deepEqual(links('[[a\tb]] [[a\u200bb]] [[' + 'x'.repeat(201) + ']] [[' + '😀'.repeat(200) + ']] [[k\u200cq]]'),
    ['😀'.repeat(200), 'k\u200cq']);
});

test('wiki links', () => {
  assert.equal(page('[[A]] [[B|the B]] [[A#Part]] [[No one]]'),
    '<p><a class="wiki" href="#/memory/1">A</a> <a class="wiki" href="#/memory/2">the B</a> ' +
    '<a class="wiki" href="#/memory/1">A › Part</a> <a class="wiki missing" href="#/new?title=No%20one" title="Not written yet">No one</a></p>');
});

test('headings start at h2', () => {
  assert.equal(page('# One\n## Two ##\n###### Six\nThree\n===\nFour\n---'),
    '<h2>One</h2><h3>Two</h3><h6>Six</h6><h2>Three</h2><h3>Four</h3>');
});

test('emphasis and code', () => {
  assert.equal(page('**bold** *slant* ***both*** ~~gone~~ `a <b>` snake_case_name 2 * 3\nnext'),
    '<p><strong>bold</strong> <em>slant</em> <strong><em>both</em></strong> <del>gone</del> <code>a &lt;b&gt;</code> snake_case_name 2 * 3<br>next</p>');
});

test('fenced code keeps its text', () => {
  assert.equal(page('```py\n  x = "[[A]]"\n```'), '<pre tabindex="0"><code data-lang="py">  x = &quot;[[A]]&quot;</code></pre>');
});

test('lists and tasks', () => {
  assert.equal(page('- a\n  - b\n- c\n\n3. d\n4. e'),
    '<ul class="md-tight"><li><p>a</p><ul class="md-tight"><li><p>b</p></li></ul></li><li><p>c</p></li></ul>' +
    '<ol class="md-tight" start="3"><li><p>d</p></li><li><p>e</p></li></ol>');
  assert.match(page('- [x] done\n- [ ] open'), /<input type="checkbox" disabled="" aria-label="Done" checked="">/);
});

test('quotes, tables and rules', () => {
  assert.equal(page('> a\n> > b\n\n---'), '<blockquote><p>a</p><blockquote><p>b</p></blockquote></blockquote><hr>');
  assert.equal(page('| N | C |\n|---|--:|\n| [[A|x]] | `a|b` |'),
    '<div class="md-table" tabindex="0"><table><thead><tr><th>N</th><th class="md-r">C</th></tr></thead>' +
    '<tbody><tr><td><a class="wiki" href="#/memory/1">x</a></td><td class="md-r"><code>a|b</code></td></tr></tbody></table></div>');
});

test('only safe addresses become links', () => {
  const out = page('[ok](https://e.com/a_(b)) [m](mailto:a@b.c) [bad](javascript:alert(1)) [d](data:text/html,x) ![pic](https://e.com/p.png) see http://x.test/y.');
  assert.deepEqual([...out.matchAll(/href="([^"]*)"/g)].map(m => m[1]),
    ['https://e.com/a_(b)', 'mailto:a@b.c', 'https://e.com/p.png', 'http://x.test/y']);
  assert.equal((out.match(/rel="noopener noreferrer" target="_blank"/g) || []).length, 4);
  assert.match(out, /\[bad\]\(javascript:alert\(1\)\)/);
  assert.doesNotMatch(out, /<img/);
});

test('raw HTML is text', () => {
  assert.equal(page('<img src=x onerror=alert(1)>'), '<p>&lt;img src=x onerror=alert(1)&gt;</p>');
});

test('bad input never throws', () => {
  for (const text of [null, undefined, '', '\n\n', '[[\ud800]]', '|', '|\n|-', '- ', '> ', '```', '[', '![', '](', '**', '\\']) render(text, {});
  render('[[A]]', { resolve: () => { throw new Error('no'); } });
});

// 1 MB of each kind of hostile text, and a random mix of all of them.
const MB = 1 << 20;
const fill = piece => piece.repeat(Math.ceil(MB / piece.length)).slice(0, MB);
const pieces = ['[[', '[[a', '[[a]] ', '](', '[a](', '[', '![', '**', '*a ', 'a* ', '_', '~~', '`', '``', '` ``', '\\', '>', '> ', '> a\n',
  '- ', '- a\n', '1. ', '#', '# ', '|', '|\n|-\n', '```\n', '    ```\n', '    ```\n> ', '===\n', 'a\n', '\n', ' ', 'http://', '("',
  '[x](y "', '*a **b ', '<', '- [ ] ', '[[t]] |'];
const hostile = pieces.map(p => [JSON.stringify(p), fill(p)]);
hostile.push(['deep list', Array.from({ length: 1500 }, (_, i) => `${' '.repeat(i)}- x`).join('\n').slice(0, MB)]);
hostile.push(['deep quotes', Array.from({ length: 1400 }, (_, i) => `${'>'.repeat(i)} x`).join('\n').slice(0, MB)]);
hostile.push(['wide table', `${'a|'.repeat(64)}\n${'-|'.repeat(64)}\n${fill('|\n')}`.slice(0, MB)]);
let seed = 7;
const random = () => (seed = (seed * 48271) % 2147483647);
let mix = '';
while (mix.length < MB) mix += pieces[random() % pieces.length];
hostile.push(['random mix', mix]);

let worst = [0, ''];
for (const [name, text] of hostile) {
  test(`fast on ${name}`, () => {
    const start = performance.now();
    render(text, { resolve: () => null });
    links(text);
    const ms = performance.now() - start;
    if (ms > worst[0]) worst = [ms, name];
    assert.ok(ms < 1000, `${name}: ${ms.toFixed(0)} ms`);
  });
}
console.log(`${passed} passed; slowest 1 MB: ${worst[1]}, ${worst[0].toFixed(0)} ms`);
