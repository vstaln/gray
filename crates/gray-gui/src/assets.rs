use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

use crate::icons;

pub struct GrayAssets;

pub const ART: [&str; 5] = ["athena", "saturn", "glitch", "horizon", "victory"];

fn art(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "athena.png" => include_bytes!("../assets/art/athena.png"),
        "saturn.png" => include_bytes!("../assets/art/saturn.png"),
        "glitch.png" => include_bytes!("../assets/art/glitch.png"),
        "horizon.png" => include_bytes!("../assets/art/horizon.png"),
        "victory.png" => include_bytes!("../assets/art/victory.png"),
        _ => return None,
    })
}

impl AssetSource for GrayAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "icons/gray-logo.svg" {
            let logo: &'static [u8] = include_bytes!("../assets/icons/gray-logo.svg");
            return Ok(Some(Cow::Borrowed(logo)));
        }
        if let Some(name) = path.strip_prefix("plugins/") {
            return Ok(crate::plugins::drawing(name).map(|d| Cow::Borrowed(d.as_bytes())));
        }
        if let Some(name) = path.strip_prefix("art/") {
            return Ok(art(name).map(Cow::Borrowed));
        }
        if let Some(rest) = path.strip_prefix("icons/plugin/") {
            return Ok(crate::actions::drawing(rest).map(Cow::Owned));
        }
        let stem = |path: &str| {
            let name = path.rsplit('/').next()?.strip_suffix(".svg")?;
            Some(name.to_string())
        };
        if path.starts_with("icons/g/") || path.starts_with("icons/own/") {
            let name = stem(path).unwrap_or_default();
            if path.starts_with("icons/own/")
                && let Ok(bytes) = std::fs::read(icons::own_path(&name))
            {
                return Ok(Some(Cow::Owned(bytes)));
            }
            if let Some(bytes) = icons::built_in(&name) {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
        }
        if let Some(bytes) = stem(path).and_then(|name| icons::built_in(&name)) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::Assets::new("").load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets::new("").list(path)
    }
}
