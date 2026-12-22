use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct GrayAssets;

impl AssetSource for GrayAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: Option<&'static [u8]> = match path {
            "icons/g/arrow-down.svg" => Some(include_bytes!("../assets/icons/g/arrow-down.svg")),
            "icons/g/arrow-up.svg" => Some(include_bytes!("../assets/icons/g/arrow-up.svg")),
            "icons/g/bot.svg" => Some(include_bytes!("../assets/icons/g/bot.svg")),
            "icons/g/check.svg" => Some(include_bytes!("../assets/icons/g/check.svg")),
            "icons/g/chevron-down.svg" => {
                Some(include_bytes!("../assets/icons/g/chevron-down.svg"))
            }
            "icons/g/chevron-right.svg" => {
                Some(include_bytes!("../assets/icons/g/chevron-right.svg"))
            }
            "icons/g/chevron-left.svg" => {
                Some(include_bytes!("../assets/icons/g/chevron-left.svg"))
            }
            "icons/g/plug.svg" => Some(include_bytes!("../assets/icons/g/plug.svg")),
            "icons/g/circle-x.svg" => Some(include_bytes!("../assets/icons/g/circle-x.svg")),
            "icons/g/close.svg" => Some(include_bytes!("../assets/icons/g/close.svg")),
            "icons/g/columns.svg" => Some(include_bytes!("../assets/icons/g/columns.svg")),
            "icons/g/copy.svg" => Some(include_bytes!("../assets/icons/g/copy.svg")),
            "icons/g/external-link.svg" => {
                Some(include_bytes!("../assets/icons/g/external-link.svg"))
            }
            "icons/g/file-text.svg" => Some(include_bytes!("../assets/icons/g/file-text.svg")),
            "icons/g/clip.svg" => Some(include_bytes!("../assets/icons/g/clip.svg")),
            "icons/g/compose.svg" => Some(include_bytes!("../assets/icons/g/compose.svg")),
            "icons/g/file.svg" => Some(include_bytes!("../assets/icons/g/file.svg")),
            "icons/g/folder-open.svg" => Some(include_bytes!("../assets/icons/g/folder-open.svg")),
            "icons/g/folder.svg" => Some(include_bytes!("../assets/icons/g/folder.svg")),
            "icons/g/inbox.svg" => Some(include_bytes!("../assets/icons/g/inbox.svg")),
            "icons/g/panel-left.svg" => Some(include_bytes!("../assets/icons/g/panel-left.svg")),
            "icons/g/pin.svg" => Some(include_bytes!("../assets/icons/g/pin.svg")),
            "icons/g/plus.svg" => Some(include_bytes!("../assets/icons/g/plus.svg")),
            "icons/g/search.svg" => Some(include_bytes!("../assets/icons/g/search.svg")),
            "icons/g/settings.svg" => Some(include_bytes!("../assets/icons/g/settings.svg")),
            "icons/g/square-terminal.svg" => {
                Some(include_bytes!("../assets/icons/g/square-terminal.svg"))
            }
            "icons/g/square.svg" => Some(include_bytes!("../assets/icons/g/square.svg")),
            "icons/g/star.svg" => Some(include_bytes!("../assets/icons/g/star.svg")),
            "icons/g/theme.svg" => Some(include_bytes!("../assets/icons/g/theme.svg")),
            "icons/gray-logo.svg" => Some(include_bytes!("../assets/icons/gray-logo.svg")),
            _ => None,
        };
        if let Some(b) = bytes {
            return Ok(Some(Cow::Borrowed(b)));
        }
        gpui_kit::assets::Assets::new("").load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets::new("").list(path)
    }
}
