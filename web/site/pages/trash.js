// Removed memories: bring them back, or delete them for good.
import { get, post } from '../api.js';
import { h, time, toast, confirmBox, notice, changed, moreButton, bringBack } from '../ui.js';

export async function show(root) {
  document.title = 'Trash - Arivu';
  let items = [];
  let total = 0;
  let more = false;

  const empty = h('button', { class: 'btn danger', hidden: true, onclick: emptyTrash }, 'Empty Trash');
  const body = h('div', {}, h('p', { class: 'loading' }, 'Loading…'));
  root.replaceChildren(h('div', { class: 'in' },
    h('div', { class: 'head' }, h('h1', {}, 'Trash'), empty),
    h('p', { class: 'd' }, 'Removed memories stay here until you delete them for good.'), body));

  function draw() {
    empty.hidden = !items.length;
    if (!items.length) return body.replaceChildren(h('p', {}, 'Trash is empty.'));
    const button = moreButton(root, load);
    button.hidden = !more;
    body.replaceChildren(h('ul', { class: 'rows' }, items.map(m => h('li', {},
      h('div', { class: 'what' }, h('a', { href: `#/memory/${m.id}` }, m.title), h('p', {}, 'Removed ', time(m.trashed))),
      h('div', { class: 'pair' }, h('button', { class: 'btn', 'aria-label': `Bring back ${m.title}`, onclick: () => restore(m) }, 'Bring back'),
      h('button', { class: 'btn danger', 'aria-label': `Delete ${m.title} for good`, onclick: () => purge(m) }, 'Delete for good'))))), button);
  }

  async function load() {
    const page = await get(`/trash?offset=${items.length}`);
    items = items.concat(page.items);
    total = page.total;
    more = page.more;
    draw();
  }

  async function reload() {
    const page = await get('/trash?offset=0');
    ({ items, total, more } = page);
    draw();
    // The button that had the focus is gone, so the heading takes it.
    const heading = root.querySelector('h1');
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
  }

  async function act(run, said) {
    try {
      if (await run() === false) return;
      changed();
      toast(said);
      await reload();
    } catch (error) {
      if (error.code !== 'signed_out') toast(error.message);
    }
  }

  function restore(m) {
    return act(async () => Boolean(await bringBack(post, m.id, m.title)), 'Brought back');
  }

  async function purge(m) {
    if (!await confirmBox({ title: `Delete “${m.title}” for good?`, text: 'This deletes the memory and its history. It cannot be undone.', yes: 'Delete for good' })) return;
    await act(() => post(`/memories/${m.id}/purge`), 'Deleted for good');
  }

  async function emptyTrash() {
    const what = total === 1 ? '1 memory' : `${total} memories`;
    if (!await confirmBox({ title: 'Empty Trash?', text: `This deletes ${what} in Trash and their history for good. It cannot be undone.`, yes: `Delete ${what}` })) return;
    await act(() => post('/trash/empty'), 'Trash emptied');
  }

  const first = async () => {
    try { await load(); }
    catch (error) {
      if (error.code !== 'signed_out') body.replaceChildren(notice('Trash could not be loaded', error.message, { label: 'Try again', run: first }));
    }
  };
  await first();
}
