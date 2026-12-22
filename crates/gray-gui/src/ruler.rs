use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::*;

use crate::app::Gray;
use crate::theme::Ink;

pub const RULER: f32 = 160.;
pub const RULER_NARROW: f32 = 56.;

pub type At = (usize, usize);
pub type Spots = Rc<RefCell<HashMap<At, f32>>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Quiet,
    Done,
    Prompt,
    Running,
    Waiting,
    Failed,
}

#[derive(Clone)]
pub struct Mark {
    pub at: At,
    pub state: State,
    pub ms: u64,
    pub lines: usize,
    pub label: SharedString,
}

struct Tick {
    mark: Mark,
    members: Vec<At>,
    y: f32,
    tall: f32,
    wide: f32,
    named: bool,
}

pub fn fold_height(steps: usize) -> f32 {
    (steps as f32 * 6. + 8.).min(248.)
}

impl Mark {
    fn weight(&self) -> (u8, u64) {
        match self.state {
            State::Running | State::Waiting => (5, self.ms),
            State::Failed => (4, self.ms),
            State::Prompt => (3, 0),
            _ if self.lines > 0 => (2, self.lines as u64),
            State::Done => (1, self.ms),
            State::Quiet => (0, self.ms),
        }
    }

    fn tall(&self) -> f32 {
        if self.state == State::Waiting {
            return 10.;
        }
        if self.lines == 0 {
            return 3.;
        }
        (3. + 2.2 * (1. + self.lines as f32 / 8.).log2())
            .min(14.)
            .round()
    }

    fn wide(&self) -> f32 {
        match self.state {
            State::Prompt => 64.,
            State::Waiting => 40.,
            _ => {
                let seconds = self.ms as f32 / 1000.;
                6. + 58. * (seconds.ln_1p() / 601_f32.ln()).min(1.)
            }
        }
    }
}

fn tick(mark: Mark, members: Vec<At>, y: f32, most: f32) -> Tick {
    Tick {
        tall: mark.tall().min(most).max(3.),
        wide: mark.wide(),
        named: false,
        mark,
        members,
        y,
    }
}

fn stack(marks: &[Mark], height: f32) -> Vec<Tick> {
    let room = (height - 8.).max(4.);
    let steps = marks.len();
    let bins = if steps as f32 * 4. > room {
        ((room / 4.) as usize).clamp(1, steps)
    } else {
        steps
    };
    let pitch = (room / bins as f32).clamp(4., 20.);
    let mut ticks: Vec<Tick> = (0..bins)
        .filter_map(|bin| {
            let group = &marks[bin * steps / bins..(bin + 1) * steps / bins];
            let mut lead = group.iter().max_by_key(|m| m.weight())?.clone();
            lead.ms = group.iter().map(|m| m.ms).sum();
            let y = (bin as f32 + 0.5) * pitch + 4.;
            let members = group.iter().map(|m| m.at).collect();
            Some(tick(lead, members, y, pitch - 1.))
        })
        .collect();
    let mut order: Vec<usize> = (0..ticks.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(ticks[*i].mark.weight()));
    let mut named: Vec<(f32, SharedString)> = Vec::new();
    for i in order {
        let (mark, y) = (&ticks[i].mark, ticks[i].y);
        let slight = mark.state == State::Quiet || mark.state == State::Done && mark.ms < 10_000;
        let crowded = named.iter().any(|(at, label)| {
            let away = (at - y).abs();
            away < 15. || (*label == mark.label && away < 60.)
        });
        if mark.label.is_empty() || crowded || (pitch < 14. && slight && mark.lines == 0) {
            continue;
        }
        named.push((y, mark.label.clone()));
        ticks[i].named = true;
    }
    ticks
}

pub enum Spread {
    Line(f32),
    Fold,
}

pub fn ruler(
    marks: Vec<Mark>,
    spread: Spread,
    narrow: bool,
    ink: &Ink,
    spots: Spots,
    gray: WeakEntity<Gray>,
) -> impl IntoElement {
    let (text, mute, quiet) = (ink.text, ink.mute, ink.tick);
    let (accent, accent_text, del, frame) = (ink.accent, ink.accent_text, ink.del, ink.frame);
    let (font_size, line) = (ink.size(11.), ink.size(16.));
    let face = font(ink.mono.clone());
    canvas(
        move |bounds, window, _| {
            let ticks = match spread {
                Spread::Line(y) => marks
                    .into_iter()
                    .map(|m| {
                        let at = m.at;
                        tick(m, vec![at], y, 14.)
                    })
                    .collect(),
                Spread::Fold => stack(&marks, bounds.size.height.into()),
            };
            let mut spots = spots.borrow_mut();
            for tick in &ticks {
                for at in &tick.members {
                    spots.insert(*at, f32::from(bounds.top()) + tick.y);
                }
            }
            (ticks, window.insert_hitbox(bounds, HitboxBehavior::Normal))
        },
        move |bounds, (ticks, hitbox), window, cx| {
            let scale = if narrow { 0.66 } else { 1. };
            let mut lefts: Vec<(f32, f32)> = Vec::new();
            for tick in &ticks {
                let color = match tick.mark.state {
                    State::Quiet => quiet,
                    State::Done | State::Prompt => text,
                    State::Running | State::Waiting => accent,
                    State::Failed => del,
                };
                let wide = tick.wide * scale;
                lefts.push((tick.y, wide));
                let top = bounds.top() + px(tick.y - tick.tall / 2.);
                let round = px((tick.tall / 2.).min(3.));
                let bar = |from: f32, wide: f32, end: bool| {
                    let mut quad = fill(
                        Bounds::new(
                            point(bounds.right() - px(from), top),
                            size(px(wide), px(tick.tall)),
                        ),
                        color,
                    );
                    quad.corner_radii.top_left = round;
                    quad.corner_radii.bottom_left = round;
                    if !end {
                        quad.corner_radii.top_right = round;
                        quad.corner_radii.bottom_right = round;
                    }
                    quad
                };
                match tick.mark.state {
                    State::Failed if wide > 12. => {
                        let near = (wide - 4.) * 0.35;
                        window.paint_quad(bar(wide, wide - 4. - near, false));
                        window.paint_quad(bar(near, near, true));
                    }
                    State::Waiting => {
                        let mut hollow = bar(wide, wide, true);
                        hollow.background = frame.into();
                        hollow.border_color = accent;
                        hollow.border_widths = Edges {
                            top: px(2.),
                            left: px(2.),
                            bottom: px(2.),
                            right: px(0.),
                        };
                        window.paint_quad(hollow);
                    }
                    _ => window.paint_quad(bar(wide, wide, true)),
                }
            }
            for tick in ticks.iter().filter(|t| t.named && !narrow) {
                let reach = lefts
                    .iter()
                    .filter(|(y, _)| (y - tick.y).abs() < 9.)
                    .map(|(_, wide)| *wide)
                    .fold(0., f32::max);
                let color = match tick.mark.state {
                    State::Failed => del,
                    State::Running | State::Waiting => accent_text,
                    _ => mute,
                };
                let shape = |words: SharedString, window: &mut Window| {
                    let run = TextRun {
                        len: words.len(),
                        font: face.clone(),
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    window
                        .text_system()
                        .shape_line(words, font_size, &[run], None)
                };
                let most = px((RULER - reach - 12.).min(84.));
                let mut words = tick.mark.label.clone();
                let mut shaped = shape(words.clone(), window);
                while shaped.width > most && words.chars().count() > 2 {
                    let short: String = words
                        .trim_end_matches('…')
                        .chars()
                        .take(words.trim_end_matches('…').chars().count() - 1)
                        .collect();
                    words = format!("{}…", short.trim_end()).into();
                    shaped = shape(words.clone(), window);
                }
                let left = bounds.right() - px(reach + 8.) - shaped.width;
                let top = bounds.top() + px(tick.y) - line / 2.;
                let _ = shaped.paint(point(left, top), line, TextAlign::Left, None, window, cx);
            }
            let near = Rc::new(ticks.iter().map(|t| (t.y, t.mark.at)).collect::<Vec<_>>());
            let find = {
                let (near, top) = (near.clone(), f32::from(bounds.top()));
                move |y: Pixels| {
                    let y = f32::from(y) - top;
                    near.iter()
                        .min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs()))
                        .filter(|t| (t.0 - y).abs() < 12.)
                        .map(|t| t.1)
                }
            };
            let ours: Vec<At> = near.iter().map(|t| t.1).collect();
            let edge = bounds.right() - px(96.);
            window.on_mouse_event({
                let (gray, find, hitbox) = (gray.clone(), find.clone(), hitbox.clone());
                move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let inside = hitbox.is_hovered(window) && ev.position.x > edge;
                    let at = inside.then(|| find(ev.position.y)).flatten();
                    let _ = gray.update(cx, |gray, cx| {
                        let mine = gray.hover.is_some_and(|h| ours.contains(&h));
                        if at != gray.hover && (at.is_some() || mine) {
                            gray.hover = at;
                            cx.notify();
                        }
                    });
                }
            });
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                let pressed = phase == DispatchPhase::Bubble && ev.button == MouseButton::Left;
                if !pressed || !hitbox.is_hovered(window) || ev.position.x < edge {
                    return;
                }
                if let Some(at) = find(ev.position.y) {
                    cx.stop_propagation();
                    let _ = gray.update(cx, |gray, cx| gray.open_tick(at, cx));
                }
            });
        },
    )
    .size_full()
}
