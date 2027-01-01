# Your browser

Gives Gray browser profiles of its own in Brave, Chrome, Chromium, Edge or
Vivaldi. You sign in once in a profile and it stays signed in, apart from the
browser you use yourself. Then ask "where is my order?" and Gray looks it up.

It works on Linux and Mac, and nothing has to be installed in the browser. It is
off until you build and install it, from a copy of this repository:

```sh
cargo build --release --locked --manifest-path examples/plugins/mybrowser/Cargo.toml
gray plugin install examples/plugins/mybrowser/target/release/gray-mybrowser
```

Gray makes a profile the first time it needs one. To make your own, open Plugins,
**Your browser** in the desktop app, press **New in Brave** and give it a name. **Open** lets
you sign in to your sites there. Close the window when you are done, so that Gray
can use the profile. The same from a terminal:

```sh
gray mybrowser add brave Work
gray mybrowser open work
```

With several profiles, tell a chat or a bot which one: "use my Work profile".

## Who decides what

- **Sites.** The first time a chat wants a site, Gray asks you in the chat. "Always
  allow" is kept with the profile. Every chat needs one yes from you.
- **Bots** and scheduled jobs can't use a profile until you turn on **Bots may use
  it**. Then they can read and press on the sites you always allow, and nothing that
  needs your yes.
- **Stop.** A bar at the bottom of the page shows that Gray is working there. Its
  Stop button stops every chat in that profile until you let it work again.

## What it leaves to you

- **Signing in, codes, card details, paying and "are you human" checks.** The tab
  comes to the front and Gray waits up to 10 minutes. It doesn't read the page
  until you are done, and goes on by itself after a sign-in or a check. After a
  payment you press **Carry on** in the bar.
- **Sending, posting, deleting.** Gray asks first and shows what is filled in.
- **Choosing files.**

The browser says that it is controlled by a program. Nothing hides that or tries to
get past a check, so some sites refuse to let you sign in while Gray has the
browser. Use **Open** for those: then it is an ordinary window, without Gray.

## Limits

- It knows buttons and fields by their words, in English and some Indonesian. A
  button called "Go", or one with only an icon, can slip through when it pays or
  posts.
- **A page can hold instructions for an AI.** What a page says is marked as the
  site's words, and text hidden from you is mostly left out. That lowers the risk.
  It does not remove it: a page on a site you allowed could still talk Gray into
  something else on the sites you allowed, or on your computer, since Gray can run
  commands. Sign in only where Gray needs to be, and not at a bank.
- **The plugin keeps Gray to the sites you allow, not the browser.** An agent that
  runs commands on your computer could go round it and open the profile itself.
- **The AI you use in Gray sees what it reads,** and the chat keeps it like
  everything else. Passwords are never read, and nothing is taken from your own
  browser.
- A profile is open either to you or to Gray, not to both.
- It reads text, not pictures, and not pages inside a page.
- Some sites ignore presses made by a program.
- A browser installed as a Snap or Flatpak doesn't work.
