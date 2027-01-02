use std::collections::HashMap;
use std::sync::RwLock;
use std::time::UNIX_EPOCH;

use gpui_kit::{App, SharedString, assets::IconNamed};

static OWN: RwLock<Option<HashMap<&'static str, u64>>> = RwLock::new(None);

macro_rules! icons {
    ($($id:ident $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum GIcon {
            $($id,)*
        }

        impl GIcon {
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$id => $name,)*
                }
            }

            pub fn named(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$id),)*
                    _ => None,
                }
            }
        }

        const NAMES: &[&str] = &[$($name,)*];

        pub fn built_in(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../../assets/icons/g/", $name, ".svg"))),)*
                _ => None,
            }
        }
    };
}

icons! {
    Account "account",
    Archive "archive",
    ArrowDown "arrow-down",
    ArrowUp "arrow-up",
    Book "book",
    Bot "bot",
    Branch "branch",
    Chart "chart",
    Check "check",
    ChevronDown "chevron-down",
    ChevronLeft "chevron-left",
    ChevronRight "chevron-right",
    ChevronUp "chevron-up",
    CircleX "circle-x",
    Clip "clip",
    Clock "clock",
    Close "close",
    Columns "columns",
    Compose "compose",
    Copy "copy",
    Corner "corner",
    Database "database",
    Download "download",
    Effort "effort",
    Expand "expand",
    ExternalLink "external-link",
    Eye "eye",
    File "file",
    FileText "file-text",
    Film "film",
    Folder "folder",
    FolderOpen "folder-open",
    Gateway "gateway",
    Globe "globe",
    Hexagon "hexagon",
    Image "image",
    Inbox "inbox",
    Message "message",
    Minus "minus",
    PanelLeft "panel-left",
    PanelRight "panel-right",
    More "more",
    Pin "pin",
    Plug "plug",
    Plus "plus",
    Refresh "refresh",
    Rows "rows",
    Search "search",
    Settings "settings",
    Square "square",
    SquareTerminal "square-terminal",
    Star "star",
    StarFill "star-fill",
    Subagents "subagents",
    Target "target",
    Tasks "tasks",
    Theme "theme",
    Undo "undo",
    Voice "voice",
    Working "working",
    Zen "zen",
}

pub fn own_path(name: &str) -> std::path::PathBuf {
    crate::data_dir().join("icons").join(format!("{name}.svg"))
}

pub fn reload(cx: &App) -> Vec<String> {
    let mut found = HashMap::new();
    let mut broken = Vec::new();
    for name in NAMES {
        let path = own_path(name);
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let renderer = cx.svg_renderer();
        let drawn = renderer
            .parse_svg(&bytes)
            .and_then(|svg| renderer.render_parsed(&svg, 1.));
        if bytes.len() > 262_144 || drawn.is_err() {
            broken.push(format!("{name}.svg"));
            continue;
        }
        let stamp = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as u64);
        found.insert(*name, stamp);
    }
    if let Ok(mut own) = OWN.write() {
        *own = Some(found);
    }
    broken
}

impl IconNamed for GIcon {
    fn path(self) -> SharedString {
        let name = self.name();
        let own = OWN.read().ok().and_then(|o| o.as_ref()?.get(name).copied());
        match own {
            Some(stamp) => format!("icons/own/{stamp}/{name}.svg").into(),
            None => format!("icons/g/{name}.svg").into(),
        }
    }
}
