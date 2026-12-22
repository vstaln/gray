use gpui_kit::{SharedString, assets::IconNamed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GIcon {
    ArrowDown,
    ArrowUp,
    Bot,
    Check,
    ChevronDown,
    Columns,
    ChevronRight,
    CircleX,
    Close,
    Copy,
    ExternalLink,
    File,
    FileText,
    Folder,
    FolderOpen,
    Inbox,
    Moon,
    PanelLeft,
    Plus,
    Search,
    Settings,
    Square,
    SquareTerminal,
    Star,
}

impl IconNamed for GIcon {
    fn path(self) -> SharedString {
        let name = match self {
            Self::ArrowDown => "arrow-down",
            Self::ArrowUp => "arrow-up",
            Self::Bot => "bot",
            Self::Check => "check",
            Self::ChevronDown => "chevron-down",
            Self::Columns => "columns",
            Self::ChevronRight => "chevron-right",
            Self::CircleX => "circle-x",
            Self::Close => "close",
            Self::Copy => "copy",
            Self::ExternalLink => "external-link",
            Self::File => "file",
            Self::FileText => "file-text",
            Self::Folder => "folder",
            Self::FolderOpen => "folder-open",
            Self::Inbox => "inbox",
            Self::Moon => "moon",
            Self::PanelLeft => "panel-left",
            Self::Plus => "plus",
            Self::Search => "search",
            Self::Settings => "settings",
            Self::Square => "square",
            Self::SquareTerminal => "square-terminal",
            Self::Star => "star",
        };
        format!("icons/g/{name}.svg").into()
    }
}
