use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use crate::app::{Gray, IMAGES, Prompt, complain};
use crate::system::remote;

#[derive(Default)]
pub struct Parcels {
    going: Vec<(usize, PathBuf)>,
    submit: HashSet<usize>,
}

impl Parcels {
    fn waits(&self, key: usize) -> bool {
        self.going.iter().any(|(to, _)| *to == key)
    }
}

pub fn picture(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| IMAGES.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

fn named(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Gray {
    pub fn send_files(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let conv = self.conv_mut();
        let key = conv.key;
        let Some((machine, _)) = remote::split(&conv.cwd) else {
            return false;
        };
        if paths.iter().all(|path| remote::far(path)) {
            return false;
        }
        for path in paths {
            if path.is_dir() {
                let said = format!("Folders cannot be sent to {machine}.");
                complain(said, window, cx);
                continue;
            }
            if !picture(path) {
                let said = format!("Sending {} to {machine}", named(path));
                window.push_notification(Notification::new().message(said), cx);
            } else if !self.conv().files.contains(path) {
                self.conv_mut().files.push(path.clone());
            }
            self.post_file(key, machine.clone(), path.clone(), window, cx);
        }
        self.sync(cx);
        true
    }

    pub fn awaits_files(
        &mut self,
        submit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let conv = self.conv_mut();
        let key = conv.key;
        let here = remote::split(&conv.cwd).map(|(machine, _)| machine);
        for file in &mut conv.files {
            let there = remote::split(file).map(|(machine, _)| machine);
            if there.is_some()
                && there != here
                && let Some(kept) = remote::picture(file)
            {
                *file = kept;
            }
        }
        let Some(machine) = here else {
            return false;
        };
        let left: Vec<PathBuf> = conv.files.to_vec();
        for path in left.into_iter().filter(|path| !remote::far(path)) {
            self.post_file(key, machine.clone(), path, window, cx);
        }
        let waits = self.machines.parcels.waits(key);
        if waits {
            let said = match submit {
                true => format!("Your message will be sent when its files are on {machine}."),
                false => format!("Files are still being sent to {machine}."),
            };
            if submit {
                self.machines.parcels.submit.insert(key);
            }
            window.push_notification(Notification::new().message(said), cx);
        }
        waits
    }

    fn post_file(
        &mut self,
        key: usize,
        machine: String,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parcel = (key, path.clone());
        if self.machines.parcels.going.contains(&parcel) {
            return;
        }
        self.machines.parcels.going.push(parcel);
        let (to, file) = (machine.clone(), path.clone());
        let task = cx
            .background_executor()
            .spawn(async move { remote::put(&to, &file) });
        cx.spawn_in(window, async move |this, cx| {
            let sent = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.arrived_there(key, &machine, &path, sent, window, cx);
                this.sync(cx);
            });
        })
        .detach();
    }

    fn arrived_there(
        &mut self,
        key: usize,
        machine: &str,
        path: &Path,
        sent: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parcels = &mut self.machines.parcels;
        parcels.going.retain(|(to, p)| *to != key || p != path);
        let Some(conv) = self.by_key(key) else {
            self.machines.parcels.submit.remove(&key);
            return;
        };
        let same = remote::split(&conv.cwd).is_some_and(|(there, _)| there == machine);
        match sent {
            _ if !same => {}
            Ok(there) if picture(path) => {
                if let Some(file) = conv.files.iter_mut().find(|f| *f == path) {
                    *file = there;
                }
            }
            Ok(there) => {
                if let Some((_, inner)) = remote::split(&there) {
                    self.refer(key, &inner, window, cx);
                }
            }
            Err(why) => {
                conv.files.retain(|f| f != path);
                self.machines.parcels.submit.remove(&key);
                complain(
                    format!("{} was not sent to {machine}. {why}", named(path)),
                    window,
                    cx,
                );
                self.unpaste(path, window, cx);
            }
        }
        let parcels = &mut self.machines.parcels;
        if parcels.waits(key) || !parcels.submit.remove(&key) {
            return;
        }
        let Some(side) = self.side_of(key).filter(|_| !self.home) else {
            let said = format!("The files are on {machine}. Your message there is not sent yet.");
            window.push_notification(Notification::new().message(said), cx);
            return;
        };
        let at = std::mem::replace(&mut self.at, side);
        self.submit(window, cx);
        if self.at == side {
            self.at = at;
        }
    }

    fn refer(&mut self, key: usize, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let said = format!("@{}", path.display());
        let Some(side) = self.side_of(key) else {
            return self.put_back(key, vec![Prompt::new(said, Vec::new())], window, cx);
        };
        self.talks[side].composer.update(cx, |c, cx| {
            let old = c.value().to_string();
            let cursor = c.cursor();
            let gap = if old.is_empty() || old.ends_with(char::is_whitespace) {
                ""
            } else {
                " "
            };
            let text = format!("{old}{gap}{said} ");
            let to = if cursor == old.len() {
                text.len()
            } else {
                cursor
            };
            c.set_value(text, window, cx);
            c.set_selected_range(to..to, cx);
        });
        self.remember(side, cx);
    }
}
