use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{Said, browser};

pub const EXTENSION_ID: &str = "ilmejioeianmhojhgpigbcaofekkhgal";
const HOST: &str = "id.alignment.gray.browser";
const EXTENSION: [(&str, &[u8]); 9] = [
    (
        "manifest.json",
        include_bytes!("../extension/manifest.json"),
    ),
    (
        "background.js",
        include_bytes!("../extension/background.js"),
    ),
    ("page.js", include_bytes!("../extension/page.js")),
    ("ask.html", include_bytes!("../extension/ask.html")),
    ("ask.js", include_bytes!("../extension/ask.js")),
    ("panel.html", include_bytes!("../extension/panel.html")),
    ("panel.js", include_bytes!("../extension/panel.js")),
    ("look.css", include_bytes!("../extension/look.css")),
    ("icon.png", include_bytes!("../extension/icon.png")),
];
const BROWSERS: [(&str, &str, &str); 5] = [
    ("Chrome", "google-chrome", "Google/Chrome"),
    ("Chromium", "chromium", "Chromium"),
    ("Edge", "microsoft-edge", "Microsoft Edge"),
    ("Vivaldi", "vivaldi", "Vivaldi"),
    (
        "Brave",
        "BraveSoftware/Brave-Browser",
        "BraveSoftware/Brave-Browser",
    ),
];
const STEPS: [&str; 4] = [
    "Open your browser and type chrome://extensions in the address bar.",
    "Turn on Developer mode, top right.",
    "Press Load unpacked and choose this folder:",
    "Pin Gray: press the puzzle piece in the toolbar, then the pin beside Gray.",
];
const PICKER: &str = if cfg!(target_os = "macos") {
    "In the folder window press Cmd+Shift+G and paste it."
} else {
    "In the folder window press Ctrl+L and paste it."
};

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn person() -> PathBuf {
    var("HOME").unwrap_or_default()
}

pub fn home() -> PathBuf {
    let home = var("GRAY_HOME").unwrap_or_else(|| person().join(".gray"));
    std::path::absolute(&home).unwrap_or(home)
}

fn mine() -> PathBuf {
    home().join("mybrowser")
}

pub fn doors() -> PathBuf {
    mine().join("open")
}

fn extension() -> PathBuf {
    mine().join("extension")
}

fn allow(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

pub fn put(path: &Path, text: &[u8], mode: u32) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = folder.join(format!(".{name}.{}", std::process::id()));
    let _ = std::fs::remove_file(&new);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&new)?.write_all(text)?;
    allow(&new, mode)?;
    std::fs::rename(new, path)
}

fn starter() -> std::io::Result<String> {
    let quote = |path: &Path| format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"));
    Ok(format!(
        "#!/bin/sh\nGRAY_HOME={} exec {} host \"$@\"\n",
        quote(&home()),
        quote(&std::env::current_exe()?)
    ))
}

pub fn refresh() {
    let path = mine().join("host");
    if let (Ok(old), Ok(new)) = (std::fs::read_to_string(&path), starter())
        && old != new
    {
        let _ = put(&path, new.as_bytes(), 0o700);
    }
}

fn found() -> Vec<(&'static str, PathBuf)> {
    let mac = cfg!(target_os = "macos");
    let root = if mac {
        person().join("Library/Application Support")
    } else {
        var("XDG_CONFIG_HOME").unwrap_or_else(|| person().join(".config"))
    };
    BROWSERS
        .iter()
        .map(|&(name, on_linux, on_mac)| (name, root.join(if mac { on_mac } else { on_linux })))
        .filter(|(_, folder)| folder.is_dir())
        .map(|(name, folder)| {
            (
                name,
                folder.join(format!("NativeMessagingHosts/{HOST}.json")),
            )
        })
        .collect()
}

pub fn not_open() -> String {
    if extension().exists() {
        "No browser with Gray's extension is open. Ask the user to open the browser where they \
         added it. If it is open, they can look at chrome://extensions: Gray in your browser has \
         to be there and switched on."
            .into()
    } else {
        "Your browser is not connected to Gray yet. The user sets it up once: in Gray under \
         Plugins, Your browser, Set it up, or with `gray mybrowser setup`."
            .into()
    }
}

fn install(found: &[(&str, PathBuf)]) -> std::io::Result<()> {
    for (name, body) in EXTENSION {
        put(&extension().join(name), body, 0o644)?;
    }
    let host = mine().join("host");
    put(&host, starter()?.as_bytes(), 0o700)?;
    allow(&mine(), 0o700)?;
    let about = json!({
        "name": HOST, "description": "Gray", "path": host, "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")],
    });
    for (_, path) in found {
        put(path, about.to_string().as_bytes(), 0o644)?;
    }
    Ok(())
}

pub fn run() -> Said<()> {
    if !cfg!(unix) {
        return Err("Your browser works on Linux and Mac only for now.".into());
    }
    let found = found();
    if found.is_empty() {
        return Err(
            "No Chrome, Chromium, Edge, Brave or Vivaldi found. Open yours once, then try again. \
             One installed as a Snap or Flatpak can't talk to other programs, so it won't work."
                .into(),
        );
    }
    install(&found).map_err(|e| e.to_string())?;
    let names: Vec<&str> = found.iter().map(|(name, _)| *name).collect();
    println!("Ready for {}. In the browser, once:\n", names.join(", "));
    for (n, step) in STEPS.iter().enumerate() {
        println!("{}. {step}", n + 1);
        if n == 2 {
            println!("   {}\n   {PICKER}", extension().display());
        }
    }
    Ok(())
}

pub fn forget() -> Said<()> {
    for (_, path) in found() {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir_all(mine());
    println!("Done. Remove the extension too: chrome://extensions, Gray in your browser, Remove.");
    Ok(())
}

pub fn page() -> Value {
    let open = browser::doors();
    if !open.is_empty() {
        let rows: Vec<Value> = open
            .iter()
            .enumerate()
            .map(|(n, door)| json!({"id": n.to_string(), "title": door["browser"], "detail": "Connected"}))
            .collect();
        let mut section = json!({"title": "Your browser", "rows": rows});
        let mut about =
            "Press the Gray button in the browser to see the sites it may use, or to stop it.";
        if open
            .iter()
            .any(|door| door["version"] != env!("CARGO_PKG_VERSION"))
        {
            about = "The extension is older than the plugin. Press Update, then the round arrow at chrome://extensions.";
            section["actions"] = json!([{"label": "Update", "argv": ["setup"]}]);
        }
        return json!({"version": 1, "about": about, "sections": [section]});
    }
    if !extension().exists() {
        return json!({"version": 1,
            "actions": [{"label": "Set it up", "argv": ["setup"], "primary": true}],
            "sections": [{"title": "Your browser", "empty": "Not connected.", "rows": []}]});
    }
    let mut rows: Vec<Value> = STEPS
        .iter()
        .enumerate()
        .map(|(n, step)| json!({"id": (n + 1).to_string(), "title": format!("{}. {step}", n + 1)}))
        .collect();
    rows[2]["text"] = json!(format!("`{}`\n\n{PICKER}", extension().display()));
    json!({"version": 1, "sections": [{"title": "Add Gray to your browser", "rows": rows}]})
}
