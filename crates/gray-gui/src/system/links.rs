use std::path::Path;

use async_channel::Receiver;
use gpui_kit::*;

use crate::app::{Act, Goods, Gray, Tab};
use crate::extend::plugins;

pub const SCHEME: &str = "gray://";

fn plugin(link: &str) -> Option<&str> {
    let name = link.strip_prefix("gray://plugin/")?;
    let name = name.strip_suffix('/').unwrap_or(name);
    let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    (!name.is_empty() && name.len() <= 64 && name.bytes().all(plain)).then_some(name)
}

pub fn follow(links: Receiver<String>, window: &mut Window, cx: &mut Context<Gray>) {
    cx.spawn_in(window, async move |this, cx| {
        while let Ok(link) = links.recv().await {
            let went = this.update_in(cx, |this, window, cx| this.visit(&link, window, cx));
            if went.is_err() {
                break;
            }
        }
    })
    .detach();
}

impl Gray {
    pub fn visit(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        window.activate_window();
        let Some(name) = plugin(link) else {
            return false;
        };
        self.shelf = true;
        self.goods = Goods::Plugins;
        self.act(Act::Tab(Tab::Plugins), window, cx);
        self.plugin_page.details = Some(plugins::details(name));
        cx.notify();
        true
    }
}

pub fn register() {
    let Some(app) = crate::program() else { return };
    if app.with_file_name("release").is_file() {
        let _ = claim(app);
    }
}

#[cfg(target_os = "linux")]
fn claim(app: &Path) -> Option<()> {
    let data = std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from);
    let data = data.or_else(|| Some(crate::user_home()?.join(".local/share")))?;
    let entry = data.join("applications/gray-gui-link.desktop");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Gray\nExec=\"{}\" %u\nIcon=gray-gui\nNoDisplay=true\nMimeType=x-scheme-handler/gray;\n",
        app.display()
    );
    if std::fs::read_to_string(&entry).is_ok_and(|kept| kept == text) {
        return None;
    }
    std::fs::create_dir_all(entry.parent()?).ok()?;
    std::fs::write(&entry, text).ok()?;
    let taken = crate::command("xdg-mime")
        .args(["default", "gray-gui-link.desktop", "x-scheme-handler/gray"])
        .status();
    if !taken.is_ok_and(|code| code.success()) {
        let _ = std::fs::remove_file(&entry);
    }
    Some(())
}

#[cfg(windows)]
fn claim(app: &Path) -> Option<()> {
    let key = r"HKCU\Software\Classes\gray";
    let open = format!("\"{}\" \"%1\"", app.display());
    let sets: [&[&str]; 3] = [
        &[key, "/ve", "/d", "URL:Gray"],
        &[key, "/v", "URL Protocol", "/d", ""],
        &[
            r"HKCU\Software\Classes\gray\shell\open\command",
            "/ve",
            "/d",
            &open,
        ],
    ];
    for set in sets {
        crate::command("reg")
            .arg("add")
            .args(set)
            .arg("/f")
            .output()
            .ok()?;
    }
    Some(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn claim(_: &Path) -> Option<()> {
    None
}
