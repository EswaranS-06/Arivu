# Installing in detail

[Back to the README](../README.md)

The README has the short way. This page explains each part, and covers other systems.

- [What gets installed](#what-gets-installed)
- [Which systems work](#which-systems-work)
- [Run it in Docker](#run-it-in-docker)
- [Install, step by step](#install-step-by-step)
- [Keep it running](#keep-it-running)
- [Use it from other computers](#use-it-from-other-computers)
- [Change the port or the folder](#change-the-port-or-the-folder)
- [Update](#update)
- [Uninstall](#uninstall)

## What gets installed

| What | Where | Size |
|---|---|---|
| Arivu's code and program | The folder you cloned, such as `~/arivu` | A few MB |
| Your memories | `state/arivu.db` in that folder | Grows with use |
| The Blood compiler | `~/.local/share/arivu-blood` | About 250 MB |
| Files that make the next build faster | `~/.cache/blood` | Hundreds of MB. Safe to delete at any time |

Nothing is installed for other users of the computer, except `git`, `curl` and `clang` from your system.

## Which systems work

| System | State |
|---|---|
| Debian 13, 64-bit Intel or AMD | Tested with the steps in the README |
| Other Linux, 64-bit Intel or AMD | Should work if it has `clang` 16 or newer and glibc 2.27 or newer. The processor must be an Intel Haswell (2013), AMD Zen (2017) or newer |
| Linux on ARM, such as Raspberry Pi 5 | Blood supports it with `clang` 18 or newer. Arivu is not tested there |
| macOS 15 or newer on Apple Silicon | Blood supports it. Arivu is not tested there |
| Windows | Not supported by `run.sh`. Run Arivu on a Linux machine and connect to it from Windows |

Check your `clang` version:

```bash
clang --version
```

Debian 12 and Ubuntu 22.04 come with version 14, which is too old.

If your system has only a name with a number, such as `clang-19`, point Arivu to it:

```bash
ln -sf "$(command -v clang-19)" ~/.local/share/arivu-blood/bin/clang
ln -sf "$(command -v clang++-19)" ~/.local/share/arivu-blood/bin/clang++
```

On ARM or macOS, use the same steps as in the README, with the file for your system. Take its name from the [Blood 0.0.30 download page](https://github.com/anomalyco/blood/releases/tag/v0.0.30). On macOS, `sha256sum` is called `shasum -a 256`.

## Run it in Docker

The image holds the program, the website, the search model and the few system files they need. It is about 32 MB unpacked (22 MB to download), and it runs as an ordinary user, not as root.

Build it on the computer that will run it. You need Docker, and [Blood as in the README](../README.md#start-in-5-steps), because the program is built outside the image:

```bash
cd ~/arivu
tools/docker-build.sh
docker compose up -d
docker compose exec arivu /opt/arivu/arivu password
```

Then open `http://127.0.0.1:9010`.

- [Make the search model](#search-by-meaning) before you build, to have search by meaning. Without it the image searches by words only.
- Your memories are in the Docker volume `arivu_arivu-state`, not in the folder `state`. A new volume starts empty. **`docker compose down -v` deletes it.**
- The port is open to this computer only. To use a [Tailscale](#use-it-from-other-computers) address, change `127.0.0.1` in `docker-compose.yml`. Inside the image Arivu listens on `0.0.0.0`, which is safe only because of that line.
- For a public address, set `ARIVU_PUBLIC_URL`, `ARIVU_HTTPS` or `ARIVU_HOST` before `docker compose up -d`.
- Keys: `docker compose exec arivu /opt/arivu/arivu key add "My laptop"`.
- Backup: stop Arivu, then copy the whole folder out:

  ```bash
  docker compose stop
  docker compose cp arivu:/state ./arivu-state-copy
  docker compose start
  ```

  The copy holds your memories and AI keys. Keep it private.
- Update: `git pull`, `tools/docker-build.sh`, `docker compose up -d`.
- Linux on ARM (`arm64`): run the same steps on the ARM computer, with Blood for ARM. The libraries are picked to match. Not tested.

## Install, step by step

Follow [Start in 5 steps](../README.md#start-in-5-steps) in the README. This is why each step is there:

1. **`git`, `curl`, `clang`.** `git` gets the code, `curl` downloads files, and `clang` helps to build the program.
2. **Blood 0.0.30.** Use exactly this version. Blood is young and changes often, so a newer one may not build Arivu. It goes in `~/.local/share/arivu-blood` because `run.sh` looks for it there. It does not disturb another Blood on your computer.
3. **`./run.sh`.** It builds the program if the code changed, then starts it. Later starts take about a second.

On the first start, Arivu makes a folder named `state` with an empty memory file in it. Only your user can read it.

## Search by meaning

Arivu finds memories by their words. To also find them by meaning, and to get better link suggestions, make the model file once. It downloads a small public model (`minishlab/potion-retrieval-32M`) and shrinks it to 17 MB:

```bash
cd ~/arivu
python3 -m venv /tmp/arivu-model-tools
/tmp/arivu-model-tools/bin/pip install numpy huggingface_hub safetensors tokenizers
/tmp/arivu-model-tools/bin/python tools/shrink_model.py
rm -r /tmp/arivu-model-tools
```

If the second line fails, first run `sudo apt install python3-venv`. The file is written to `state/model/arivu-embed-v1.bin`. Restart Arivu: it reads the file and indexes your memories. To keep the file elsewhere, set `ARIVU_MODEL` to its path. Without the file Arivu says so once when it starts, and searches by words only.

The model knows English. Text in other scripts, such as Tamil, is found by its words.

## Keep it running

`./run.sh` stops when you close its window. To have Arivu start by itself, also after a reboot, and back itself up every night:

```bash
cd ~/arivu
tools/install-service.sh
```

Stop a running `./run.sh` first: only one program can use the port. To listen on another address, such as your [Tailscale](#use-it-from-other-computers) one:

```bash
tools/install-service.sh --bind "$(tailscale ip -4):9010"
```

If that address is not there yet after a reboot, Arivu tries again every 5 seconds until it is.

The settings are in `~/.config/arivu/arivu.env`, outside the Arivu folder, one on each line: `ARIVU_BIND`, and any other from the [README](../README.md#settings), plus `ARIVU_BACKUP_DIR`. Settings typed in front of `./run.sh` are not copied there. After changing the file, restart:

```bash
systemctl --user restart arivu
```

| To | Run |
|---|---|
| See if it runs | `systemctl --user status arivu` |
| Read its last messages | `journalctl --user -u arivu -n 30` |
| Stop it until the next start of the computer | `systemctl --user stop arivu` |
| See when the next backup is | `systemctl --user list-timers` |
| Remove it all again | `tools/uninstall-service.sh` |

To start without anyone signing in, your user needs "linger". The install command says so if it is off: `sudo loginctl enable-linger "$USER"`.

## Use it from other computers

Normally only programs on the same computer can reach Arivu. To share it between your own computers, use a private network such as [Tailscale](https://tailscale.com). It gives each of your computers a private address and encrypts what goes between them.

1. Install Tailscale on the computer that runs Arivu, and on the ones that will use it.
2. On the Arivu computer, stop Arivu and start it on its Tailscale address:

   ```bash
   ARIVU_BIND="$(tailscale ip -4):9010" ./run.sh
   ```

3. Arivu prints the address it listens on. Use that address in your AI apps, for example `http://100.64.1.2:9010/mcp`.

After this, `127.0.0.1` no longer works, not even on the Arivu computer. Use the Tailscale address everywhere.

> [!WARNING]
> Do not use `0.0.0.0`, and do not forward the port in your router. Arivu uses plain `http`, so on an open network others could read your keys and memories.

## Change the port or the folder

Put the setting in front of the command:

```bash
ARIVU_BIND=127.0.0.1:9020 ARIVU_STATE="$HOME/my-memories" ./run.sh
```

Use the same `ARIVU_STATE` for the `key` commands. Otherwise they look in the normal folder, and make keys that your server does not know:

```bash
ARIVU_STATE="$HOME/my-memories" ./run.sh key list
```

## Update

1. [Make a backup](BACKUP.md).
2. Stop Arivu.
3. Get the new code and start again:

   ```bash
   cd ~/arivu
   git pull
   ./run.sh
   ```

   If you installed the service, do not stop it. After `git pull`, run `tools/install-service.sh`: it builds the new program and restarts.

Arivu changes the memory file to the new form by itself if needed. An older Arivu cannot open it after that, so keep the backup.

If the new version needs another Blood version, the README names it. Repeat step 1 of the README.

## Uninstall

1. Stop Arivu (if you installed the service: `tools/uninstall-service.sh`), and remove it from your AI apps. For Claude Code: `claude mcp remove --scope user arivu`.
2. If you want to keep your memories, copy the `state` folder somewhere safe first. **The next command deletes it.**

   ```bash
   rm -rf ~/arivu ~/.local/share/arivu-blood
   ```

3. Delete the build files, if you do not use Blood for anything else:

   ```bash
   rm -rf ~/.cache/blood
   ```
