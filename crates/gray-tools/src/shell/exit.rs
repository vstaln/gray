#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;

use super::contract::ExitReport;

use super::split::{last_pipeline, split_pipeline};

pub fn exit_report(
    status: std::process::ExitStatus,
    command: &str,
    pipe_stages: Option<&[i32]>,
    silent: bool,
) -> ExitReport {
    let code = status.code();
    #[cfg(unix)]
    let signal: Option<i32> = status.signal();
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    let (effective, mut label) = match (code, signal) {
        (Some(n), _) => (n, format!("exit {n}")),
        (None, Some(s)) => {
            let eff = 128 + s;

            #[allow(unused_mut)]
            let mut label = format!("exit {eff} ({})", signal_name(s));
            #[cfg(unix)]
            if status.core_dumped() {
                label.push_str(" (core dumped)");
            }
            (eff, label)
        }
        (None, None) => (1, "exit unknown".to_string()),
    };
    let note = match effective {
        0 => masked_note(command, pipe_stages),
        255 if kills_remote_shell(command) => Some(
            "exit 255: over ssh, `pkill -f` also matches the remote shell that runs it and drops the connection; write the pattern as `[n]ame`".to_string(),
        ),
        _ => None,
    };
    let answer = (effective == 1)
        .then(|| answered_no(command, pipe_stages, silent))
        .flatten();
    if let Some(answer) = answer {
        label.push_str(&format!(" ({answer})"));
    }
    ExitReport {
        label,
        failed: note.is_some() || (effective != 0 && answer.is_none()),
        note,
        code: effective,
    }
}

fn kills_remote_shell(command: &str) -> bool {
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | ';' | '&' | '|'))
        .collect();
    words.contains(&"ssh")
        && words
            .windows(2)
            .any(|w| w[0] == "pkill" && w[1].starts_with('-') && w[1].contains('f'))
}

fn signal_name(sig: i32) -> String {
    let name = match sig {
        1 => "HUP",
        2 => "INT",
        3 => "QUIT",
        6 => "ABRT",
        9 => "KILL",
        11 => "SEGV",
        13 => "PIPE",
        14 => "ALRM",
        15 => "TERM",
        24 => "XCPU",
        25 => "XFSZ",
        _ => return format!("SIG{sig}"),
    };
    format!("SIG{name}")
}

fn base_head(cmd: &str) -> &str {
    let head = cmd.split_whitespace().next().unwrap_or("");
    head.rsplit('/').next().unwrap_or(head)
}

fn exit_one_meaning(cmd: &str) -> Option<&'static str> {
    let mut words = cmd.split_whitespace();
    let head = words.next()?;
    match (head.rsplit('/').next()?, words.next()) {
        ("grep" | "egrep" | "fgrep" | "zgrep" | "rg" | "pgrep", _) | ("git", Some("grep")) => {
            Some("no match")
        }
        ("diff" | "cmp", _) | ("git", Some("diff")) => Some("files differ"),
        ("test" | "[" | "[[", _) => Some("false"),
        _ => None,
    }
}

fn answered_no(command: &str, stages: Option<&[i32]>, silent: bool) -> Option<&'static str> {
    if command.contains("set -") || command.contains("exit") {
        return None;
    }
    let last = last_pipeline(command.trim_end());
    let only_cds = last
        .required
        .iter()
        .all(|step| step.starts_with("cd ") && !step.contains('>'));
    if last.alternative || !only_cds || !(last.required.is_empty() || silent) {
        return None;
    }
    let (end, before) = last.stages.split_last()?;
    let answer = exit_one_meaning(end)?;
    let clean = before.is_empty()
        || stages.is_some_and(|codes| {
            codes.len() == last.stages.len()
                && before
                    .iter()
                    .zip(codes)
                    .all(|(seg, c)| stage_passed(seg, *c))
        });
    clean.then_some(answer)
}

fn stage_passed(cmd: &str, code: i32) -> bool {
    const SIGPIPE: i32 = 128 + 13;
    code == 0 || code == SIGPIPE || (code == 1 && exit_one_meaning(cmd).is_some())
}

fn masked_note(command: &str, stages: Option<&[i32]>) -> Option<String> {
    let segs = split_pipeline(command.trim_end());
    let stages = stages.filter(|s| segs.len() > 1 && s.len() == segs.len())?;
    let failed: Vec<String> = segs
        .iter()
        .zip(stages)
        .take(segs.len() - 1)
        .filter(|(seg, c)| !stage_passed(seg, **c))
        .map(|(seg, c)| format!("`{}` failed (exit {c})", base_head(seg)))
        .collect();
    (!failed.is_empty()).then(|| failed.join(", "))
}
