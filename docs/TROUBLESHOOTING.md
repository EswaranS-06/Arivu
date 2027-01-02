# Troubleshooting

[Back to the README](../README.md)

Look for what you see. First of all, check that Arivu runs:

```bash
curl http://127.0.0.1:9010/healthz
```

It should answer `{"ok":true,"version":"0.1.0"}`. If you started Arivu on another address, use that one.

## Installing and starting

| You see | Why | What to do |
|---|---|---|
| `blood: command not found` | The Blood compiler is not where `run.sh` looks | Do step 1 of the [README](../README.md#1-install-the-tools) again |
| `SHA256SUMS.txt: FAILED` or `no file was verified` | The download is damaged or not complete | Delete the file and download it again. Do not use it |
| An error that names `clang` | `clang` is missing or older than version 16 | See [Which systems work](INSTALL.md#which-systems-work) |
| `Illegal instruction` | The processor is too old for Blood | Use a computer from about 2013 or later |
| The build stops with `Killed` | The computer ran out of memory | Close other programs, and try again. The build needs about 2 GB |
| `cannot serve on 127.0.0.1:9010` | Another program uses the port, or Arivu is already running | Check with `curl` as above. If it is not Arivu, [change the port](INSTALL.md#change-the-port-or-the-folder) |
| `cannot serve on` another address | This computer does not have that address | Check the address. For Tailscale, check that it is connected. The service tries again by itself every 5 seconds |
| Arivu does not come back after a reboot | The service is not installed, or "linger" is off | See [Keep it running](INSTALL.md#keep-it-running) |
| `arivu backup failed` | The message says why, such as a full disk | Fix it, then [make a backup now](BACKUP.md#make-a-backup-now). Older backups are kept |
| `cannot open the memory file ...: not_private` | Other users of the computer could read your memories | `chmod 600 state/arivu.db*` |
| `cannot open the memory file ...: newer_schema` | The file was used by a newer Arivu | [Update Arivu](INSTALL.md#update) |
| `cannot open the memory file ...: not_arivu` | The file is something else, or it is damaged | Check `ARIVU_STATE`, or [restore a backup](BACKUP.md#restore-a-backup) |

## Connecting an AI app

| You see | Why | What to do |
|---|---|---|
| The app cannot connect | Arivu is not running, or the address is wrong | The address must start with `http://`, not `https://`, and end with `/mcp` |
| It works on the Arivu computer, but not on another one | Arivu listens only on its own computer | See [Use it from other computers](INSTALL.md#use-it-from-other-computers) |
| Error 401, or "A valid key is needed" | The key is wrong, missing or turned off | Look at `./run.sh key list`. Check that `ARIVU_KEY` is set in the window where you start the app: `echo "${ARIVU_KEY:0:6}"` should print `arivu_` |
| The app asks you to log in | It did not send the key and tries a login, which Arivu does not have yet | Same as error 401 |
| Error 403, "Requests from web pages are not accepted" | A web page tried to use Arivu | Use a desktop or terminal app. Web chatbots come later |
| Error 429, "Too many calls" | More than 300 calls in a minute | Wait for the time it says |
| Connected, but no tools | The app has not read its settings again | Restart the app |
| It can read but not save | The key is read-only | Make a key without `--read-only` |
| You lost the key | Arivu shows it once and does not store it | Make a new one, put it in the app, and turn the old one off |

## Using it

| You see | Why | What to do |
|---|---|---|
| The AI does not use Arivu | It does not know that it should | Say "in Arivu", or [add the standing instruction](USING.md#make-your-ai-use-it-without-being-asked) |
| The AI does not find a memory that exists | The question shares no word with it, and search by meaning is off or did not catch it | Use a word from the memory. [Turn on search by meaning](INSTALL.md#search-by-meaning) |
| `no usable model file at ..., so search is by words only` | The model file is missing or damaged. Arivu works, but does not search by meaning | [Make the model file](INSTALL.md#search-by-meaning), then restart |
| "Memory 7 changed since you read it" | Another app changed it in between | Nothing is lost. The AI got the new text and should try again |
| "Cannot undo: memory 7 changed after that change" | Undo would overwrite newer text | Undo the later change first |
| An AI removed something by mistake | It is in Trash | [Undo the change](USING.md#when-something-goes-wrong-undo) |

## Still stuck?

Read Arivu's last messages. With the [service](INSTALL.md#keep-it-running):

```bash
journalctl --user -u arivu -n 30
```

If you started it with `nohup` into a file, read that file instead.

They hold no memories and no keys.

Ask for help in the [issues on GitHub](https://github.com/EswaranS-06/Arivu/issues). Say what you did, what you expected, what you saw, and which system you use. **Never post a key or your `state` folder.**
