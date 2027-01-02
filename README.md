<h1><picture><source media="(prefers-color-scheme: dark)" srcset="site/logo-dark.svg"><img src="site/logo.svg" alt="Arivu" width="300"></picture></h1>

**One memory for all your AI apps.**

[See the project page](https://eswarans-06.github.io/Arivu/)

Tell something to one AI, and every other AI you use can look it up.

AI apps forget, and they do not talk to each other. What you told Claude yesterday, Codex does not know today. Arivu is a small server that you run on your own computer. Your AI apps connect to it, save notes in it, and search those notes later.

```mermaid
flowchart LR
    A[Claude Code] -- key --> S
    B[Codex] -- key --> S
    C[Other AI apps] -- key --> S
    S[Arivu server] --> D[(One file on your disk)]
```

- **Your notes stay with you.** They are in one file on your own machine. Arivu sends them only to the AI apps you connect.
- **Notes link to each other**, like a small wiki, with `[[Title]]`.
- **Little gets lost.** Every change keeps the old version, and almost every change can be undone.
- **Each AI has its own key**, so you can see who changed what, and turn off one AI without touching the others.

## Is it ready?

Arivu is young. This is what you can expect today:

| Part | State |
|---|---|
| Save, read, change, link, merge, remove and undo notes through an AI app | Works |
| Coding agents and other apps that can send a key (Claude Code, Codex, OpenCode and more) | Connection steps are written. The official MCP libraries pass our tests |
| Search by words | Works |
| Search by meaning, and suggested links | Works, once you [make the model file](docs/INSTALL.md#search-by-meaning) |
| [Website](docs/WEBSITE.md) to read, edit and map your notes | Works, on your own computer or private network |
| ChatGPT, Claude on the web and other web chatbots | Built: sign in with your password, no key. Needs [a public address](docs/TUNNEL.md). Not yet tried with the real apps |
| Starting by itself after a reboot, nightly backups | Works on Linux with systemd: [one command](docs/INSTALL.md#keep-it-running) |

## Before you start

You need:

- A computer or server with **Linux** (64-bit Intel or AMD, from about 2013 or later), and about **3 GB of free disk space** and **2 GB of free memory** for building. Running it takes far less.
- An **AI app that supports MCP**. MCP is the standard that lets AI apps use outside tools. Claude Code, Codex and OpenCode have it.
- A **terminal**: the window where you type commands.

The steps below are for Debian 13, Ubuntu 24.04, or newer. For older or other systems, see [Installing in detail](docs/INSTALL.md).

## Start in 5 steps

Copy each block into your terminal and press Enter.

### 1. Install the tools

```bash
sudo apt-get update && sudo apt-get install -y git curl clang
```

Arivu is written in a new language called Blood, so you also need its compiler. This downloads version 0.0.30 (about 130 MB) into your home folder, and checks that the download is not damaged:

```bash
mkdir -p ~/.local/share/arivu-blood/toolchain ~/.local/share/arivu-blood/bin
cd ~/.local/share/arivu-blood
curl -fLO https://github.com/anomalyco/blood/releases/download/v0.0.30/blood-0.0.30-linux-x86_64.tar.gz
curl -fLO https://github.com/anomalyco/blood/releases/download/v0.0.30/SHA256SUMS.txt
sha256sum --check --ignore-missing SHA256SUMS.txt
```

The last line must say `OK`. Then unpack it:

```bash
tar -xzf blood-0.0.30-linux-x86_64.tar.gz -C toolchain
ln -sf ../toolchain/blood bin/blood
rm blood-0.0.30-linux-x86_64.tar.gz
```

### 2. Get Arivu

```bash
cd ~
git clone https://github.com/EswaranS-06/Arivu.git arivu
cd arivu
```

### 3. Start the server

```bash
./run.sh
```

The first start builds the program, which takes a minute or two. It is ready when you see:

```text
arivu 0.1.0 listening on http://127.0.0.1:9010
```

Leave this window open. Arivu stops when you close it or press `Ctrl+C`. To keep it running without a window, see [Keep it running](docs/INSTALL.md#keep-it-running).

### 4. Make a key for your AI app

Open a **second** terminal window:

```bash
cd ~/arivu
./run.sh key add "Claude Code"
```

You get one line that starts with `arivu_`. That is the key. **It is shown only once**, so copy it now. Treat it like a password.

### 5. Connect your AI app

This example is for Claude Code. Put your key between the quotes:

```bash
export ARIVU_KEY="paste-your-key-here"
claude mcp add --transport http --scope user arivu http://127.0.0.1:9010/mcp --header 'Authorization: Bearer ${ARIVU_KEY}'
```

Then start it from the same window:

```bash
claude
```

Type `/mcp`. You should see `arivu` as connected.

`export` lasts only until you close that window. [Connecting AI apps](docs/CONNECT.md) shows how to keep the key, and has the steps for **Claude Desktop, Codex, OpenCode, Antigravity, VS Code** and others.

## Try it

Say this to your AI app:

> Save to Arivu: the garden is watered every Tuesday at 7 in the morning.

Then start a **new** chat, or open a **different** AI app that you connected, and ask:

> Look in Arivu: when is the garden watered?

If it answers "Tuesday at 7", your AIs now share a memory. [Using Arivu](docs/USING.md) has more examples, and explains links, merging and undo.

## Open the website

Set a password once with `./run.sh password`, then open `http://127.0.0.1:9010` in your browser. [The website guide](docs/WEBSITE.md) has the rest.

## Commands

Run these in the Arivu folder.

| Command | What it does |
|---|---|
| `./run.sh` | Starts the server |
| `./run.sh key add "NAME"` | Makes a key for one AI app. Shown once |
| `./run.sh key add "NAME" --read-only` | Makes a key that can search and read, but not change anything |
| `./run.sh key list` | Lists your keys: number, name, on or off, last used |
| `./run.sh key off 2` | Turns off key number 2. Works at once |
| `./run.sh stdio` | For AI apps that can only start local programs. [How to use it](docs/CONNECT.md#3-apps-that-only-start-local-programs) |
| `./run.sh password` | Sets the password for the website |
| `./run.sh help` | Shows all commands |

Check that the server is running:

```bash
curl http://127.0.0.1:9010/healthz
```

It answers `{"ok":true,"version":"0.1.0"}`.

## Settings

Arivu needs no settings. You can change these things by putting them in front of the command:

| Setting | Meaning | Normal value |
|---|---|---|
| `ARIVU_BIND` | The address and port Arivu listens on | `127.0.0.1:9010` (this computer only) |
| `ARIVU_STATE` | The folder that holds your memories | `state`, inside the Arivu folder |
| `ARIVU_PUBLIC_URL` | The public `https` address, which lets [web chatbots sign in](docs/TUNNEL.md) | unset (off) |
| `ARIVU_MODEL` | The [model file](docs/INSTALL.md#search-by-meaning) for search by meaning | `model/arivu-embed-v1.bin` in that folder |

For example, to use port 9020:

```bash
ARIVU_BIND=127.0.0.1:9020 ./run.sh
```

The AI service for [Compact and Make memories](docs/WEBSITE.md#ai-provider) is chosen on the website's **Settings** page.

To reach Arivu from your other computers, see [Use it from other computers](docs/INSTALL.md#use-it-from-other-computers).

## Stay safe

- **Never open Arivu's port to the internet.** It uses plain `http`, which is not encrypted. Use it on one computer or a private network such as Tailscale. For web chatbots, use [a tunnel with `https`](docs/TUNNEL.md), which makes only the sign-in and `/mcp` public.
- **Use one key per AI app**, so that you can turn off just one.
- **Do not save passwords in Arivu.** Every AI you connect can read every memory, and the file on your disk is not encrypted.
- **Make backups.** `tools/install-service.sh` makes one every night. They stay on the same disk, so [copy one elsewhere](docs/BACKUP.md) now and then.

## All guides

| I want to | Read |
|---|---|
| Install on another system, keep it running, update, or uninstall | [Installing in detail](docs/INSTALL.md) |
| Connect an AI app | [Connecting AI apps](docs/CONNECT.md) |
| Connect ChatGPT or Claude on the web | [A public address](docs/TUNNEL.md) |
| Learn what to say to my AI, and how links, merge and undo work | [Using Arivu](docs/USING.md) |
| Read and edit my memories in the browser | [The website](docs/WEBSITE.md) |
| Back up, restore, or move to another computer | [Backup and restore](docs/BACKUP.md) |
| Fix a problem | [Troubleshooting](docs/TROUBLESHOOTING.md) |
| Change the code | [For developers](docs/DEVELOPING.md) |
| See what comes next | [Build plan](docs/PLAN.md) and [current status](docs/STATUS.md) |
