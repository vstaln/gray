# Mail and calendar

Ask "what's on today, and who is waiting for an answer?" in any chat. Gray reads
your mail and calendar. **It can't send, move, delete or change anything.**

![Today's events and unread mail](assets/page.png)

```sh
cargo build --release
gray plugin install ./plugin.sh
gray mail setup
```

Setup asks for two things, and you can skip either one:

- **An app password for your mailbox.** Google makes one at
  myaccount.google.com/apppasswords once 2-Step Verification is on. iCloud, Yahoo
  and Fastmail have the same under their security settings.
- **The private address of your calendar.** In Google Calendar on a computer:
  Settings, your calendar, Integrate calendar, "Secret address in iCal format".
  Any calendar that gives an `.ics` address works.

Google work accounts can't make app passwords, and Outlook.com and Hotmail don't
take passwords from programs any more.

## What it is careful with

- **Mail can hold instructions for an AI.** Everything from a mail or an event is
  marked as someone else's words, and text hidden from you in a mail is left out.
  That lowers the risk. It does not remove it, because Gray can run commands.
- **Sign-in codes and password resets** are left out. This goes by the wording, so
  an unusual one can slip through.
- **Reading leaves no trace:** a mail stays unread until you open it yourself.
- **The AI you use in Gray sees what it reads.**

The app password opens your whole mailbox. It is kept in `~/.gray/mail`, readable
by your user only and not encrypted. `gray mail forget` deletes it. Delete it at
your provider as well, and reset the calendar's private address there.

Attachments are named, not read. The calendar is fetched at most every 15 minutes.
