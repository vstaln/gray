use super::*;

struct CompletionRow {
    pub(super) command: String,
    pub(super) description: Option<String>,

    pub(super) plugin_description: Option<String>,
    pub(super) args: Vec<(String, Option<String>)>,
}

pub(super) fn completion_entry(v: &serde_json::Value) -> Option<(String, Option<String>)> {
    if let Some(arg) = v.as_str() {
        return Some((arg.to_string(), None));
    }
    let arg = v["arg"].as_str().filter(|a| !a.trim().is_empty())?;
    let desc = v["description"]
        .as_str()
        .map(|d| d.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|d| !d.is_empty());
    Some((arg.to_string(), desc))
}

fn dynamic_completion_path(home: &Path, name: &str) -> PathBuf {
    home.join("plugins").join(format!("{name}-completion.json"))
}

struct CompletionTable {
    pub(super) home: PathBuf,
    pub(super) user_home: Option<PathBuf>,
    stamps: Vec<(PathBuf, Option<(std::time::SystemTime, u64)>)>,
    pub(super) rows: Vec<CompletionRow>,
}

#[derive(Default)]
struct CompletionCache {
    table: Option<CompletionTable>,
    builds: usize,
}

static COMPLETIONS: Mutex<CompletionCache> = Mutex::new(CompletionCache {
    table: None,
    builds: 0,
});

fn file_mtime(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub(super) fn enabled_in(
    user: &LockFile,
    project: Option<&LockFile>,
    name: &str,
    entry: &LockEntry,
) -> bool {
    entry.enabled
        && project
            .and_then(|lock| lock.plugins.get(name))
            .or_else(|| user.plugins.get(name))
            .is_none_or(|entry| entry.enabled)
}

fn scan_lock_completions(
    home: &Path,
    lock: &LockFile,
    project: Option<&LockFile>,
    global_only: bool,
    stamps: &mut Vec<(PathBuf, Option<(std::time::SystemTime, u64)>)>,
    rows: &mut Vec<CompletionRow>,
    seen: &mut std::collections::HashSet<String>,
) {
    for (name, entry) in &lock.plugins {
        if entry.cli_argv.is_none()
            || (global_only && !entry.global)
            || !enabled_in(lock, project, name, entry)
        {
            continue;
        }
        let manifest = home.join("plugins").join(format!("{name}-manifest.json"));

        stamps.push((manifest.clone(), file_mtime(&manifest)));
        let Ok(raw) = std::fs::read(&manifest) else {
            continue;
        };
        let Ok(m) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            continue;
        };
        let Some(commands) = m["commands"].as_array() else {
            continue;
        };
        let own_commands: std::collections::HashSet<&str> = commands
            .iter()
            .filter_map(|v| v.as_str())
            .map(|c| c.trim_start_matches('/'))
            .collect();
        let dynamic_path = dynamic_completion_path(home, name);
        stamps.push((dynamic_path.clone(), file_mtime(&dynamic_path)));
        let dynamic = std::fs::read(&dynamic_path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok());
        let mut args: Vec<(String, Option<String>)> = Vec::new();
        for entry in [
            m["completion"].as_array(),
            dynamic.as_ref().and_then(|d| d["completion"].as_array()),
        ]
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(completion_entry)
        {
            if own_commands.contains(entry.0.as_str()) || args.iter().any(|(a, _)| *a == entry.0) {
                continue;
            }
            args.push(entry);
        }
        for command in commands.iter().filter_map(|v| v.as_str()) {
            let command = command.trim_start_matches('/');
            if crate::repl::is_builtin_command(command) || !seen.insert(command.to_string()) {
                continue;
            }
            let cmd_key = format!("/{command}");
            let cmd_args = dynamic
                .as_ref()
                .and_then(|d| d["command_completions"][&cmd_key].as_array())
                .or_else(|| m["command_completions"][&cmd_key].as_array())
                .map(|entries| entries.iter().filter_map(completion_entry).collect())
                .unwrap_or_else(|| args.clone());
            rows.push(CompletionRow {
                command: command.to_string(),
                description: description_in(&m, command),
                plugin_description: blurb(&m),
                args: cmd_args,
            });
        }
    }
}

fn build_completion_table(home: &Path, user_home: Option<&Path>) -> Option<CompletionTable> {
    let lock = load_lock(home).ok()?;
    let project_path = std::env::current_dir()
        .ok()
        .map(|cwd| gray_plugin::lock::project_lock_path(&cwd));
    let project = project_path
        .as_ref()
        .and_then(|path| LockFile::load(path).ok());
    let mut stamps = vec![
        (
            gray_plugin::lock::lock_path(home),
            file_mtime(&gray_plugin::lock::lock_path(home)),
        ),
        (
            project_path.clone().unwrap_or_default(),
            project_path.as_ref().and_then(|path| file_mtime(path)),
        ),
    ];
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    scan_lock_completions(
        home,
        &lock,
        project.as_ref(),
        false,
        &mut stamps,
        &mut rows,
        &mut seen,
    );
    if let Some(user) = user_home.filter(|u| crate::providers::registry::differs(home, u)) {
        let user_lock_path = gray_plugin::lock::lock_path(user);
        stamps.push((user_lock_path.clone(), file_mtime(&user_lock_path)));
        if let Ok(user_lock) = load_lock(user) {
            scan_lock_completions(
                user,
                &user_lock,
                project.as_ref(),
                true,
                &mut stamps,
                &mut rows,
                &mut seen,
            );
        }
    }
    Some(CompletionTable {
        home: home.to_path_buf(),
        user_home: user_home.map(Path::to_path_buf),
        stamps,
        rows,
    })
}

fn completion_table<'a>(
    home: &Path,
    user_home: Option<&Path>,
    cache: &'a mut CompletionCache,
) -> Option<&'a CompletionTable> {
    let fresh = cache.table.as_ref().is_some_and(|table| {
        table.home == home
            && table.user_home.as_deref() == user_home
            && table
                .stamps
                .iter()
                .all(|(path, stamp)| file_mtime(path) == *stamp)
    });
    if !fresh {
        cache.table = build_completion_table(home, user_home);
        cache.builds += 1;
    }
    cache.table.as_ref()
}

type CommandEntry = (String, String, Vec<(String, String)>);

pub(crate) fn command_entries() -> Vec<CommandEntry> {
    if slash_commands_off() {
        return Vec::new();
    }
    let Ok(home) = home() else { return Vec::new() };
    let user_home = gray_core::paths::gray_user_home();
    let mut out = Vec::new();
    let Ok(mut guard) = COMPLETIONS.lock() else {
        return out;
    };
    let Some(table) = completion_table(&home, user_home.as_deref(), &mut guard) else {
        return Vec::new();
    };
    for (_, name, desc) in gray_plugin::dynamic_commands() {
        if !crate::repl::is_builtin_command(&name)
            && !table.rows.iter().any(|r| r.command == name)
            && !out
                .iter()
                .any(|(n, _, _): &(String, String, Vec<(String, String)>)| *n == name)
        {
            out.push((name, desc, Vec::new()));
        }
    }
    for row in &table.rows {
        let desc = row
            .description
            .clone()
            .or_else(|| row.plugin_description.clone())
            .unwrap_or_default();
        let args = row
            .args
            .iter()
            .map(|(arg, d)| (arg.clone(), d.clone().unwrap_or_default()))
            .collect();
        out.push((row.command.clone(), desc, args));
    }
    out
}

pub(crate) fn completions(query: &str) -> Vec<(String, String)> {
    if slash_commands_off() {
        return Vec::new();
    }
    let Ok(home) = home() else { return Vec::new() };
    let user_home = gray_core::paths::gray_user_home();
    let mut out = Vec::new();
    let Ok(mut guard) = COMPLETIONS.lock() else {
        return out;
    };
    let Some(table) = completion_table(&home, user_home.as_deref(), &mut guard) else {
        return Vec::new();
    };
    if !query.contains(' ') {
        for (_, name, desc) in gray_plugin::dynamic_commands() {
            if name.starts_with(query)
                && !crate::repl::is_builtin_command(&name)
                && !table.rows.iter().any(|r| r.command == name)
                && !out.iter().any(|(n, _): &(String, String)| *n == name)
            {
                out.push((name, desc));
            }
        }
    }
    for row in &table.rows {
        if !query.contains(' ') && row.command.starts_with(query) {
            out.push((
                row.command.clone(),
                row.description
                    .clone()
                    .or_else(|| row.plugin_description.clone())
                    .unwrap_or_default(),
            ));
        }
        let query_lower = query.to_lowercase();
        for (arg, desc) in &row.args {
            let full = format!("{} {arg}", row.command);
            if query.contains(' ') && full.to_lowercase().starts_with(&query_lower) {
                let desc = desc
                    .clone()
                    .or_else(|| row.plugin_description.clone())
                    .unwrap_or_default();
                out.push((full, desc));
            }
        }
    }
    out
}
