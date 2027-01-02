use std::cell::Cell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Gray, complain, home};
use crate::art::icons::GIcon;
use crate::chat::flash;
use crate::config::prefs::Prefs;
use crate::look::theme::{Ink, px, scale};
use crate::view::choice;

const KEY: &str = "loupe";
const TRACK: f32 = 176.;
const KNOB: f32 = 12.;
const FINEST: f32 = 1200.;
const DIALS: [(&str, f32, f32); 3] = [
    ("Zoom", 1.5, 12.),
    ("Lens size", 100., 600.),
    ("Zoom speed", 0.25, 4.),
];

pub type Tracks = [Rc<Cell<Bounds<Pixels>>>; 3];

#[derive(Clone, Copy, PartialEq)]
pub struct Loupe {
    pub square: bool,
    pub nearest: bool,
    dials: [f32; 3],
}

struct Turning(usize);

impl Loupe {
    pub fn load(prefs: &Prefs) -> Self {
        let saved = prefs.all.get(KEY).cloned().unwrap_or(Value::Null);
        let dial = |at: usize, key: &str, usual: f32| {
            let value = saved[key].as_f64().map_or(usual, |v| v as f32);
            value.clamp(DIALS[at].1, DIALS[at].2)
        };
        Self {
            square: saved["square"] == true,
            nearest: saved["nearest"] == true,
            dials: [
                dial(0, "zoom", 2.5),
                dial(1, "size", 220.),
                dial(2, "speed", 1.),
            ],
        }
    }

    pub fn save(self, prefs: &mut Prefs) -> Result<(), String> {
        let [zoom, size, speed] = self.dials;
        let all = json!({
            "square": self.square,
            "nearest": self.nearest,
            "zoom": zoom,
            "size": size,
            "speed": speed,
        });
        prefs.set(&[KEY], Some(all))
    }

    pub fn power(self) -> f32 {
        self.dials[0]
    }

    pub fn size(self) -> f32 {
        self.dials[1]
    }

    pub fn speed(self) -> f32 {
        self.dials[2]
    }

    fn dial(&mut self, at: usize, value: f32) {
        self.dials[at] = value.clamp(DIALS[at].1, DIALS[at].2);
    }

    pub fn stretch(&mut self, at: usize, by: f32) {
        self.dial(at, self.dials[at] * by);
    }
}

pub fn magnified(
    picture: &RenderImage,
    middle: (f32, f32),
    shown: f32,
    across: f32,
    loupe: Loupe,
) -> Option<Arc<RenderImage>> {
    let size = picture.size(0);
    let (wide, tall) = (size.width.0, size.height.0);
    let bytes = picture.as_bytes(0)?;
    if wide < 1 || tall < 1 {
        return None;
    }
    let side = across.min(FINEST).round().max(1.);
    let step = wide as f32 / shown / loupe.power() * (loupe.size() / side);
    let at = |x: i32, y: i32| -> [f32; 3] {
        if x < 0 || y < 0 || x >= wide || y >= tall {
            return [0.; 3];
        }
        let from = (y as usize * wide as usize + x as usize) * 4;
        let solid = f32::from(bytes[from + 3]) / 255.;
        [0, 1, 2].map(|c| f32::from(bytes[from + c]) * solid)
    };
    let side = side as u32;
    let drawn = image::RgbaImage::from_fn(side, side, |x, y| {
        let along = |n: u32| (n as f32 + 0.5 - side as f32 / 2.) * step;
        let x = middle.0 * wide as f32 + along(x);
        let y = middle.1 * tall as f32 + along(y);
        let [b, g, r] = if loupe.nearest {
            at(x.floor() as i32, y.floor() as i32)
        } else {
            let (x, y) = (x - 0.5, y - 0.5);
            let (left, top) = (x.floor(), y.floor());
            let (dx, dy) = (x - left, y - top);
            let (left, top) = (left as i32, top as i32);
            let near = [
                (at(left, top), (1. - dx) * (1. - dy)),
                (at(left + 1, top), dx * (1. - dy)),
                (at(left, top + 1), (1. - dx) * dy),
                (at(left + 1, top + 1), dx * dy),
            ];
            [0, 1, 2].map(|c| near.iter().map(|(color, much)| color[c] * much).sum())
        };
        image::Rgba([b as u8, g as u8, r as u8, 255])
    });
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(drawn)])))
}

fn as_png(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if image::guess_format(&bytes).is_ok_and(|kind| kind == image::ImageFormat::Png) {
        return Ok(bytes);
    }
    let picture = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let mut png = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}

fn hand_over(png: &[u8]) -> Result<(), String> {
    let (tool, args): (&str, &[&str]) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        ("wl-copy", &["--type", "image/png"])
    } else {
        (
            "xclip",
            &["-selection", "clipboard", "-t", "image/png", "-i"],
        )
    };
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| format!("Copying a picture needs {tool}, which is not installed."))?;
    let sent = child.stdin.take().map(|mut pipe| pipe.write_all(png));
    let done = child.wait().map_err(|e| e.to_string())?;
    match sent {
        Some(Ok(())) if done.success() => Ok(()),
        _ => Err(format!("{tool} could not copy the picture.")),
    }
}

fn copy_picture(path: PathBuf, window: &mut Window, cx: &mut Context<Gray>) {
    let own = cfg!(any(target_os = "macos", target_os = "windows"));
    let work = cx.background_spawn(async move {
        let png = as_png(&path)?;
        if !own {
            hand_over(&png)?;
        }
        Ok::<_, String>(png)
    });
    cx.spawn_in(window, async move |this, cx| {
        let done = work.await;
        let _ = this.update_in(cx, |_, window, cx| match done {
            Ok(png) => {
                if own {
                    let picture = Image::from_bytes(ImageFormat::Png, png);
                    cx.write_to_clipboard(ClipboardItem::new_image(&picture));
                }
                flash::show("Copied", cx);
            }
            Err(e) => complain(e, window, cx),
        });
    })
    .detach();
}

fn save_picture(path: PathBuf, window: &mut Window, cx: &mut Context<Gray>) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let picked = cx.prompt_for_new_path(&home(), name.as_deref());
    cx.spawn_in(window, async move |this, cx| {
        let done = match picked.await {
            Ok(Ok(Some(to))) => {
                cx.background_spawn(async move {
                    let same = to.canonicalize().ok() == path.canonicalize().ok();
                    if to.exists() && same {
                        return Ok(());
                    }
                    std::fs::copy(&path, &to)
                        .map(|_| ())
                        .map_err(|e| format!("The picture could not be saved: {e}"))
                })
                .await
            }
            Ok(Err(_)) => Err("The file chooser could not be opened.".to_string()),
            _ => return,
        };
        let _ = this.update_in(cx, |_, window, cx| match done {
            Ok(()) => flash::show("Saved", cx),
            Err(e) => complain(e, window, cx),
        });
    })
    .detach();
}

pub fn picture_buttons(group: SharedString, path: &Path, ink: &Ink, cx: &mut Context<Gray>) -> Div {
    let button = |name: &'static str,
                  icon: GIcon,
                  what: fn(PathBuf, &mut Window, &mut Context<Gray>),
                  cx: &mut Context<Gray>| {
        let path = path.to_path_buf();
        Button::new(SharedString::from(format!("{group}-{name}")))
            .ghost()
            .xsmall()
            .child(Icon::new(icon).size(px(14.)).text_color(ink.text))
            .tooltip(name)
            .on_click(cx.listener(move |_, _, window, cx| {
                cx.stop_propagation();
                what(path.clone(), window, cx)
            }))
    };
    let copy = button("Copy image", GIcon::Copy, copy_picture, cx);
    let save = button("Save image", GIcon::Download, save_picture, cx);
    h_flex()
        .absolute()
        .top(px(6.))
        .right(px(6.))
        .gap(px(2.))
        .p(px(2.))
        .rounded(ink.round)
        .bg(ink.frame)
        .invisible()
        .group_hover(group, |s| s.visible())
        .child(copy)
        .child(save)
}

pub fn picture_menu<E: ParentElement + InteractiveElement + IntoElement + Styled + 'static>(
    on: E,
    path: PathBuf,
    cx: &mut Context<Gray>,
) -> ContextMenu<E> {
    let me = cx.weak_entity();
    on.context_menu(move |menu, _, _| {
        let act = |name: &'static str, what: fn(PathBuf, &mut Window, &mut Context<Gray>)| {
            let (me, path) = (me.clone(), path.clone());
            PopupMenuItem::new(name).on_click(move |_, window, cx| {
                let _ = me.update(cx, |_, cx| what(path.clone(), window, cx));
            })
        };
        menu.item(act("Copy image", copy_picture))
            .item(act("Save image", save_picture))
            .separator()
            .item(act("Copy file path", |path, _, cx| {
                flash::copy(path.to_string_lossy().into_owned(), cx)
            }))
            .item(choice(
                &me,
                "Open in another app",
                Act::Reveal(path.clone()),
            ))
    })
}

impl Gray {
    fn dialled(&mut self, at: usize, x: Pixels, cx: &mut Context<Self>) {
        let Some(lens) = &mut self.lens else { return };
        let track = lens.tracks[at].get();
        let knob = KNOB * scale();
        let travel = (f32::from(track.size.width) - knob).max(1.);
        let along = (f32::from(x - track.left()) - knob / 2.).clamp(0., travel) / travel;
        let (_, least, most) = DIALS[at];
        lens.loupe.dial(at, least + along * (most - least));
        cx.notify();
    }

    fn dial_row(&self, at: usize, loupe: Loupe, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let (title, least, most) = DIALS[at];
        let value = loupe.dials[at];
        let left = (value - least) / (most - least) * (TRACK - KNOB);
        let track = self.lens.as_ref().map(|lens| lens.tracks[at].clone());
        v_flex()
            .px(px(8.))
            .py(px(4.))
            .child(
                h_flex().justify_between().child(title).child(
                    div()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(match at {
                            1 => format!("{value:.0}"),
                            _ => format!("{value:.1}×"),
                        }),
                ),
            )
            .child(
                div()
                    .id(title)
                    .role(Role::Slider)
                    .aria_label(title)
                    .aria_value(format!("{value:.1}"))
                    .relative()
                    .w(px(TRACK))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                if let Some(track) = track {
                                    track.set(bounds);
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(3.))
                            .rounded_full()
                            .bg(ink.mute.opacity(0.4)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px((20. - KNOB) / 2.))
                            .left(px(left))
                            .size(px(KNOB))
                            .rounded_full()
                            .bg(ink.text),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.dialled(at, event.position.x, cx)
                        }),
                    )
                    .on_drag(Turning(at), |_, _, _, cx| cx.new(|_| Empty))
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<Turning>, _, cx| {
                            if event.drag(cx).0 == at {
                                this.dialled(at, event.event.position.x, cx);
                            }
                        },
                    )),
            )
    }

    pub fn loupe_menu(
        &self,
        at: Point<Pixels>,
        path: PathBuf,
        loupe: Loupe,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = |name: &'static str| {
            h_flex()
                .id(name)
                .h(ink.row(28.))
                .px(px(8.))
                .justify_between()
                .rounded(ink.round)
                .cursor_pointer()
                .hover(|s| s.bg(ink.hover))
                .child(name)
        };
        let rule = || div().my(px(4.)).h(px(1.)).bg(ink.line);
        let act =
            |name, what: fn(PathBuf, &mut Window, &mut Context<Self>), cx: &mut Context<Self>| {
                let path = path.clone();
                row(name).on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(lens) = &mut this.lens {
                        lens.menu = None;
                    }
                    what(path.clone(), window, cx);
                    cx.notify();
                }))
            };
        let tick = |name, on: bool, flip: fn(&mut Loupe), cx: &mut Context<Self>| {
            row(name)
                .child(
                    div()
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(ink.mute)
                        .when(on, |s| {
                            s.child(Icon::new(GIcon::Check).size(px(12.)).text_color(ink.text))
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(lens) = &mut this.lens {
                        flip(&mut lens.loupe);
                        cx.notify();
                    }
                }))
        };
        let there = path.clone();
        let panel = v_flex()
            .id("lens-menu")
            .occlude()
            .w(px(TRACK + 26.))
            .p(px(4.))
            .rounded(ink.round)
            .border_1()
            .border_color(ink.line)
            .bg(ink.frame)
            .text_color(ink.text)
            .text_size(ink.size(13.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(act("Copy image", copy_picture, cx))
            .child(act("Save image", save_picture, cx))
            .child(rule())
            .child(act(
                "Copy file path",
                |path, _, cx| flash::copy(path.to_string_lossy().into_owned(), cx),
                cx,
            ))
            .child(
                row("Open in another app")
                    .child(
                        Icon::new(GIcon::ExternalLink)
                            .size(px(14.))
                            .text_color(ink.mute),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(lens) = &mut this.lens {
                            lens.menu = None;
                        }
                        this.act(Act::Reveal(there.clone()), window, cx);
                        cx.notify();
                    })),
            )
            .child(rule())
            .child(tick(
                "Square lens",
                loupe.square,
                |l| l.square = !l.square,
                cx,
            ))
            .child(tick(
                "Nearest neighbour",
                loupe.nearest,
                |l| l.nearest = !l.nearest,
                cx,
            ))
            .children((0..DIALS.len()).map(|at| self.dial_row(at, loupe, ink, cx)));
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(panel)
            .into_any_element()
    }
}
