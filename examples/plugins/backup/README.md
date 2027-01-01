# Backup

Daily copies of your chats, memory, skills, prompts, themes, routines and settings.
Say "bring back my memory from Monday" in any chat, or move to another computer.

![The Backup page](assets/page.png)

```sh
cargo build --release
gray plugin install ./plugin.sh
gray backup on
```

The daily copy needs the `gateway` plugin running (`gray gateway status`). Without
it, or on Windows, `gray backup now` still makes one.

Copies go to `~/gray-backups`. That helps against mistakes, not against a broken
disk, so point it at another disk or a synced folder:

```sh
gray backup folder /media/usb/gray
```

**The copies are not encrypted,** and a chat can hold anything you pasted into it.

A file that did not change is kept once. All copies of the last two days stay,
then one a day for two weeks, one a week for three months, and one a month.

## Bringing something back

```sh
gray backup list                       # the copies
gray backup list memory/               # the versions of some files
gray backup restore 2027-01-02-030000 memory
gray backup restore latest             # everything
```

What is there now is copied first, under a name with `-before` in it that stays
for two weeks. `latest` never means that one. Files that the copy does not have
are left alone, and open chats are skipped. Before you bring back everything,
close Gray and stop the gateway (`gray gateway stop`).

On a new computer, install Gray and this plugin, point `gray backup folder` at the
copies and run `gray backup restore latest`.

## What is not copied

- **Keys and sign-ins,** and anything in `config.json` that looks like a key. The
  Bots and Mail folders hold keys, so they stay out too.
- **Plugins.** Bringing back everything names the ones to install again.
- **Folders it does not know,** because one could hold a key. Its page names them.
- **Your projects.** This is only Gray's own folder.

If the daily copy has not worked for three days, Gray is woken to tell you.
