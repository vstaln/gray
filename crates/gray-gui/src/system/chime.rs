use gpui_kit::*;

#[cfg(target_os = "linux")]
pub fn ring(_: &Window, cx: &App) {
    use std::process::{Command, Stdio};

    cx.background_executor()
        .spawn(async {
            let file = crate::config::prefs::gray_home().join("chime.wav");
            if !file.is_file()
                && std::fs::write(&file, include_bytes!("../../assets/chime.wav")).is_err()
            {
                return;
            }
            for player in ["pw-play", "paplay", "aplay"] {
                let played = Command::new(player)
                    .arg(&file)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                if played.is_ok_and(|s| s.success()) {
                    break;
                }
            }
        })
        .detach();
}

#[cfg(not(target_os = "linux"))]
pub fn ring(window: &Window, _: &App) {
    window.play_system_bell();
}
