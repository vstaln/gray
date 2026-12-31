use super::*;

pub fn bind_keys(base: &[KeyBinding], prefs: &Prefs, cx: &mut App) {
    cx.clear_key_bindings();
    cx.bind_keys(base.to_vec());
    cx.bind_keys([KeyBinding::new(
        "secondary-shift-v",
        PasteInline,
        Some("Input"),
    )]);
    for context in [None, Some("Input")] {
        cx.bind_keys(prefs.shortcuts().into_iter().filter_map(|s| {
            let run = Run(s.id.into());
            Some(KeyBinding::new(&s.keys?, run, context))
        }));
        cx.bind_keys([
            KeyBinding::new("escape", Dismiss, context),
            KeyBinding::new("tab", Complete, context),
        ]);
        cx.bind_keys((1..=9).map(|n| {
            KeyBinding::new(
                &format!("secondary-{n}"),
                Run(format!("tab-{n}").into()),
                context,
            )
        }));
        if prefs
            .shortcuts()
            .iter()
            .any(|s| s.id == "zoom-in" && s.keys.as_deref() == Some("secondary-="))
        {
            for keys in ["secondary-+", "secondary-shift-="] {
                cx.bind_keys([KeyBinding::new(keys, Run("zoom-in".into()), context)]);
            }
        }
    }
    let inside = Some("Terminal");
    let typed = |keys: &str| {
        Keystroke::parse(keys)
            .is_ok_and(|k| k.modifiers == Modifiers::control() && k.key.len() == 1)
    };
    let own = prefs.shortcuts().into_iter().filter(|s| s.id != "terminal");
    let own = own.filter_map(|s| s.keys).filter(|keys| typed(keys));
    cx.bind_keys(own.map(|keys| KeyBinding::new(&keys, NoAction, inside)));
    cx.bind_keys(
        ["escape", "tab", "shift-tab"].map(|keys| KeyBinding::new(keys, NoAction, inside)),
    );
    let page = EDITING.into_iter().chain(["escape", "tab", "shift-tab"]);
    cx.bind_keys(page.map(|keys| KeyBinding::new(keys, NoAction, Some("Browser"))));
    let menus = base.iter().filter(|b| {
        matches!(b.predicate().as_deref(), Some(KeyBindingContextPredicate::Identifier(n)) if n == "PopupMenu")
    });
    cx.bind_keys(menus.cloned());
}

impl Gray {
    pub fn record(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.recording.clone() else {
            return self.stop_picked(key, cx);
        };
        let held = key.modifiers;
        let bare = !held.control && !held.alt && !held.platform;
        let function = key
            .key
            .strip_prefix('f')
            .is_some_and(|n| n.parse::<u8>().is_ok());
        let clears = matches!(key.key.as_str(), "backspace" | "delete");
        if bare && key.key == "escape" {
            self.recording = None;
            self.sync(cx);
        } else if bare && clears {
            self.recording = None;
            let value = (!id.starts_with('/')).then_some(Value::Null);
            self.save(&["keys", &id], value, window, cx);
        } else if !bare || function {
            self.bind(&id, key, window, cx);
        }
        true
    }

    pub fn bind(&mut self, id: &str, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let same = |keys: &str| {
            prefs::strokes(keys)
                .is_some_and(|s| s[0].key == key.key && s[0].modifiers == key.modifiers)
        };
        let shown = prefs::label(&key.unparse());
        if EDITING.iter().any(|keys| same(keys)) {
            return complain(format!("{shown} is used for editing text."), window, cx);
        }
        let shortcuts = self.prefs.shortcuts();
        let taken = |s: &&Shortcut| s.id != id && s.keys.as_deref().is_some_and(same);
        if let Some(other) = shortcuts.iter().find(taken) {
            let title = &other.title;
            return complain(format!("{shown} is already used by {title}."), window, cx);
        }
        self.recording = None;
        let usual = COMMANDS.iter().any(|c| c.id == id && same(c.keys));
        let value = (!usual).then(|| json!(key.unparse()));
        self.save(&["keys", id], value, window, cx);
    }
}
