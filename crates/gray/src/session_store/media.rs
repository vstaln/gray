use std::borrow::Cow;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::*;

const REF_PREFIX: &str = "file:";
const MIN_BYTES: usize = 4096;

impl JsonlSessionStore {
    pub(super) fn media_dir(&self, id: &SessionId) -> PathBuf {
        self.root_dir.join(format!("{}.media", id.as_str()))
    }
}

fn is_large_media(block: &ContentBlock) -> bool {
    match block {
        ContentBlock::Image { data, .. } => data.len() >= MIN_BYTES,
        ContentBlock::Media { data, fallback, .. } => {
            data.len() >= MIN_BYTES || fallback.iter().any(is_large_media)
        }
        _ => false,
    }
}

fn move_out(
    blocks: &mut [ContentBlock],
    save: &mut impl FnMut(&str, &[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    for block in blocks {
        let data = match block {
            ContentBlock::Image { data, .. } => data,
            ContentBlock::Media { data, fallback, .. } => {
                move_out(fallback, save)?;
                data
            }
            _ => continue,
        };
        if data.len() < MIN_BYTES {
            continue;
        }
        let Ok(bytes) = STANDARD.decode(data.as_bytes()) else {
            continue;
        };
        let name = format!("{:x}", Sha256::digest(&bytes));
        save(&name, &bytes)?;
        *data = format!("{REF_PREFIX}{name}");
    }
    Ok(())
}

pub(super) fn reference_media(msg: &Message) -> Cow<'_, Message> {
    if !msg.content.iter().any(is_large_media) {
        return Cow::Borrowed(msg);
    }
    let mut out = msg.clone();
    let _ = move_out(&mut out.content, &mut |_, _| Ok(()));
    Cow::Owned(out)
}

pub(super) fn store_media<'a>(dir: &Path, msg: &'a Message) -> std::io::Result<Cow<'a, Message>> {
    use std::io::Write as _;
    if !msg.content.iter().any(is_large_media) {
        return Ok(Cow::Borrowed(msg));
    }
    let mut out = msg.clone();
    move_out(&mut out.content, &mut |name, bytes| {
        let path = dir.join(name);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
            return Ok(());
        }
        ensure_private_dir(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        file.persist(&path).map_err(|e| e.error)?;
        Ok(())
    })?;
    Ok(Cow::Owned(out))
}

pub(super) fn load_media(dir: &Path, blocks: &mut [ContentBlock]) {
    for block in blocks {
        let (media_type, data) = match block {
            ContentBlock::Image { media_type, data } => (media_type, data),
            ContentBlock::Media {
                media_type,
                data,
                fallback,
            } => {
                load_media(dir, fallback);
                (media_type, data)
            }
            _ => continue,
        };
        let Some(name) = data.strip_prefix(REF_PREFIX) else {
            continue;
        };
        let bytes = if name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()) {
            std::fs::read(dir.join(name))
        } else {
            Err(std::io::Error::other("not a stored media name"))
        };
        match bytes {
            Ok(bytes) => *data = STANDARD.encode(bytes),
            Err(e) => {
                log::warn!(
                    "session media {name} in {} is unreadable: {e}",
                    dir.display()
                );
                *block = ContentBlock::text(format!("[{media_type} no longer on disk]"));
            }
        }
    }
}
