use super::*;

pub(super) fn float_border(t: &Theme) -> Hsla {
    t.foreground.opacity(0.24)
}

pub(super) fn scrim(t: &Theme) -> Hsla {
    hsla(0., 0., 0., if t.mode.is_dark() { 0.4 } else { 0.18 })
}

pub(super) fn workbench_handle() -> base::ResizeHandleRenderer {
    std::rc::Rc::new(|handle, _w, cx| {
        let engaged = handle.state() != base::ResizeHandleState::Idle;
        let t = cx.theme();
        Some(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(if engaged { 2. } else { 1. }))
                        .h_full()
                        .bg(if engaged { t.ring } else { t.border }),
                )
                .into_any_element(),
        )
    })
}

pub(super) fn cmd_group(cmd: &Cmd) -> (u8, &'static str) {
    use Cmd::*;
    match cmd {
        NewThread | SearchThreads | Settle | Snooze(_) | Pin | Archive | Delete | Rename(_)
        | Stop | ShowArchived | Approve(_) | AskPick(..) | AskSubmit => (0, "Thread"),
        Thread(_) => (1, "Switch thread"),
        OpenMessage(_, None) => (1, "Threads"),
        OpenMessage(_, Some(_)) => (2, "Messages"),
        Provider(_) | Model(_) | Effort(_) | Mode(_) => (3, "Model"),
        ToggleSidebar
        | ToggleTerminal
        | ToggleDiff
        | ToggleFiles
        | TogglePlugins
        | ToggleViewer
        | ToggleSessions
        | ToggleSkills
        | SetLayout(_)
        | SetTerminalPlacement(_)
        | SplitPane
        | SplitTo(_)
        | ClosePane
        | FocusPaneDir(_)
        | SwapPaneDir(_)
        | ToggleZoom
        | ReopenClosed
        | GoBack
        | GoForward => (4, "View"),
        CloseFile(..) | GoToLine(..) | OpenFileAt(..) => (10, "Files"),
        Checkpoint | Restore | TurnDiff | HeadDiff | Branch(_) | NewBranch(_) | Worktree(_)
        | DiscardChanges => (5, "Git"),
        Settings | SettingsSection(_) | SetNotify(_) | SetAutoAccept(_) | SetAutosave(_)
        | ToggleTheme | ReloadTheme | SetBackground(_) => (6, "Settings"),
        Project(_) | AddProject(_) => (7, "Project"),
        UseSkill(_) | ResumeSession(_) | Gray(_) => (8, "Gray"),
        PluginInstall(_) | PluginRemove(_) | PluginEnable(..) => (9, "Plugins"),
        OpenFile(_) | PreviewFile(_) | AttachImage(_) | RemoveAttachment(_) => (10, "Files"),
    }
}

pub(super) fn fuzzy(hay: &str, needle: &str) -> bool {
    if hay.contains(needle) {
        return true;
    }
    let mut it = hay.chars();
    needle
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|c| it.any(|h| h == c))
}

pub(super) fn path_score(path: &str, q: &str) -> Option<i32> {
    let q: String = q.chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let short = -(lower.len().min(200) as i32);
    if name == q || name.split('.').next() == Some(q.as_str()) {
        return Some(10_000 + short);
    }
    if name.starts_with(&q) {
        return Some(8_000 + short);
    }
    if name.contains(&q) {
        return Some(6_000 + short);
    }
    if let Some(at) = lower.find(&q) {
        let boundary = at == 0 || matches!(lower.as_bytes()[at - 1], b'/' | b'_' | b'-' | b'.');
        return Some(4_000 + if boundary { 500 } else { 0 } + short);
    }
    let hay: Vec<char> = lower.chars().collect();
    let qc: Vec<char> = q.chars().collect();
    let name_start = hay.len() - name.chars().count();
    let boundary = |i: usize| i == 0 || matches!(hay[i - 1], '/' | '_' | '-' | '.' | ' ');
    let mut best: Option<(usize, i32)> = None;
    for start in (0..hay.len()).filter(|&i| hay[i] == qc[0]) {
        let mut runs = 1;
        let mut bonus = if boundary(start) { 40 } else { 0 };
        let mut last = start;
        let mut ok = true;
        for &c in &qc[1..] {
            let pos = if hay.get(last + 1) == Some(&c) {
                last + 1
            } else {
                let next = (last + 1..hay.len()).filter(|&i| hay[i] == c);
                match next
                    .clone()
                    .find(|&i| boundary(i))
                    .or_else(|| next.clone().next())
                {
                    Some(p) => {
                        runs += 1;
                        if boundary(p) {
                            bonus += 40;
                        }
                        p
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            };
            if pos >= name_start {
                bonus += 10;
            }
            last = pos;
        }
        if ok && best.is_none_or(|(r, b)| runs < r || (runs == r && bonus > b)) {
            best = Some((runs, bonus));
        }
    }
    let (runs, bonus) = best?;
    let qlen = qc.len();
    if qlen >= 3 && runs > qlen.div_ceil(2) {
        return None;
    }
    Some(2_000 - runs as i32 * 100 + bonus + short)
}

pub(super) fn rank_paths(paths: Vec<String>, q: &str, limit: usize) -> Vec<String> {
    let mut scored: Vec<(i32, String)> = paths
        .into_iter()
        .filter_map(|p| path_score(&p, q).map(|s| (s, p)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.truncate(limit);
    scored.into_iter().map(|(_, p)| p).collect()
}

pub(super) fn provider_brand(provider: &str) -> Option<&'static str> {
    let p = provider.to_ascii_lowercase();
    let has = |f: &str| p.contains(f);
    Some(match () {
        _ if has("antigravity") => "icons/antigravity.svg",
        _ if has("claude") || has("anthropic") => "icons/claude.svg",
        _ if has("codex") => "icons/codex.svg",
        _ if has("openai") || has("chatgpt") => "icons/chatgpt.svg",
        _ if has("gemini") || has("google") => "icons/gemini.svg",
        _ if has("devin") => "icons/devin.svg",
        _ if has("deepseek") => "icons/deepseek.svg",
        _ if has("openrouter") => "icons/openrouter.svg",
        _ if has("ollama") => "icons/ollama.svg",
        _ if has("qwen") || has("dashscope") => "icons/qwen.svg",
        _ if has("grok") || has("xai") => "icons/grok.svg",
        _ if has("kimi") || has("moonshot") => "icons/kimi.svg",
        _ if has("zai") || has("zhipu") || has("glm") => "icons/zai.svg",
        _ if has("mistral") => "icons/mistral.svg",
        _ if has("meta") || has("llama") => "icons/meta.svg",
        _ if has("commandcode") => "icons/commandcode.svg",
        _ if has("opencode") => "icons/opencode.svg",
        _ if has("stepfun") || has("step-") => "icons/stepfun.svg",
        _ if has("cursor") => "icons/cursor.svg",
        _ if has("copilot") => "icons/copilot.svg",
        _ if has("github") => "icons/g/github.svg",
        _ if has("lmstudio") || has("lm-studio") => "icons/lmstudio.svg",
        _ if has("nous") => "icons/nous.svg",
        _ if has("muse") => "icons/muse.svg",
        _ if has("gmi") => "icons/gmi-cloud.svg",
        _ if p == "gray" => "icons/gray-logo.svg",
        _ if crate::provider::is_gray_provider(provider) => "icons/provider.svg",
        _ => return None,
    })
}

pub(super) fn provider_chip(
    id: impl Into<ElementId>,
    provider: &str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let t = cx.theme();
    let icon = match provider_brand(provider) {
        Some(path) => svg()
            .path(path.to_string())
            .size_3()
            .text_color(t.muted_foreground)
            .into_any_element(),
        None => Icon::new(GIcon::Bot).xsmall().into_any_element(),
    };
    chip(id, icon, label, cx)
}

pub(super) fn chip(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let t = cx.theme();
    h_flex()
        .id(id)
        .gap_1()
        .h(px(20.))
        .px(px(6.))
        .text_size(px(11.5))
        .text_color(t.muted_foreground)
        .cursor_pointer()
        .hover(|s| s.bg(t.foreground.opacity(0.06)).text_color(t.foreground))
        .active(|s| s.bg(t.foreground.opacity(0.10)))
        .child(icon)
        .child(label.into())
}

pub(super) fn rise(el: AnyElement, item: &Item, new: bool) -> AnyElement {
    if !new {
        return el;
    }
    motion::enter(
        v_flex().w_full().child(el),
        SharedString::from(format!("rise-{}", item_id(item))),
        motion::RISE_MS,
        -10.,
        motion::ease_out(),
    )
    .into_any_element()
}

pub(super) fn faint(t: &Theme, dark: f32) -> f32 {
    if t.mode.is_dark() {
        dark
    } else {
        dark.max(0.6)
    }
}

pub(super) fn key_hint(action: &dyn Action, cx: &App) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let binding = keymap.bindings_for_action(action).last()?;
    let ks = binding.keystrokes().first()?;
    Some(Kbd::format(ks.as_keystroke()))
}

pub(super) fn key_chip(keys: &str, t: &Theme, on_accent: bool) -> Div {
    let mut row = h_flex().gap_0p5().flex_none();
    for part in keys.split('+') {
        row = row.child(
            div()
                .min_w(px(18.))
                .px(px(5.))
                .bg(if on_accent {
                    t.primary_foreground.opacity(0.12)
                } else {
                    t.foreground.opacity(0.06)
                })
                .font_family(t.mono_font_family.clone())
                .text_size(px(11.))
                .text_center()
                .text_color(if on_accent {
                    t.primary_foreground
                } else {
                    t.primary
                })
                .child(part.to_string()),
        );
    }
    row
}

pub(super) fn hex(v: u32) -> Hsla {
    rgb(v).into()
}

#[derive(Default)]
pub(super) struct ThemeOverrides {
    dark: HashMap<String, u32>,
    light: HashMap<String, u32>,
}

impl ThemeOverrides {
    fn read() -> Result<Option<Self>, String> {
        use std::io::{ErrorKind, Read};

        const LIMIT: u64 = 65_536;
        const COLORS: &[&str] = &[
            "accent",
            "accent_ink",
            "signal",
            "background",
            "ink",
            "surface",
            "raised",
            "line",
            "muted",
        ];
        let path = crate::data_dir().join("theme.json");
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        if !meta.is_file() || meta.len() > LIMIT {
            return Err("Expected a file of at most 64 KiB.".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > LIMIT {
            return Err("File exceeds 64 KiB.".into());
        }
        let data: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid JSON at line {}, column {}.", e.line(), e.column()))?;
        let mut result = Self::default();
        for (mode, colors) in data
            .as_object()
            .ok_or("Expected an object with dark or light colors.")?
        {
            let palette = match mode.as_str() {
                "dark" => &mut result.dark,
                "light" => &mut result.light,
                _ => return Err("Only dark and light groups are supported.".into()),
            };
            let colors = colors
                .as_object()
                .ok_or_else(|| format!("{mode} must be an object."))?;
            for (name, value) in colors {
                if !COLORS.contains(&name.as_str()) {
                    return Err(format!("Unknown color in {mode}. Check the field names."));
                }
                let color = value
                    .as_str()
                    .and_then(|s| s.strip_prefix('#'))
                    .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|s| u32::from_str_radix(s, 16).ok())
                    .ok_or_else(|| format!("{mode}.{name} needs #RRGGBB."))?;
                palette.insert(name.clone(), color);
            }
        }
        Ok(Some(result))
    }
}

impl GrayApp {
    pub(super) fn reload_theme(&mut self, explicit: bool, cx: &mut App) {
        match ThemeOverrides::read() {
            Ok(Some(next)) => {
                self.theme_overrides = next;
                if explicit {
                    self.toast("Theme reloaded", false);
                }
            }
            Ok(None) if explicit => {
                let mode = if cx.theme().mode.is_dark() {
                    "dark"
                } else {
                    "light"
                };
                self.toast(
                    format!(r##"No theme.json. Try {{"{mode}":{{"accent":"#78B8A4"}}}}."##),
                    true,
                );
                return;
            }
            Ok(None) => {}
            Err(reason) => {
                self.toast(format!("theme.json: {reason}"), true);
                if explicit {
                    return;
                }
            }
        }
        let colors = if cx.theme().mode.is_dark() {
            &self.theme_overrides.dark
        } else {
            &self.theme_overrides.light
        };
        apply_palette(cx, colors);
    }
}

pub fn apply_brand(cx: &mut App) {
    apply_palette(cx, &HashMap::new());
}

fn apply_palette(cx: &mut App, palette: &HashMap<String, u32>) {
    let dark = cx.theme().mode.is_dark();
    let t = Theme::global_mut(cx);
    t.font_family = "Plus Jakarta Sans".into();
    t.mono_font_family = "CommitMono".into();
    t.font_size = px(14.);
    t.mono_font_size = px(12.5);
    t.radius = px(0.);
    t.radius_lg = px(0.);
    let color = |name: &str, default: u32| hex(palette.get(name).copied().unwrap_or(default));
    let accent = color("accent", 0xd4a373);
    let accent_ink = color("accent_ink", 0x000000);
    let hover = accent.blend(hex(0xffffff).opacity(0.22));
    let active = accent.blend(hex(0xffffff).opacity(0.40));
    t.primary = accent;
    t.primary_hover = hover;
    t.primary_active = active;
    t.ring = accent;
    t.caret = accent;
    t.button_primary = accent;
    t.button_primary_hover = hover;
    t.button_primary_active = active;
    t.danger = color("signal", 0xb7513f);
    t.warning = accent;
    t.primary_foreground = accent_ink;
    t.button_primary_foreground = accent_ink;
    let bg = color("background", if dark { 0x000000 } else { 0xf7f6f4 });
    let ink = color("ink", if dark { 0xeceae7 } else { 0x2b2a28 });
    let side = color("surface", if dark { 0x0b0b0d } else { 0xefeeeb });
    let pop = color("raised", if dark { 0x141417 } else { 0xfdfcfb });
    let line = color("line", if dark { 0x232329 } else { 0xd5d3cf });
    let a = [0.05, 0.06, 0.10, 0.12, if dark { 0.15 } else { 0.14 }];
    let solid = |f: f32| bg.blend(ink.opacity(f));
    t.background = bg;
    t.foreground = ink;
    t.muted = solid(a[1]);
    t.muted_foreground = color("muted", if dark { 0x8b8a86 } else { 0x696763 });
    t.border = line;
    t.input = ink.opacity(a[2] + 0.04);
    t.popover = pop;
    t.popover_foreground = ink;
    t.secondary = ink.opacity(a[1]);
    t.secondary_hover = ink.opacity(a[3]);
    t.secondary_active = ink.opacity(a[4]);
    t.secondary_foreground = ink;
    t.accent = ink.opacity(a[2]);
    t.accent_foreground = ink;
    t.sidebar = side;
    t.sidebar_foreground = ink;
    t.sidebar_border = line;
    t.sidebar_accent = ink.opacity(a[2]);
    t.sidebar_accent_foreground = ink;
    t.title_bar = bg;
    t.title_bar_border = line;
    t.status_bar = side;
    t.status_bar_border = line;
    t.list_hover = ink.opacity(a[0]);
    t.list_active = ink.opacity(a[2]);
    t.list_active_border = accent;
    t.tab_active = ink.opacity(a[2]);
    t.tab_active_foreground = ink;
    t.selection = accent.opacity(0.30);
    t.tokens = gpui_kit::component::ThemeTokens::from(&t.colors);
}
