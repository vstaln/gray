# Contributing to Gray

Gray is minimal on purpose. The best pull request makes it better without making it bigger.

## Before you start

- For a new feature, a removed feature or a redesign, open an issue first. Small fixes can go straight to a pull request.
- Ask whether it belongs in a plugin. `gray-core` stays small, and most new features should be plugins.
- Anything that changes how data is saved, or touches sign-in, keys or payments, needs a yes from the maintainer first.

## Design

- **Remove before you add.** Cut taglines, helper text, secondary labels and duplicate status lines. If a screen needs them to make sense, fix the layout.
- **Use plain words.** One thing has one name everywhere. No clumsy generated titles and no counts that nobody asked for.
- **No decoration around things.** An icon does not need a circle, a box or a button shape behind it.
- **Match what is there.** Use Gray Sans, Gray Serif and Gray Mono, the theme's colors and the existing orange highlight. The same kind of text has the same font and size on every screen.
- **Motion has to earn its place.** It should be smooth, explain what changed and respect the reduced motion setting. No effects that follow the mouse.
- **Remember what people set.** When someone resizes or changes something, it stays that way until they change it again.
- **Keep opinions optional.** A strong visual choice should be a setting or a plugin.
- **Look at good apps first.** If another app has already solved the problem well, learn from it and link it in the pull request.

A change should improve the experience for the person using Gray, the developer extending it and the agent running inside it, without breaking any of them.

## Code

- Fix the cause, not the symptom, with the smallest change that does it.
- Use general mechanisms. No special cases for one provider or one machine.
- Write Rust, and let names carry the meaning. Do not add code comments. Explanations go in the commit message.
- Do not add unit or integration tests unless the maintainer asks. Run the real program and say what happened.
- Run `cargo fmt` and `cargo clippy --locked --workspace -- -D warnings` before you push.

## Pull requests

- One fix or feature each, usually under 200 changed lines. Split bigger work into steps that each work on their own.
- The title says what changes for the person using Gray, such as "Show routines on the phone".
- The description says what was wrong, what is different now, why you did it this way and how you checked it.
- **If it changes anything people can see, include before and after screenshots.** Use a recording for motion. Show the real app, not a mockup.
- Say what you did not test.
- AI help is welcome. Read every line and run the result yourself before you ask someone else to.
- No pull requests made only to raise a count.
