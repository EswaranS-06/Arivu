// "Settings": the AI service that Arivu calls for Compact and for "Make memories".
import { h, toast, confirmBox, notice } from '../ui.js';
import { get, post, put } from '../api.js';
import { follow, duration } from '../job.js';

// Where each company makes keys (checked on their own documentation pages).
const KEYS = {
  claude: ['Anthropic', 'https://platform.claude.com/settings/keys'],
  openai: ['OpenAI', 'https://platform.openai.com/api-keys'],
  gemini: ['Google', 'https://aistudio.google.com/apikey'],
  nvidia: ['NVIDIA', 'https://build.nvidia.com/settings/api-keys'],
};

export async function show(root) {
  document.title = 'Settings - Arivu';
  let data = null;              // GET /api/ai
  let picked = null;            // the provider on screen
  let stopJob = null;
  let closed = false;

  const title = h('h1', { tabindex: '-1' }, 'Settings');
  const body = h('div', {});
  root.replaceChildren(h('div', { class: 'in narrow-in' }, title,
    h('section', { 'aria-labelledby': 'ai-title' },
      h('h2', { id: 'ai-title' }, 'AI provider'),
      h('p', { class: 'd' }, 'Arivu uses an AI service to compact memories and to make memories from a pasted chat. '
        + 'When you do either, the chosen memories, or the pasted chat and the titles of related memories, are sent to that company. Your key is stored on the Arivu server.'),
      body)));
  title.focus();
  load();
  return () => { closed = true; stopJob?.(); };

  async function load() {
    body.replaceChildren(h('p', { class: 'loading', role: 'status' }, 'Loading…'));
    try {
      data = await get('/ai');
      if (closed) return;
      picked ??= data.active ?? data.providers[0].id;
      draw();
    } catch (error) {
      if (closed) return;
      body.replaceChildren(notice(error.code === 'offline' ? 'You are offline' : 'The settings did not load', error.message, { label: 'Try again', run: load }));
    }
  }

  function draw(said = '') {
    stopJob?.();
    const provider = data.providers.find(p => p.id === picked) ?? data.providers[0];
    const active = data.providers.find(p => p.id === data.active);
    const choices = h('fieldset', { class: 'providers' },
      h('legend', {}, 'Service'),
      data.providers.map(p => h('label', { class: 'provider', for: `provider-${p.id}` },
        h('input', { type: 'radio', name: 'provider', id: `provider-${p.id}`, value: p.id, checked: p.id === provider.id, onchange: () => { picked = p.id; draw(); root.querySelector(`#provider-${p.id}`)?.focus(); } }),
        h('span', { class: 'name' }, p.name),
        h('span', { class: p.id === data.active ? 'state st' : 'state' },
          p.id === data.active ? [h('i', { 'aria-hidden': 'true' }), 'In use'] : p.has_key ? 'Key saved' : ''))));
    body.replaceChildren(
      h('p', { class: 'now' }, active ? `${active.name} is in use, with the model ${active.model}.` : 'Not set up yet. Choose a service, add its key and press Save.'),
      choices,
      form(provider, said));
  }

  function form(p, said) {
    const key = h('input', { id: 'ai-key', type: 'password', autocomplete: 'off', spellcheck: 'false', 'aria-describedby': 'ai-key-hint' });
    const model = h('input', { id: 'ai-model', type: 'text', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false', value: p.model || p.default_model, 'aria-describedby': 'ai-model-hint' });
    const address = p.custom_address
      ? h('input', { id: 'ai-address', type: 'url', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false', value: p.base_url, 'aria-describedby': 'ai-address-hint' })
      : null;
    const problem = h('p', { class: 'err', role: 'alert' });
    const result = h('p', { class: 'result', role: 'status' }, said);
    const save = h('button', { class: 'btn p', type: 'submit' }, 'Save');
    const test = h('button', { class: 'btn', type: 'button', onclick: runTest }, 'Test');
    const remove = p.has_key ? h('button', { class: 'btn danger', type: 'button', onclick: removeKey }, 'Remove key') : null;
    const testHint = h('p', { id: 'test-hint', class: 'hint' });
    test.setAttribute('aria-describedby', 'test-hint');
    let testing = false;

    const changed = () => Boolean(key.value) || model.value.trim() !== (p.model || p.default_model) || (address && address.value.trim() !== p.base_url);
    function refresh() {
      test.disabled = testing || !p.has_key || changed();
      testHint.textContent = !p.has_key ? 'Save a key first, then test it.' : changed() ? 'Save your changes first, then test them.' : 'Test asks the service for one short reply.';
    }

    function wrong(input, message) {
      problem.textContent = message;
      input.setAttribute('aria-invalid', 'true');
      input.focus();
    }

    async function submit(event) {
      event.preventDefault();
      for (const input of [key, model, address]) input?.removeAttribute('aria-invalid');
      problem.textContent = '';
      result.textContent = '';
      const newAddress = address && address.value.trim() !== p.base_url;
      if (address && !address.value.trim()) return wrong(address, 'Write the address of the service.');
      if (!model.value.trim()) return wrong(model, 'Write the name of the model.');
      // A changed address drops the stored key, so it must be given again.
      if (!key.value.trim() && (!p.has_key || newAddress)) {
        return wrong(key, p.has_key ? 'You changed the address, so paste the key again.' : 'Paste the key first.');
      }
      const request = { provider: p.id, model: model.value.trim(), active: true };
      if (key.value.trim()) request.key = key.value.trim();
      if (address) request.base_url = address.value.trim();
      save.disabled = true;
      save.textContent = 'Saving…';
      try {
        await put('/ai', request);
        key.value = '';
        const fresh = await get('/ai');
        if (closed) return;
        data = fresh;
        draw(`Saved. ${p.name} is now in use.`);
        root.querySelector(`#provider-${p.id}`)?.focus({ preventScroll: true });
      } catch (error) {
        problem.textContent = error.message;
        save.disabled = false;
        save.textContent = 'Save';
      }
    }

    async function runTest() {
      problem.textContent = '';
      result.className = 'result';
      testing = true;
      refresh();
      const failed = message => {
        testing = false;
        refresh();
        result.textContent = '';
        problem.textContent = `The test did not work. ${message}`;
      };
      try {
        const { id } = await post('/ai/test', { provider: p.id });
        if (closed || !result.isConnected) return;
        stopJob?.();
        result.textContent = 'Testing…';
        stopJob = follow({ id, seconds: 0 }, {
          tick: (seconds, trouble) => { const text = trouble || (seconds < 5 ? 'Testing…' : `Testing… ${duration(seconds)}`); if (result.textContent !== text) result.textContent = text; },
          end: job => {
            if (job.state !== 'done') return failed(job.message);
            testing = false;
            refresh();
            result.className = 'result ok';
            result.textContent = `The test worked. ${p.name} answered.`;
          },
          gone: () => failed('The test was lost. Try again.'),
        });
      } catch (error) {
        failed(error.message);
      }
    }

    async function removeKey() {
      const yes = await confirmBox({
        title: `Remove the ${p.name} key?`,
        text: p.id === data.active
          ? `Arivu forgets this key. Compact and Make memories stop working until you save a key again.`
          : 'Arivu forgets this key. You can paste it again later.',
        yes: 'Remove key',
      });
      if (!yes) return;
      try {
        await post('/ai/remove', { provider: p.id });
        const fresh = await get('/ai');
        if (closed) return;
        data = fresh;
        draw();
        toast('The key is removed.');
        root.querySelector(`#provider-${p.id}`)?.focus();
      } catch (error) {
        problem.textContent = error.message;
      }
    }

    for (const input of [key, model, address]) input?.addEventListener('input', () => { result.textContent = ''; refresh(); });
    refresh();

    const company = KEYS[p.id];
    return h('form', { class: 'provider-form', onsubmit: submit, novalidate: true, 'aria-label': p.name },
      address && h('div', { class: 'field' },
        h('label', { for: 'ai-address' }, 'Address'), address,
        h('p', { id: 'ai-address-hint', class: 'hint' }, 'An OpenAI-compatible service. Use https; http works only for this computer and your private network.')),
      h('div', { class: 'field' },
        h('label', { for: 'ai-key' }, 'Key'), key,
        h('p', { id: 'ai-key-hint', class: 'hint' },
          p.has_key ? h('span', { class: 'saved' }, `Saved, ends in ${p.key_end}. Leave empty to keep it. `) : null,
          company
            ? h('a', { href: company[1], target: '_blank', rel: 'noopener noreferrer' }, `Make a key at ${company[0]}`)
            : 'Use the key that this service gave you.')),
      h('div', { class: 'field' },
        h('label', { for: 'ai-model' }, 'Model'), model,
        h('p', { id: 'ai-model-hint', class: 'hint' }, p.default_model ? `Default: ${p.default_model}.` : 'The model name as the service writes it.')),
      problem,
      h('div', { class: 'buttons' }, save, test, remove),
      testHint, result);
  }
}
