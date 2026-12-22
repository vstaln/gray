use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct GrayAssets;

macro_rules! icons {
    ($path:ident: $($name:literal)*) => {
        $(if $path == concat!("icons/", $name, ".svg") {
            return Ok(Some(Cow::Borrowed(include_bytes!(concat!("../assets/icons/", $name, ".svg")))));
        })*
    };
}

impl AssetSource for GrayAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        icons!(path: "gray-logo" "g/arrow-down" "g/arrow-up" "g/bot" "g/check" "g/chevron-down" "g/clip" "g/close" "g/columns" "g/copy" "g/file" "g/file-text" "g/folder" "g/folder-open" "g/inbox" "g/panel-left" "g/pin" "g/plus" "g/search" "g/settings" "g/square" "g/square-terminal" "g/star" "g/steps" "g/theme");
        gpui_kit::assets::Assets::new("").load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets::new("").list(path)
    }
}
