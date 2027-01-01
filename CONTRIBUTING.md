# Contributing to Gray

**If it can be a plugin, make it a plugin.** Do not put it in Gray's own code.

Gray is minimal on purpose, and the best code is the code nobody had to write. We follow [Ponytail](https://github.com/DietrichGebert/ponytail), so stop at the first step that works:

1. **Does it need to exist?** If nobody has needed it yet, skip it.
2. **Can it be a plugin?** Then it is a plugin.
3. **Does Gray already do it?** Reuse that.
4. **Does Rust, the system or a dependency we already have do it?** Use that. Do not add a new dependency for a few lines of code.
5. **Only then** change Gray, with the fewest lines that work.

Understand the problem before you climb. Minimal never means skipping security, accessibility or protection against lost data.

## Plugin or Gray?

A plugin can add tools, commands, settings, model providers, keys in the message box, and pages, panels and live drawings in the desktop app. It can also change the theme and layout. It can be written in any language and live in your own repository. Start with [docs/plugins.md](docs/plugins.md).

These belong in Gray itself:

- a fix for something that is already there
- removing or simplifying code
- a small, general hook that a plugin needs and cannot get any other way

If your plugin is stuck, send only the missing hook and keep the feature in the plugin. A pull request that adds a feature to Gray has to say why a plugin cannot do it.

## Code

- Deleting beats adding, and boring beats clever.
- Fix the cause once, where every caller passes through, and not the symptom.
- No abstraction with one use, no setting nobody asked for and nothing "for later".
- No special cases for one provider or one machine.
- Gray itself is Rust. Run `cargo fmt` and `cargo clippy --locked --workspace -- -D warnings` before you push.
- No code comments, and no unit or integration tests unless the maintainer asks. This is stricter than Ponytail. Explain in the commit message, and check by running the real program.

## Design

- Cut taglines, helper text, secondary labels and duplicate status lines. If a screen needs them to make sense, fix the layout.
- Use plain words, and one name for one thing.
- Do not put circles, boxes or button shapes behind icons.
- Use Gray Sans, Gray Serif and Gray Mono, the theme's colors and the existing orange highlight. The same kind of text looks the same on every screen.
- Motion is smooth, has a reason and respects the reduced motion setting. Nothing follows the mouse.
- What people resize or change stays that way.

## Pull requests

- One change each, usually under 200 lines.
- Say what was wrong, what is different now, how you checked it and what you did not test.
- **If people can see the change, include before and after screenshots of the real app.** Use a recording for motion.
- Ask first before you remove a feature, change how data is saved, or touch sign-in, keys or payments.
- AI help is welcome. Read every line and run it yourself first.
