use super::*;

pub(super) struct Geo {
    outer: Rect,
    pub(super) inner: Rect,
    rail_w: u16,
    pub(super) pane: Rect,
    detail_y: u16,
}

fn modal_h(term_h: u16) -> u16 {
    term_h.clamp(10, MODAL_MAX_H).min(term_h.saturating_sub(2))
}

pub(super) fn geo(area: Rect) -> Geo {
    let w = area.width.clamp(48, 84).min(area.width.saturating_sub(4));
    let h = modal_h(area.height);
    let outer = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    let inner = Rect::new(outer.x + 1, outer.y + 1, w - 2, h - 2);
    let rail_w = RAIL_W
        .min(inner.width * 2 / 5)
        .max(10)
        .min(inner.width.saturating_sub(6));
    let pane = Rect::new(
        inner.x + rail_w + 1,
        inner.y + 2,
        inner.width.saturating_sub(rail_w + 1),
        list_rows(inner.height) as u16,
    );
    let detail_y = inner.y + inner.height - if roomy(inner.height) { 3 } else { 2 };
    Geo {
        outer,
        inner,
        rail_w,
        pane,
        detail_y,
    }
}

pub(super) fn strip_rows(list_h: usize, lines: usize) -> usize {
    if lines == 0 {
        0
    } else {
        lines.min(list_h.saturating_sub(4)) + 1
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_scrollbar(
    frame: &mut Frame,
    x: u16,
    y: u16,
    h: usize,
    total: usize,
    top: usize,
    visible: usize,
    thumb: Color,
    track: Color,
) {
    if h == 0 || visible == 0 || total <= visible {
        return;
    }
    let thumb_len = (h * visible / total).max(1).min(h);
    let max_top = total.saturating_sub(visible);
    let start = (top.min(max_top) * (h - thumb_len))
        .checked_div(max_top)
        .unwrap_or(0);
    for i in 0..h {
        let (glyph, color) = if i >= start && i < start + thumb_len {
            ("┃", thumb)
        } else {
            ("│", track)
        };
        frame.render_widget(
            Paragraph::new(Span::styled(glyph, Style::default().fg(color))),
            Rect::new(x, y + i as u16, 1, 1),
        );
    }
}

fn fit_spans(spans: Vec<Span<'static>>, room: usize) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    for span in spans {
        let w = Span::width(&span);
        if used + w <= room {
            used += w;
            out.push(span);
            continue;
        }
        let left = room.saturating_sub(used);
        if left > 0 {
            out.push(Span::styled(fit_chars(&span.content, left), span.style));
        }
        break;
    }
    out
}

const RAIL_W: u16 = 24;

pub(super) struct PaneView<'a> {
    pub(super) rail: &'a [PaneProvider],
    pub(super) rows: &'a [RailRow],
    pub(super) open: bool,
    pub(super) rail_sel: usize,
    pub(super) rail_top: usize,
    pub(super) scoped: &'a Config,
    pub(super) saved: &'a SavedConfig,
    pub(super) efforts: &'a PaneEfforts,
    pub(super) models: &'a [(String, String)],
    pub(super) model_sel: usize,
    pub(super) model_top: usize,
    pub(super) focus: Focus,
    pub(super) filter: &'a str,
    pub(super) adoptable: bool,
    pub(super) fetch_failed: bool,
    pub(super) toggles: PickerToggles,
    pub(super) config: &'a Config,
    pub(super) confirm_remove: bool,
    pub(super) notice: Option<&'a str>,
    pub(super) logins: &'a super::super::logins::Logins,
    pub(super) strip_lines: &'a [Line<'static>],
    pub(super) strip_live: bool,
    pub(super) usage_plugin: Option<&'a str>,
    pub(super) pty: Option<&'a super::super::login_pty::PtyPane>,
    pub(super) portal: Option<&'a PortalBox>,
    pub(super) portal_in: bool,
    pub(super) adding: bool,
    pub(super) slot_sel: usize,
    pub(super) slot_parts: &'a Parts,
    pub(super) slot_effort: Option<&'a str>,
}

impl PaneView<'_> {
    pub(super) fn provider(&self) -> Option<&PaneProvider> {
        row_provider(self.rail, self.rows, self.rail_sel)
    }

    pub(super) fn highlighted(&self) -> Option<&(String, String)> {
        self.models
            .get(clamp_sel(self.model_sel, self.models.len()))
    }

    pub(super) fn shown(&self, id: &str) -> Option<&'static str> {
        self.provider()
            .and_then(|p| self.efforts.shown(self.scoped, self.saved, p, id))
    }
}

pub(super) enum PaneSection<'a> {
    None,
    Portal,
    Logins(&'a super::super::logins::Strip),
}

pub(super) fn pane_section<'a>(
    provider: Option<&PaneProvider>,
    strip: Option<&'a super::super::logins::Strip>,
    boxed: bool,
    portal_in: bool,
) -> PaneSection<'a> {
    if boxed {
        return PaneSection::None;
    }
    if let Some(st) = strip {
        return PaneSection::Logins(st);
    }
    match provider {
        Some(p) if portal_in && p.item.id == catalog::GRAY_PORTAL_ID => PaneSection::Portal,
        _ => PaneSection::None,
    }
}

pub(super) fn draw(frame: &mut Frame, bg: &BackgroundSnapshot, v: &PaneView) {
    let area = frame.area();
    if area.width < 24 || area.height < 10 {
        render_dimmed_background(frame, bg);
        let msg = if area.width >= 48 {
            " terminal too small for /models (need 24x10) "
        } else {
            " need 24x10 "
        };
        let w = (msg.chars().count() as u16).min(area.width);
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height / 2;
        frame.render_widget(Clear, Rect::new(x, y, w, 1));
        frame.render_widget(
            Paragraph::new(Span::styled(
                fit_chars(msg, w as usize),
                Style::default().fg(crate::theme::theme().text_bright),
            )),
            Rect::new(x, y, w, 1),
        );
        return;
    }
    render_dimmed_background(frame, bg);
    let t = crate::theme::theme();
    let fg = |c: Color| Style::default().fg(c);
    let bold = |c: Color| fg(c).add_modifier(Modifier::BOLD);
    let fill = |c: Color| Style::default().bg(c);
    let g = geo(area);
    let (outer, inner, rail_w, detail_y) = (g.outer, g.inner, g.rail_w, g.detail_y);
    frame.render_widget(Clear, outer);
    frame.render_widget(Paragraph::new("").style(fill(t.raised_bg)), outer);
    let list_h = g.pane.height as usize;
    let list_y = g.pane.y;
    let pane_x = g.pane.x;
    let pane_w = g.pane.width;
    let row = |x: u16, y: u16, w: u16| Rect::new(x, y, w, 1);
    let provider = v.provider();
    let highlighted = v.highlighted();
    let scope = provider.map_or("", |p| p.list_key.as_str());
    let comp_shape = highlighted.and_then(|(id, _)| {
        super::super::variants::row_shape(scope, id).filter(|sh| sh.is_composite())
    });
    let slot_bar_h = comp_shape
        .as_ref()
        .map(|sh| sh.slots.len() + 1)
        .unwrap_or(0)
        .min(list_h / 2);
    let strip_h = strip_rows(list_h.saturating_sub(slot_bar_h), v.strip_lines.len());
    let model_y = list_y + strip_h as u16;
    let model_h = list_h.saturating_sub(strip_h + slot_bar_h);

    let filter = if v.filter.is_empty() {
        vec![Span::styled("type to filter ", fg(t.text_faint))]
    } else {
        vec![
            Span::styled("filter ", fg(t.text_faint)),
            Span::styled(
                v.filter.to_string(),
                fg(t.text_bright).add_modifier(Modifier::UNDERLINED),
            ),
            Span::raw(" "),
        ]
    };
    let mut head = vec![Span::raw(" ")];
    if let Some(p) = provider {
        head.push(Span::styled(
            p.item.name.clone(),
            bold(if v.adoptable {
                t.text_bright
            } else {
                t.text_dim
            }),
        ));
    } else if v.rows.get(v.rail_sel) == Some(&RailRow::Group) {
        head.push(Span::styled(NOT_CONNECTED.to_string(), bold(t.text_dim)));
    }
    if provider.is_some_and(|p| p.install.is_some()) {
        head.push(Span::styled(" · not installed", fg(t.accent)));
    } else if !v.adoptable && provider.is_some() {
        head.push(Span::styled(" · not connected", fg(t.text_faint)));
    } else if let Some((id, name)) = highlighted {
        head.push(Span::styled(
            format!(" · {}", model_label(id, name)),
            fg(t.text_body),
        ));
        if !is_composite(scope, id)
            && let Some(eff) = v.shown(id)
        {
            head.push(Span::styled(
                format!(" · {}", effort_word(eff)),
                fg(t.text_body),
            ));
        }
        if v.toggles.fast {
            head.push(Span::styled(" · Fast", fg(t.accent)));
        }
    }
    let filter_w: usize = filter.iter().map(Span::width).sum();
    let head_w: usize = head.iter().map(Span::width).sum();
    let inner_w = inner.width as usize;
    let show_filter = !v.filter.is_empty() || head_w + filter_w < inner_w;
    let head_room = if show_filter {
        inner_w.saturating_sub(filter_w + 1)
    } else {
        inner_w
    };
    let head_line = if head_w > head_room {
        Line::from(fit_spans(head, head_room.max(1)))
    } else {
        Line::from(head)
    };
    frame.render_widget(
        Paragraph::new(head_line),
        row(inner.x, inner.y, inner.width),
    );
    if show_filter {
        frame.render_widget(
            Paragraph::new(Line::from(filter)).alignment(Alignment::Right),
            row(inner.x, inner.y, inner.width),
        );
    }

    let rail_scroll = v.rows.len() > list_h;
    let rail_room = (rail_w as usize).saturating_sub(usize::from(rail_scroll));
    for (r, kind) in v.rows.iter().enumerate().skip(v.rail_top).take(list_h) {
        let on = r == v.rail_sel;
        let lit = on && v.focus == Focus::Rail;
        let bar = match (lit, on) {
            (true, _) => fill(t.accent),
            (_, true) => fill(t.bezel_lo),
            _ => Style::default(),
        };
        let y = list_y + (r - v.rail_top) as u16;
        let RailRow::Provider(i) = *kind else {
            if *kind == RailRow::Spacer {
                continue;
            }
            let shown = v.rows[r + 1..]
                .iter()
                .take_while(|x| matches!(x, RailRow::Provider(_)))
                .count();
            let icon = if v.open || shown > 0 {
                " ▾ "
            } else {
                " ▸ "
            };
            let text = if lit {
                bold(t.on_selection)
            } else if on {
                bold(t.text_bright)
            } else {
                bold(t.text_body)
            };
            let total = group_count(v.rail).max(shown);
            let label = fit_chars(NOT_CONNECTED, rail_room.saturating_sub(3));
            let head_w = Span::raw(icon).width() + label.chars().count();
            let pos = enclosing_group(v.rows, v.rail_sel)
                .filter(|g| *g == r)
                .map(|g| v.rail_sel - g);
            let fits = |s: &str| head_w + s.chars().count() <= rail_room;
            let plain = format!(" {total}");
            let count = pos
                .map(|p| format!(" {p}/{total}"))
                .filter(|f| fits(f))
                .or_else(|| fits(&plain).then_some(plain))
                .unwrap_or_default();
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(icon, fg(if lit { t.on_selection } else { t.accent })),
                    Span::styled(label, text),
                    Span::styled(count, fg(if lit { t.on_selection } else { t.text_faint })),
                ]))
                .style(bar),
                row(inner.x, y, rail_w),
            );
            continue;
        };
        let p = &v.rail[i];
        let text = if lit {
            bold(t.on_selection)
        } else if on {
            bold(t.text_bright)
        } else {
            fg(if rail_available(p) {
                t.text_body
            } else {
                t.text_faint
            })
        };
        let in_group = enclosing_group(v.rows, r).is_some();
        let mark = Span::styled(
            if p.item.id == "custom" {
                " + "
            } else if p.install.is_some() {
                " ○ "
            } else if p.pending {
                " • "
            } else if rail_available(p) {
                " ✓ "
            } else {
                "   "
            },
            fg(if lit {
                t.on_selection
            } else if p.item.id == "custom" || p.pending {
                t.accent
            } else {
                t.success
            }),
        );
        let name_room = rail_room.saturating_sub(if in_group { 6 } else { 4 });
        let tag = p
            .installed
            .as_ref()
            .filter(|_| in_group)
            .and_then(|i| v.logins.rail_tag(i))
            .map(|tag| match tag {
                super::super::logins::Tag::Pct(pct) => {
                    (format!("{pct:.0}%"), super::super::logins::pct_color(pct))
                }
                super::super::logins::Tag::Loading(pct) => (
                    match pct {
                        Some(pct) => format!("{pct:.0}%…"),
                        None => "loading".to_string(),
                    },
                    t.text_faint,
                ),
                super::super::logins::Tag::Expired if name_room >= 13 + 1 + 6 => {
                    ("login expired".to_string(), super::super::logins::RED)
                }
                super::super::logins::Tag::Expired => {
                    ("expired".to_string(), super::super::logins::RED)
                }
            });
        let tag_w = tag.as_ref().map_or(0, |(s, _)| s.chars().count() + 1);
        let name = if p.item.id == "custom" {
            "Custom endpoint".to_string()
        } else {
            fit_chars(&p.item.name, name_room.saturating_sub(tag_w))
        };
        let mut spans = vec![mark];
        if in_group {
            spans.push(Span::raw(" "));
        }
        let used = spans.iter().map(Span::width).sum::<usize>() + name.chars().count();
        spans.push(Span::styled(name, text));
        if let Some((s, color)) = tag {
            let pad = (rail_w as usize).saturating_sub(used + tag_w);
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(
                s,
                fg(if lit { t.on_selection } else { color }),
            ));
        }
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(bar),
            row(inner.x, y, rail_w),
        );
    }

    if rail_scroll {
        draw_scrollbar(
            frame,
            inner.x + rail_w - 1,
            list_y,
            list_h,
            v.rows.len(),
            v.rail_top,
            list_h,
            t.accent,
            t.bezel_lo,
        );
    }

    if let Some(pty) = v.pty {
        pty.draw(frame, g.pane);
    } else if let Some(pb) = v.portal {
        let w = pane_w as usize;
        let mut lines = vec![
            Line::from(Span::styled(
                fit_chars(" Opened gray.alignment.id/account in your browser.", w),
                fg(t.text_body),
            )),
            Line::from(Span::styled(
                fit_chars(
                    " Sign in, choose Generate CLI login code, paste it below.",
                    w,
                ),
                fg(t.text_dim),
            )),
            Line::from(Span::styled(
                fit_chars(&format!(" {PORTAL_URL}"), w),
                fg(t.text_faint),
            )),
            Line::raw(""),
            Line::from(vec![
                Span::styled(" code  ", fg(t.text_dim)),
                Span::styled(
                    format!("{}▌", fit_chars(&pb.buf, w.saturating_sub(9))),
                    fg(t.text_bright),
                ),
            ]),
        ];
        if pb.busy {
            lines.push(Line::from(Span::styled(" signing in…", fg(t.text_faint))));
        } else if let Some(e) = &pb.error {
            lines.push(Line::from(Span::styled(
                fit_chars(&format!(" {e}"), w),
                fg(super::super::logins::RED),
            )));
        }
        frame.render_widget(Paragraph::new(lines), g.pane);
    } else if let Some(p) = provider {
        let shown = strip_h.saturating_sub(1);
        for (k, line) in v.strip_lines.iter().take(shown).enumerate() {
            frame.render_widget(
                Paragraph::new(line.clone()).style(line.style),
                row(pane_x, list_y + k as u16, pane_w),
            );
        }
        if strip_h > 0 {
            frame.render_widget(
                Paragraph::new(Span::styled(
                    "─".repeat(pane_w.saturating_sub(1) as usize),
                    fg(t.bezel_lo),
                )),
                row(pane_x, list_y + shown as u16, pane_w),
            );
        }
        if v.models.is_empty() {
            let on_group = v.rows.get(v.rail_sel) == Some(&RailRow::Group);
            let msg = if on_group && v.open {
                " ← to collapse"
            } else if on_group {
                " enter/→ to expand"
            } else {
                match (v.adoptable, v.filter.is_empty()) {
                    (false, _) if provider.is_some_and(|p| p.install.is_some()) => {
                        " enter to install"
                    }
                    (false, _) => " no models yet",
                    (true, true) if v.fetch_failed => " couldn't load models — enter to retry",
                    (true, true) => " fetching models…",
                    (true, false) => " no matches",
                }
            };
            frame.render_widget(
                Paragraph::new(Span::styled(msg, fg(t.text_faint))),
                row(pane_x, model_y, pane_w),
            );
        }
        let active = provider_is_active(p, v.config);
        let model_scroll = v.models.len() > model_h;
        for (m, (id, name)) in v.models.iter().enumerate().skip(v.model_top).take(model_h) {
            let sel = m == v.model_sel && v.focus == Focus::Models;
            let current = active && v.config.model.as_deref() == Some(id);
            let base = if sel {
                fill(t.accent)
            } else {
                Style::default()
            };
            let text = base.patch(if sel {
                bold(t.on_selection)
            } else if current {
                fg(t.text_bright)
            } else {
                fg(t.text_body)
            });
            let full_label = model_label(id, name);
            let avail = (pane_w as usize).saturating_sub(3 + usize::from(model_scroll));
            let min_name = full_label.chars().count().min(12).min(avail);
            let suffix = if is_composite(scope, id) {
                vec![Span::styled(
                    "▸ ",
                    fg(if sel { t.on_selection } else { t.text_dim }),
                )]
            } else {
                let meter = v
                    .efforts
                    .shown(v.scoped, v.saved, p, id)
                    .map(|eff| meter_spans(&row_levels(scope, id, false, &Parts::new()), eff, sel))
                    .unwrap_or_default();
                let meter_w: usize = meter.iter().map(Span::width).sum();
                if meter_w + min_name > avail {
                    Vec::new()
                } else {
                    meter
                }
            };
            let suffix_w: usize = suffix.iter().map(Span::width).sum();
            let name_w = avail.saturating_sub(suffix_w);
            let label = fit_chars(full_label, name_w);
            let mut spans = vec![Span::styled(
                if current { " ✓ " } else { "   " },
                fg(if sel { t.on_selection } else { t.success }),
            )];
            spans.extend(crate::repl::picker::underline_match(&label, v.filter, text));
            spans.push(Span::raw(
                " ".repeat(name_w.saturating_sub(label.chars().count())),
            ));
            spans.extend(suffix);
            frame.render_widget(
                Paragraph::new(Line::from(spans)).style(base),
                row(pane_x, model_y + (m - v.model_top) as u16, pane_w),
            );
        }
        if model_scroll {
            draw_scrollbar(
                frame,
                pane_x + pane_w - 1,
                model_y,
                model_h,
                v.models.len(),
                v.model_top,
                model_h,
                t.accent,
                t.bezel_lo,
            );
        }
        if let (Some((cid, _)), Some(shape)) = (highlighted, comp_shape.as_ref())
            && slot_bar_h > 1
        {
            let bar_y = model_y + model_h as u16;
            frame.render_widget(
                Paragraph::new(Span::styled(
                    "─".repeat(pane_w.saturating_sub(1) as usize),
                    fg(t.bezel_lo),
                )),
                row(pane_x, bar_y, pane_w),
            );
            let levels = row_levels(scope, cid, v.toggles.fast, v.slot_parts);
            let cur_eff = levels
                .iter()
                .copied()
                .find(|&l| Some(l) == v.slot_effort)
                .or_else(|| levels.first().copied());
            let opt_w = shape
                .slots
                .iter()
                .flat_map(|s| &s.options)
                .map(|o| o.name.chars().count())
                .max()
                .unwrap_or(10)
                .clamp(10, 20);
            for (si, slot) in shape.slots.iter().enumerate().take(slot_bar_h - 1) {
                let active_row = v.focus == Focus::Slots && si == v.slot_sel;
                let picked_id = v.slot_parts.get(&slot.key).map(String::as_str);
                let opt_idx = picked_id
                    .and_then(|oid| slot.options.iter().position(|o| o.id == oid))
                    .unwrap_or(0);
                let opt_name = slot
                    .options
                    .get(opt_idx)
                    .map(|o| o.name.as_str())
                    .unwrap_or("—");
                let padded_opt = format!("{:<width$}", fit_chars(opt_name, opt_w), width = opt_w);
                let total_opts = slot.options.len().max(1);
                let mut spans = vec![
                    Span::styled(
                        if active_row { " ▸ " } else { "   " },
                        fg(if active_row { t.accent } else { t.text_dim }),
                    ),
                    Span::styled(
                        format!("{:<10}", fit_chars(&slot.label, 10)),
                        if active_row {
                            bold(t.text_bright)
                        } else {
                            fg(t.text_dim)
                        },
                    ),
                ];
                if active_row {
                    spans.push(Span::styled("◀ ", fg(t.accent)));
                    spans.push(Span::styled(padded_opt, bold(t.accent)));
                    spans.push(Span::styled(" ▶", fg(t.accent)));
                } else {
                    spans.push(Span::styled(format!("  {padded_opt}  "), fg(t.text_body)));
                }
                spans.push(Span::styled(
                    format!("  {} of {}", opt_idx + 1, total_opts),
                    fg(t.text_faint),
                ));
                if si == 0
                    && let Some(eff) = cur_eff
                    && levels.len() > 1
                {
                    let meter = meter_spans(&levels, eff, false);
                    let used: usize = spans.iter().map(Span::width).sum();
                    let meter_w: usize = meter.iter().map(Span::width).sum();
                    let pad = (pane_w as usize).saturating_sub(used + meter_w).max(2);
                    spans.push(Span::raw(" ".repeat(pad)));
                    spans.extend(meter);
                }
                frame.render_widget(
                    Paragraph::new(Line::from(spans)),
                    row(pane_x, bar_y + 1 + si as u16, pane_w),
                );
            }
        }
    }

    let dim = |s: String| Span::styled(s, fg(t.text_dim));
    let mut detail = vec![Span::raw(" ")];
    match highlighted {
        _ if v.confirm_remove => {
            if let Some(p) = provider {
                detail.extend([
                    dim("Remove ".into()),
                    Span::styled(p.item.name.clone(), bold(t.text_bright)),
                    dim("? its saved credential is deleted".into()),
                ]);
            }
        }
        _ if v.notice.is_some() => detail.extend(v.notice.map(|n| dim(n.to_string()))),
        _ if v.usage_plugin.is_some_and(|p| v.logins.refreshing(p)) => {
            detail.push(dim("refreshing usage…".into()))
        }
        _ if provider.is_some_and(|p| p.install.is_some()) => {
            detail.push(dim("not installed — enter to install".into()))
        }
        _ if v.rows.get(v.rail_sel) == Some(&RailRow::Group) => detail.push(dim(if v.open {
            "← to collapse".into()
        } else {
            "enter/→ to expand".into()
        })),
        _ if !v.adoptable => detail.push(dim("enter to sign in".into())),
        _ if v.fetch_failed => {
            if let Some(p) = provider {
                detail.push(Span::styled(
                    format!(
                        "couldn't load models from {} — check the URL or key",
                        p.item.base_url
                    ),
                    fg(crate::theme::theme().error),
                ));
            }
        }
        Some((id, _)) if is_composite(scope, id) => detail.push(dim(if v.focus == Focus::Slots {
            "←→ change slot · tab effort · enter select".into()
        } else {
            "enter edits slots · ←→ quick-cycle".into()
        })),
        Some((id, _)) => {
            let mut parts: Vec<Vec<Span>> = Vec::new();
            if let Some(c) = known_context(id) {
                parts.push(vec![
                    dim("Context ".into()),
                    Span::styled(
                        super::super::context::format_context_length(c),
                        fg(t.text_body),
                    ),
                ]);
            }
            if fast_wire(scope, id, v.shown(id), v.models, &Parts::new()).is_some() {
                parts.push(vec![
                    dim("Fast ".into()),
                    if v.toggles.fast {
                        Span::styled("on", fg(t.accent))
                    } else {
                        Span::styled("off", fg(t.text_body))
                    },
                ]);
            }
            if !v.toggles.show_reasoning {
                parts.push(vec![
                    dim("Reasoning ".into()),
                    Span::styled("hidden", fg(t.text_body)),
                ]);
            }
            if let Some(r) = super::super::context::get_model_rate(id) {
                let used: usize =
                    parts.iter().flatten().map(Span::width).sum::<usize>() + parts.len() * 3;
                let room = (inner.width as usize).saturating_sub(used + 2);
                parts.push(vec![dim(rate_text(&r, room))]);
            }
            for (i, part) in parts.into_iter().enumerate() {
                if i > 0 {
                    detail.push(Span::styled(" · ", fg(t.text_faint)));
                }
                detail.extend(part);
            }
        }
        None => {}
    }
    frame.render_widget(
        Paragraph::new(Line::from(detail)),
        row(inner.x, detail_y, inner.width),
    );

    let has_effort = highlighted.is_some_and(|(id, _)| v.shown(id).is_some());
    let has_fast = highlighted.is_some_and(|(id, _)| {
        v.toggles.fast || fast_wire(scope, id, v.shown(id), v.models, &Parts::new()).is_some()
    });
    let on_group = v.rows.get(v.rail_sel) == Some(&RailRow::Group);
    let enter = if on_group {
        if v.open { "collapse" } else { "expand" }
    } else {
        match (v.adoptable, v.focus) {
            (false, _) if provider.is_some_and(|p| p.install.is_some()) => "install",
            (false, _) => "sign in",
            _ if v.fetch_failed && v.models.is_empty() => "retry",
            (true, Focus::Rail) => "open",
            (true, Focus::Models | Focus::Logins | Focus::Slots) => "select",
        }
    };
    let has_strip = v.strip_live;
    let portal_row = provider.is_some_and(|p| p.item.id == catalog::GRAY_PORTAL_ID);
    let keys = if let Some(pty) = v.pty {
        let mut keys = if pty.exited() {
            vec![("enter", "return", true), ("F2", "details", true)]
        } else {
            vec![("esc", "cancel", true), ("F2", "details", true)]
        };
        if !pty.exited() && pty.link().is_some() {
            keys.insert(0, ("ctrl+o", "open link", true));
        }
        keys
    } else if v.portal.is_some() {
        vec![("enter", "sign in", true), ("esc", "cancel", true)]
    } else if v.adding {
        vec![("enter", "add login", true), ("esc", "cancel", true)]
    } else if v.confirm_remove {
        vec![("enter", "remove", true), ("esc", "cancel", true)]
    } else if v.focus == Focus::Slots {
        vec![
            ("↑↓", "slot", true),
            ("←→", "model", true),
            ("tab", "effort", true),
            ("enter", "select", true),
            ("esc", "back", true),
        ]
    } else if v.focus == Focus::Logins {
        let mut keys = vec![
            ("↑↓", "move", true),
            ("tab", "models", true),
            ("a", "add", true),
            ("p", "pin", true),
            ("c", "unpin", true),
            ("d", "remove", true),
            ("s", "strategy", true),
        ];
        if v.usage_plugin.is_some() {
            keys.push(("r", "refresh", true));
        }
        keys.push(("esc", "back", true));
        keys
    } else {
        let mut keys = vec![
            ("↑↓", "move", true),
            ("⇧↑↓", "provider", true),
            ("←→", "effort", has_effort),
        ];
        if has_strip {
            keys.push(("tab", "logins", true));
        }
        keys.push(("^f", "fast", has_fast));
        keys.push(("^r", "reasoning", true));
        keys.push(("enter", enter, true));
        if portal_row && v.portal_in {
            keys.push(("L", "log out", true));
        }
        if provider.is_some_and(|p| p.removable) {
            keys.push(("del", "remove", true));
        }
        keys.push(("esc", "close", true));
        keys
    };
    let footer = crate::repl::picker::key_hints(
        keys,
        &["←→", "^f", "del", "tab", "r", "c", "^r", "⇧↑↓", "↑↓"],
        inner.width as usize,
    );
    frame.render_widget(
        Paragraph::new(footer),
        row(inner.x, inner.y + inner.height - 1, inner.width),
    );
}

fn roomy(inner_h: u16) -> bool {
    inner_h >= 12
}

fn list_rows(inner_h: u16) -> usize {
    inner_h.saturating_sub(if roomy(inner_h) { 6 } else { 5 }) as usize
}

pub(super) fn list_height(term_h: u16) -> usize {
    list_rows(modal_h(term_h).saturating_sub(2))
}

pub(super) fn clamp_sel(sel: usize, len: usize) -> usize {
    sel.min(len.saturating_sub(1))
}
