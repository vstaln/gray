# Your browser

Ask "where is my order?" and Gray looks it up in the browser you already use,
signed in as you. You say which sites it may use. When a site needs you, it waits.

It works in Chrome, Edge, Brave, Vivaldi and Chromium on Linux and Mac. It is off
until you build and install it, from a copy of this repository:

```sh
cargo build --release --locked --manifest-path examples/plugins/mybrowser/Cargo.toml
gray plugin install examples/plugins/mybrowser/target/release/gray-mybrowser
gray mybrowser setup
```

In the desktop app, Plugins, Your browser, **Set it up** does the second step.
Then, once in your browser:

1. Type `chrome://extensions` in the address bar.
2. Turn on **Developer mode**, top right.
3. Press **Load unpacked** and choose the folder that setup shows,
   `~/.gray/mybrowser/extension`. In the folder window, Ctrl+L (on a Mac
   Cmd+Shift+G) lets you paste it.
4. Press the puzzle piece in the toolbar, then the pin beside Gray.

`gray mybrowser forget` undoes the setup. Remove the extension in the browser too.

## Who decides what

- **Sites.** The first time a chat wants a site, a small window asks you, and then
  the browser asks you as well. The browser itself keeps Gray out of every other
  site. "Allow in this chat" ends when the chat is closed or Gray quits.
- **Chats.** Every chat needs one yes from you in the browser, also for a site you
  always allow. Scheduled jobs, bots, chat apps and helpers can't use it at all.
- **Tabs.** Gray works in tabs it opened, in an orange group called Gray, with a
  bar at the bottom of the page. It can't touch your other tabs.
- **Stop.** The bar, the Gray button in the toolbar and Alt+Shift+G stop it at
  once, in every chat, until you let it work again.

## What it leaves to you

- **Signing in, codes, card details, paying and "are you human" checks.** The tab
  comes to the front and Gray waits up to 10 minutes. It doesn't read the page
  until you are done, and goes on by itself after a sign-in or a check. After a
  payment you press **Carry on**.
- **Sending, posting, deleting.** Gray asks first and shows what is filled in.
- **Choosing files.**

It doesn't hide that it is a program, and it doesn't try to get past a check.

## Limits

- It knows buttons and fields by their words, in English and some Indonesian. A
  button called "Go", or one with only an icon, can slip through when it pays or
  posts.
- **A page can hold instructions for an AI.** What a page says is marked as the
  site's words, and text hidden from you is mostly left out. That lowers the risk.
  It does not remove it: a page on a site you allowed could still talk Gray into
  something else on the sites you allowed, or on your computer, since Gray can run
  commands. Allow few sites, and don't keep a bank on the list.
- **The AI you use in Gray sees what it reads,** and the chat keeps it like
  everything else. Cookies and passwords are never read.
- Any program that runs as you could talk to the extension while it is connected.
  It gets the same questions and limits as Gray.
- It reads text, not pictures, and not pages inside a page.
- Some sites ignore presses made by a program.
- A browser installed as a Snap or Flatpak can't be connected.
- After an update of the plugin, run setup again and press the round arrow beside
  Gray at `chrome://extensions`.
