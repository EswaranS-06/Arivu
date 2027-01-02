// Sign in with the password.
import { get, post } from '../api.js';
import { h, copyText, logo } from '../ui.js';

export async function show(root, { passwordSet, done }) {
  let timer;
  const clean = () => clearInterval(timer);

  function noPassword() {
    document.title = 'Set a password - Arivu';
    const said = h('p', { class: 'err', role: 'alert' });
    root.replaceChildren(h('div', { class: 'notice' },
      h('h1', {}, 'No password is set yet'),
      h('p', {}, 'On the computer that runs Arivu, run this command in the Arivu folder. Then come back.'),
      h('div', { class: 'code' }, h('code', {}, './run.sh password'), h('button', { class: 'btn', onclick: () => copyText('./run.sh password') }, 'Copy')),
      h('div', { class: 'acts' }, h('button', { class: 'btn p', onclick: async () => {
        try {
          const session = await get('/session');
          if (session.password_set) form();
          else said.textContent = 'There is still no password. Run the command, then check again.';
        } catch (error) { said.textContent = error.message; }
      } }, 'Check again')), said));
  }

  function form() {
    document.title = 'Sign in - Arivu';
    const password = h('input', { type: 'password', id: 'password', autocomplete: 'current-password', required: true, 'aria-describedby': 'signin-said' });
    const button = h('button', { class: 'btn p' }, 'Sign in');
    const said = h('p', { class: 'err', id: 'signin-said', role: 'alert' });

    function wait(seconds) {
      const until = Date.now() + seconds * 1000;
      const count = h('span', { 'aria-hidden': 'true' });
      // Screen readers hear the wait once, not every second.
      said.replaceChildren(h('span', { class: 'off-screen' }, `Too many tries. Wait ${seconds} seconds.`), count);
      button.disabled = true;
      clean();
      const tick = () => {
        const left = Math.ceil((until - Date.now()) / 1000);
        if (left > 0) { count.textContent = `Too many tries. Try again in ${left} ${left === 1 ? 'second' : 'seconds'}.`; return; }
        clean();
        button.disabled = false;
        said.textContent = 'You can try again now.';
      };
      tick();
      timer = setInterval(tick, 1000);
    }

    async function submit(event) {
      event.preventDefault();
      if (button.disabled) return;
      button.disabled = true;
      button.textContent = 'Signing in…';
      said.textContent = '';
      try {
        await post('/login', { password: password.value });
        clean();
        done();
        return;
      } catch (error) {
        button.disabled = false;
        if (error.code === 'wait') wait(error.seconds || 30);
        else if (error.code === 'no_password') return noPassword();
        else said.textContent = error.code === 'wrong_password' ? 'That password is not right. Try again.' : error.message;
        password.select();
      } finally {
        button.textContent = 'Sign in';
      }
    }

    root.replaceChildren(h('form', { class: 'signin', onsubmit: submit },
      logo(),
      h('h1', {}, 'Sign in to Arivu'),
      h('label', { class: 'field', for: 'password' }, 'Password', password),
      said, button));
    password.focus();
  }

  if (passwordSet) form();
  else noPassword();
  return clean;
}
