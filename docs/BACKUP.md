# Backup and restore

[Back to the README](../README.md)

All your memories, old versions, Trash, keys and your website password are in one file: `state/arivu.db`, inside the Arivu folder. Keys and the password are stored only as fingerprints. **Your memories are not encrypted.** Keep backups where only you can read them.

## Every night, by itself

[`tools/install-service.sh`](INSTALL.md#keep-it-running) makes a backup every night at 02:30, or soon after the computer is next on. They go to `~/arivu-backups`, one file a day, such as `arivu-2027-01-31.db`. The newest 14 days are kept. Each one is checked with normal SQLite before it counts.

To save them elsewhere, set `ARIVU_BACKUP_DIR` in `~/.config/arivu/arivu.env`.

**The backups are on the same disk as your memories.** If the disk breaks, both are gone, so copy a backup to another computer or drive now and then.

A backup holds only the memory file. It does not hold `state/ai.json` (your AI provider's API key) or the model file.

## Make a backup now

Arivu may keep running:

```bash
cd ~/arivu
python3 -I tools/backup.py
```

It replaces today's file. With the service installed, `systemctl --user start arivu-backup` does the same with your settings. If you changed `ARIVU_STATE` or `ARIVU_BACKUP_DIR`, put them in front of the command.

See if the nightly ones worked:

```bash
journalctl --user -u arivu-backup -n 5
```

## Restore a backup

This puts back everything as it was on that day. Changes made after the backup are not in it.

1. Stop Arivu: `systemctl --user stop arivu`, or `Ctrl+C` in its window.
2. Move the present memories aside. Do not delete them until you know that the restore is good:

   ```bash
   cd ~/arivu
   mv state state-before-restore
   ```

3. Restore, using the name of your own file:

   ```bash
   python3 -I tools/restore.py ~/arivu-backups/arivu-2027-01-31.db
   ```

   It checks the backup first, and never overwrites a memory file.

4. Bring back the model file and your AI provider settings, if you had them:

   ```bash
   cp -a state-before-restore/model state/
   cp -a state-before-restore/ai.json state/
   ```

5. Start Arivu (`systemctl --user start arivu`, or `./run.sh`), and ask your AI to list the newest memories.

Keys go back to that day too. A key made after the backup no longer works, and **a key you turned off after the backup works again**. The same is true for apps that signed in. Look at `./run.sh key list` and at Connected AIs, and turn off what should be off.

## Move to another computer

1. Make a backup on the old computer.
2. [Install Arivu](../README.md#start-in-5-steps) on the new one, but do not make keys.
3. Copy the backup file over, and restore it as above. Make the [model file](INSTALL.md#search-by-meaning) again.
4. Change the address in your AI apps if it is different. Their keys still work.

Do not let both computers go on with the same memories. They do not stay the same by themselves.
