# Backup

Daily copies of what you made in Gray: chats, memory, bots, skills, prompts,
themes, schedules and settings. Say "bring back my memory from Monday" in any
chat, or move everything to another computer.

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/backup/gray-backup
gray backup on
```

The daily copy needs the `gateway` plugin running (`gray gateway status`). Without
it, `gray backup now` copies by hand. It needs Python 3 and nothing else.

## Where the copies go

`~/gray-backups`, unless you choose another folder:

```sh
gray backup folder /media/usb/gray
```

A copy on the same disk helps against mistakes, not against a broken disk. Choose
a folder on another disk, or one that Dropbox or Syncthing carries away.

**The copies are not encrypted.** They hold your chats, and a chat can hold
anything you pasted into it.

A file that did not change is kept once. All copies of the last two days stay,
then one a day for two weeks, one a week for three months, and one a month.

## Bringing something back

```sh
gray backup list                       # the copies
gray backup list memory/               # the versions of some files
gray backup restore 2027-01-02-030000 memory
gray backup restore latest             # everything
```

What is there now is copied first, so bringing back can be undone. That copy has
`-before` in its name, stays for two weeks, and is never what `latest` means: after
you brought something back, `latest` has it the way you wanted it. Files that the
copy does not have are left alone. Chats that are open are skipped. Before you
bring back everything, close Gray and stop the gateway (`gray gateway stop`).

On a new computer, install Gray and this plugin, point `gray backup folder` at the
copies and run `gray backup restore latest`.

## What is not copied

- **Keys and sign-ins:** `auth.json`, `mcp.json`, custom endpoints, chat app
  setups, and anything in `config.json` that looks like a key.
- **Plugins themselves.** Bringing back everything names the ones to install again.
- **Folders it does not know,** because one could hold a key. The plugin's page in
  the app names them.
- **Your projects.** This is only Gray's own folder.

If the daily copy has not worked for three days, Gray is woken to tell you.
