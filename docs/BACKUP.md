# Backup and restore

[Back to the README](../README.md)

Arivu does not make backups by itself yet. Make one now and then, and always before an update.

All your memories, old versions, Trash and keys are in one folder: `state`, inside the Arivu folder. The keys of your connected AIs are stored only as fingerprints. The one exception: if you set up an AI provider, its API key is in `state/ai.json` as plain text, so do not copy that file into a backup you share. **Your memories in it are not encrypted.** Keep backups where only you can read them.

## Make a backup

1. Stop Arivu. Press `Ctrl+C` in its window, or, if it runs in the background:

   ```bash
   pkill -f '^build/arivu$'
   ```

2. Copy the memory file, with today's date in the name:

   ```bash
   cd ~/arivu
   mkdir -p -m 700 ~/arivu-backups
   tar -czf ~/arivu-backups/arivu-$(date +%F).tar.gz state/arivu.db*
   ```

3. Start Arivu again:

   ```bash
   ./run.sh
   ```

The `*` matters. Beside `arivu.db` there can be `arivu.db-wal` and `arivu.db-shm`, which may hold your newest changes. Never copy only one of them, and do not copy while Arivu is running: the copy could be incomplete.

## Check a backup

If you have `sqlite3` (`sudo apt-get install -y sqlite3`), you can check that a backup is good without touching your real memories:

```bash
mkdir /tmp/arivu-check
tar -xzf ~/arivu-backups/arivu-2027-01-31.tar.gz -C /tmp/arivu-check
sqlite3 /tmp/arivu-check/state/arivu.db "pragma integrity_check; select count(*) || ' memories' from memory where trashed is null;"
rm -r /tmp/arivu-check
```

Use the name of your own file. It should say `ok`, and then how many memories there are.

## Restore a backup

This puts back everything as it was on that day. Changes made after the backup are not in it.

1. Stop Arivu.
2. Move the present memories aside. Do not delete them until you know that the restore is good:

   ```bash
   cd ~/arivu
   mv state state-before-restore
   ```

3. Unpack the backup:

   ```bash
   mkdir -m 700 state
   tar -xzf ~/arivu-backups/arivu-2027-01-31.tar.gz
   ```

4. Start Arivu with `./run.sh`, and ask your AI to list the newest memories.

Keys go back to that day too. A key made after the backup no longer works, and **a key you turned off after the backup works again**. Look at `./run.sh key list`, and turn off what should be off.

## Move to another computer

1. Make a backup on the old computer.
2. [Install Arivu](../README.md#start-in-5-steps) on the new one, but do not make keys.
3. Copy the backup file over, and restore it as above.
4. Change the address in your AI apps if it is different. Their keys still work.

Do not let both computers go on with the same memories. They do not stay the same by themselves.
