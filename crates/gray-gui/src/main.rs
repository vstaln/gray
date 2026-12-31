#![recursion_limit = "256"]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod actions;
mod app;
mod aside;
mod assets;
mod awake;
mod b64;
mod basics;
mod bookmarks;
mod brands;
mod browser;
mod cdp;
mod changes;
mod charts;
mod chime;
mod command_ui;
mod connect;
mod content;
mod depart;
mod dither;
#[cfg(unix)]
mod door;
mod edited;
mod editor;
mod engine;
mod fade;
mod fallbacks;
mod files;
mod film;
mod find;
mod flash;
mod float;
mod follow;
mod gallery;
mod git;
mod grid;
mod hexart;
mod home;
mod icons;
mod inspector;
mod intro;
mod jobs;
mod kept;
mod leaves;
mod lens;
mod limits;
mod link;
mod live;
mod loupe;
mod machines;
mod math;
mod mend;
mod mermaid;
mod model;
mod motion;
mod named;
mod names;
mod openvsx;
mod pages;
mod palette;
mod parcel;
mod paste;
mod path;
mod pictures;
mod places;
mod plugins;
mod pr;
mod prefs;
mod projects;
mod quote;
mod recall;
mod recipe;
mod remote;
mod ripple;
mod settings;
mod setup;
mod shell;
mod signin;
mod slash;
mod snooze;
mod spend;
mod stage;
mod start;
mod stash;
mod studio;
mod subagents;
mod terminal;
mod theme;
mod undo;
mod update;
mod usage;
mod view;
mod views;
mod vscode;
mod wall;
mod wallpaper;
mod watch;
mod worktree;

use gpui_kit::*;
use std::path::PathBuf;

pub fn user_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(std::env::home_dir)
}

pub fn command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("GRAY_GUI_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            user_home()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".gray")
                .join("gui")
        })
}

pub fn program() -> Option<&'static PathBuf> {
    static PROGRAM: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let live = exe
                .to_str()
                .and_then(|s| s.strip_suffix(" (deleted)"))
                .map(PathBuf::from)
                .filter(|p| p.is_file());
            Some(live.unwrap_or(exe))
        })
        .as_ref()
}

fn main() {
    if let Ok(password) = std::env::var(mend::PASSWORD) {
        println!("{password}");
        return;
    }
    let program = program();
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("Gray {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!("usage: gray-gui [FOLDER]\n\nOpens FOLDER (default: the current directory).");
            return;
        }
        Some(flag) if flag.starts_with('-') => {
            eprintln!("gray-gui: unknown option {flag} (try --help)");
            std::process::exit(2);
        }
        _ => {}
    }
    path::widen();
    let folder = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .and_then(|p| p.canonicalize().ok());
    gpui_kit::application()
        .with_assets(assets::GrayAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_global(gpui_kit::base::LinkTip(view::address));
            if let Some(program) = program {
                cx.set_restart_path(program.clone());
            }
            cx.text_system()
                .add_fonts(vec![
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySans-Regular.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySans-Medium.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySans-SemiBold.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySans-Bold.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySans-Italic.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySans-BoldItalic.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GrayMono-Regular.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GrayMono-Bold.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/Inter-Regular.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/Inter-Medium.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/Inter-SemiBold.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/Inter-Bold.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/Inter-Italic.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/Inter-BoldItalic.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySerif-Regular.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySerif-Medium.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySerif-SemiBold.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySerif-Bold.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/GraySerif-Italic.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/CommitMono-400.ttf") as &[u8]
                    ),
                    std::borrow::Cow::Borrowed(
                        include_bytes!("../fonts/CommitMono-700.ttf") as &[u8]
                    ),
                ])
                .expect("load gray fonts");
            cx.set_app_identity("gray-gui", "Gray");
            hexart::redraw_with::<gpui_kit::component::input::InputState>(cx);
            hexart::redraw_with::<gpui_kit::component::input::TextareaState>(cx);
            hexart::redraw_with::<gpui_kit::component::slider::SliderState>(cx);
            hexart::redraw_with::<gpui_kit::component::color_picker::ColorPickerState>(cx);
            hexart::redraw_with::<gpui_kit::component::diff::DiffState>(cx);
            hexart::redraw_with::<gpui_kit::component::text::TextViewState>(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(size(px(1240.), px(820.)), cx)),
                window_min_size: Some(size(px(420.), px(420.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Gray".into()),
                    ..Default::default()
                }),
                app_id: Some("gray-gui".into()),
                ..Default::default()
            };
            let (main, _) = gpui_kit::open_window(options, cx, move |window, cx| {
                let gray = cx.new(|cx| app::Gray::new(folder, window, cx));
                cx.new(|cx| hexart::Framed::new(gray, cx))
            })
            .expect("open window");
            cx.on_window_closed(move |cx, closed| {
                if closed == main.window_id() {
                    let _ = prefs::flush();
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
