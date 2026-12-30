use std::fs::OpenOptions;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

use log::{LevelFilter, Log, Metadata, Record};

struct FileLogger {
    file: Mutex<std::fs::File>,
    path: std::path::PathBuf,
}

fn should_rotate(len: u64) -> bool {
    len > crate::rotation::LOG_MAX_BYTES
}

static INIT: OnceLock<()> = OnceLock::new();

fn iso_timestamp() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        let Ok(mut file) = self.file.lock() else {
            return;
        };
        let _ = writeln!(
            &mut *file,
            "{} {:<5} [{}] {}",
            iso_timestamp(),
            record.level().as_str(),
            record.target(),
            redact(&record.args().to_string())
        );
        let _ = file.flush();

        if crate::rotation::handle_drifted(&self.path, &file)
            && let Ok(fresh) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
        {
            *file = fresh;
            return;
        }
        if !should_rotate(file.metadata().map(|m| m.len()).unwrap_or(0)) {
            return;
        }

        let rotated = {
            let Some(_guard) = crate::rotation::rotation_guard(&self.path) else {
                return;
            };
            let _ = std::fs::remove_file(self.path.with_extension("log.2"));
            let _ = std::fs::rename(
                self.path.with_extension("log.1"),
                self.path.with_extension("log.2"),
            );
            let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
            std::fs::File::create(&self.path)
        };
        match rotated {
            Ok(fresh) => *file = fresh,
            Err(_) => {
                let _ = file.set_len(0);
            }
        }
    }

    fn flush(&self) {}
}

fn level_from_env() -> LevelFilter {
    std::env::var("GRAY_LOG")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(log::LevelFilter::Info)
}

pub(crate) fn redact(input: &str) -> String {
    gray_core::redaction::redact_secrets(input).into_text()
}

pub fn init() {
    INIT.get_or_init(|| {
        let Ok(home) = crate::setup::gray_home() else {
            return;
        };
        let path = home.join("logs").join("gray.log");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path)
            && log::set_boxed_logger(Box::new(FileLogger {
                file: Mutex::new(file),
                path: path.clone(),
            }))
            .is_ok()
        {
            log::set_max_level(level_from_env());
        }
    });
}
