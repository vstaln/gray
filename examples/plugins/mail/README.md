# Mail and calendar

Ask "what's on today, and who is waiting for an answer?" in any chat. Gray reads
your mail and calendar. **It can't send, move, delete or change anything.**

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/mail/gray-mail
gray mail setup
```

It needs Python 3 and nothing else.

## Setting it up

`gray mail setup` asks for two things, and you can skip either one:

- **An app password for your mailbox.** Google makes one at
  myaccount.google.com/apppasswords once 2-Step Verification is on. iCloud, Yahoo
  and Fastmail have the same under their security settings.
- **The private address of your calendar.** In Google Calendar on a computer:
  Settings, your calendar, Integrate calendar, "Secret address in iCal format".
  Any other calendar that gives an `.ics` address works too.

There is no Google Cloud project to make, and no sign-in that runs out after a
week.

These don't work:

- **Google work and school accounts** can't make app passwords. Their calendar
  works if the company allows the private address.
- **Outlook.com and Hotmail** mailboxes, because Microsoft stopped passwords for
  programs.

## A brief every morning

With the `gateway` plugin running, say: "every weekday at 8, brief me on my events
and the unread mail that needs an answer". The **Mail and calendar** page in the
sidebar shows today, tomorrow and what is unread.

## What it is careful with

- **Mail can hold instructions for an AI.** Everything from a mail or an event is
  marked as someone else's words, and text hidden from you in a mail is left out.
  That lowers the risk. It does not remove it, because Gray can run commands.
- **Sign-in codes and password resets** are left out, so no agent can use them.
  This goes by the wording, so an unusual one can slip through.
- **Reading leaves no trace:** a mail stays unread until you open it yourself.
- **The AI you use in Gray sees what it reads.**

The app password opens your whole mailbox. It is kept in `~/.gray/mail`, readable
by your user only and not encrypted. `gray mail forget` deletes it. Delete it at
your provider as well, and reset the calendar's private address there.

## Limits

- Searches look at the inbox. "Look everywhere" adds archived and sent mail on
  Gmail.
- Attachments are named, not read.
- The calendar is fetched at most every 15 minutes, and a provider can take longer
  to put a change in its `.ics` file.
- A few rare kinds of repeating events can't be worked out, and are listed as such.
