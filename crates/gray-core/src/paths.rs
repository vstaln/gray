use std::path::PathBuf;

pub fn user_home() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::home_dir()
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

pub fn tilde(path: &std::path::Path, home: &std::path::Path) -> Option<String> {
    let rest = path.strip_prefix(home).ok()?;
    Some(if rest.as_os_str().is_empty() {
        "~".to_string()
    } else {
        let rest = rest.display().to_string();
        if cfg!(windows) {
            format!("~/{}", rest.replace('\\', "/"))
        } else {
            format!("~/{rest}")
        }
    })
}

pub fn expand_tilde(raw: &str) -> Option<PathBuf> {
    let home = user_home().filter(|h| !h.as_os_str().is_empty())?;
    if raw == "~" {
        return Some(home);
    }
    let rest = raw.strip_prefix("~/")?;
    Some(home.join(rest))
}

pub fn gray_home() -> Option<PathBuf> {
    std::env::var_os("GRAY_HOME")
        .filter(|v| !v.to_string_lossy().trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| user_home().map(|p| p.join(".gray")))
}

pub fn gray_home_or_temp() -> PathBuf {
    gray_home().unwrap_or_else(|| std::env::temp_dir().join(".gray"))
}

pub fn gray_user_home() -> Option<PathBuf> {
    std::env::var_os("GRAY_USER_HOME")
        .filter(|v| !v.to_string_lossy().trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| user_home().map(|p| p.join(".gray")))
}

pub fn attachments_dir() -> Option<PathBuf> {
    gray_home().map(|h| h.join("attachments"))
}

pub fn materialize_media(media_type: &str, data: &str) -> Option<PathBuf> {
    use base64::Engine;
    use sha2::Digest;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let digest = sha2::Sha256::digest(&bytes);
    let tag: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    let dir = attachments_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{tag}.{}", media_extension(media_type)));
    if !path.exists() {
        #[cfg(unix)]
        {
            use std::io::Write as _;
            use std::os::unix::fs::OpenOptionsExt;
            match std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(mut f) => {
                    if f.write_all(&bytes).is_err() {
                        let _ = std::fs::remove_file(&path);
                        return None;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return None,
            }
        }
        #[cfg(not(unix))]
        std::fs::write(&path, &bytes).ok()?;
    }
    Some(path)
}

fn media_extension(media_type: &str) -> &'static str {
    match media_type.split(';').next().unwrap_or_default().trim() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/heic" => "heic",
        "image/heif" => "heif",
        "application/pdf" => "pdf",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/ogg" => "ogg",
        "audio/flac" | "audio/x-flac" => "flac",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        _ => "bin",
    }
}

pub fn decode_text(bytes: &[u8]) -> std::io::Result<String> {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks().0.iter().map(|c| unit(*c)).collect();
        String::from_utf16(&units).map_err(std::io::Error::other)
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => {
            String::from_utf8(rest.to_vec()).map_err(std::io::Error::other)
        }
        _ => String::from_utf8(bytes.to_vec())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "not UTF-8 text")),
    }
}

pub fn read_text(path: &std::path::Path) -> std::io::Result<String> {
    decode_text(&std::fs::read(path)?)
}

pub fn expand_shell_path(raw: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if raw == "/tmp" || raw.starts_with("/tmp/") {
            return Some(std::env::temp_dir().join(raw[4..].trim_start_matches('/')));
        }
        if let [b'/', drive, b'/', ..] = raw.as_bytes()
            && drive.is_ascii_alphabetic()
        {
            return Some(PathBuf::from(format!("{}:{}", *drive as char, &raw[2..])));
        }
    }
    expand_tilde(raw)
}

pub fn gray_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let live = exe
        .to_str()
        .and_then(|s| s.strip_suffix(" (deleted)"))
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    Some(live.unwrap_or(exe))
}
