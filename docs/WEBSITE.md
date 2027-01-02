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

On **Copy memories**, under the picked memories, **Compact** sends them to your [AI provider](#ai-provider), which writes a shorter version.

1. Set up the [AI provider](#ai-provider) once.
2. Pick memories (400,000 bytes of text at most). If you like, say what to focus on, set the size, or change the instruction.
3. Press **Compact**. You can leave the page and come back.
4. **Copy** the result or **Save as a memory**. A model can drop or mix up facts: read it before you trust it. Your memories are not changed.

One job runs at a time. Restarting Arivu forgets the results and stops waiting for a running job.

## Change or forget your password

Run `./run.sh password` again. This signs out every browser and turns off every app that signed in, such as Claude or ChatGPT on the web. Keys keep working.

## Keep in mind

- The website uses plain `http`, which is not encrypted. Use it on the same computer or over a private network such as Tailscale, never over the open internet.
- Arivu reads the website files when it starts. After you update Arivu, restart it.
- Search on the website matches words. Search by meaning is not built yet.

## AI provider

Compact and **Make memories** use an AI service that you pick.

1. Open **Settings** (on a phone: **More**, then **Settings**). Choose Claude, ChatGPT, Gemini, NVIDIA or Custom, paste a key, and press **Save**. Custom also needs the address of an OpenAI-compatible service.
2. Press **Test** to check the key and model.
3. On **Paste a chat**, press **Make memories**. Read and edit what is proposed, untick what you do not want, and press **Save ticked**. Nothing is saved before that.

The chosen memories and pasted chats are sent to the company you pick. The key is stored on the Arivu server and is never shown again.

The models used unless you type another: Claude `claude-haiku-5-5`, ChatGPT `gpt-6-luna`, Gemini `gemini-3.5-flash-lite`, NVIDIA `nvidia/nemotron-3.5-lightning-30b-a3b`. Companies change their models: if Arivu says the model is not known, type a current name in Settings.

For Gemini: make a key in Google AI Studio, paste it under **Gemini**, press **Save**, then **Test**.

An address for Custom starts with `https://`. Plain `http://` works only for `localhost` and addresses on your private network (such as `http://192.168.1.5:11434/v1`). Custom needs a key even if your server ignores it: type any word.

The key is kept in `state/ai.json`, which only your user can read. It is not encrypted, and it is not in your memory file, so a backup of the memories does not hold it. While a job runs, its text is in `state/jobs/`.
