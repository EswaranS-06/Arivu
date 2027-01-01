# The website

Arivu has its own website, for you only. Use it to read and edit your memories, see how they link, check what your AIs changed, and connect new AIs.

## Open it the first time

1. Set your password. In the Arivu folder:

   ```bash
   ./run.sh password
   ```

   Type a password of at least 10 characters, then the same again. Nothing shows while you type.

2. Start Arivu, if it is not running:

   ```bash
   ./run.sh
   ```

3. Open the address in your browser: `http://127.0.0.1:9010` on the same computer. From another computer, use the address in [Use it from other computers](INSTALL.md#use-it-from-other-computers).

4. Type your password.

You stay signed in for 30 days after your last visit. After five wrong passwords you have to wait before the next try. A browser that has signed in before waits only for its own wrong tries, so someone else guessing does not lock it out.

## Open it by a name

The website answers to an address (such as `100.64.1.2`) and to `localhost`. To use a name, such as your Tailscale MagicDNS name, list it in `ARIVU_HOST` when you start Arivu (more names: separate them with commas):

```bash
ARIVU_HOST=box.tail1234.ts.net ./run.sh
```

Without this the page says that Arivu does not answer to this name.

## What you can do

| Screen | What it is for |
|---|---|
| A memory | Read it, edit it, copy it, see its history, move it to Trash |
| Search (`Ctrl K`) | Find a memory by words, or jump to a screen |
| New memory (`Alt N`) | Write one yourself. Type `[[` to link another memory |
| Paste a chat | Save a chat from any AI, then ask a connected AI to tidy it |
| Map | See how memories link. "View as list" gives the same as text |
| Changes | Everything you and your AIs did, with Undo |
| Connected AIs | Make a key, see the steps for each app, turn a key off |
| Copy memories | Copy chosen memories as one text, for AIs that cannot connect |
| Trash | Bring a memory back, or delete it for good |

## Compact

On **Copy memories**, under the picked memories, **Compact** sends them to a small model on a second machine of yours, which writes a shorter version.

1. Set it up once: in `.env` beside `run.sh`, put `MODEL_HOST` and `MODEL_USER` (also `MODEL_PORT` and `MODEL_KEY_FILE` if that machine needs them). The machine needs `tools/model/compact.py` and the model.
2. Pick memories (80,000 bytes of text at most). If you like, say what to focus on, set the size, or change the instruction.
3. Press **Compact**. It takes a few minutes. You can leave the page and come back.
4. **Copy** the result or **Save as a memory**. A model can drop or mix up facts: read it before you trust it. Your memories are not changed.

One job runs at a time. Restarting Arivu stops the running job. While it runs, the text is in `state/compact/`, readable only by you, and is removed afterwards.

## Change or forget your password

Run `./run.sh password` again. This signs out every browser.

## Keep in mind

- The website uses plain `http`, which is not encrypted. Use it on the same computer or over a private network such as Tailscale, never over the open internet.
- Arivu reads the website files when it starts. After you update Arivu, restart it.
- Search on the website matches words. Search by meaning is not built yet.
