#![recursion_limit = "256"]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod app;
mod art;
mod chat;
mod code;
mod config;
mod extend;
mod look;
mod models;
mod panes;
mod system;
mod view;

use crate::art::assets;
use crate::config::prefs;
use crate::look::hexart;
use crate::system::links;
use crate::system::mend;
use crate::system::path;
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
    let link = std::env::args()
        .nth(1)
        .filter(|arg| arg.starts_with(links::SCHEME));
    #[cfg(unix)]
    if let Some(link) = &link
        && system::door::knock(&format!("visit {link}"))
    {
        return;
    }
    path::widen();
    let folder = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .and_then(|p| p.canonicalize().ok());
    let (asked, visits) = async_channel::unbounded();
    if let Some(link) = link {
        let _ = asked.try_send(link);
    }
    let gray = gpui_kit::application();
    gray.on_open_urls(move |urls| {
        for url in urls {
            let _ = asked.try_send(url);
        }
    });
    gray.with_assets(assets::GrayAssets).run(move |cx| {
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
            gray.update(cx, |_, cx| links::follow(visits, window, cx));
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
        cx.background_executor()
            .spawn(async { links::register() })
            .detach();
        cx.activate(true);
    });
}
