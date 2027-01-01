use std::io::{IsTerminal, Write, stdin, stdout};

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

use crate::calendar::fetch;
use crate::ics::Calendar;
use crate::imap::Mailbox;
use crate::store::{Account, folder, put, settings};

const HOSTS: [(&str, &str); 10] = [
    ("gmail.com", "imap.gmail.com"),
    ("googlemail.com", "imap.gmail.com"),
    ("icloud.com", "imap.mail.me.com"),
    ("me.com", "imap.mail.me.com"),
    ("mac.com", "imap.mail.me.com"),
    ("yahoo.com", "imap.mail.yahoo.com"),
    ("fastmail.com", "imap.fastmail.com"),
    ("gmx.com", "imap.gmx.com"),
    ("zoho.com", "imap.zoho.com"),
    ("aol.com", "imap.aol.com"),
];
const NOTHING: &str = "Nothing was changed.";

fn ask(what: &str) -> Result<String, String> {
    print!("{what}: ");
    let _ = stdout().flush();
    let mut said = String::new();
    match stdin().read_line(&mut said) {
        Ok(1..) => Ok(said.trim().into()),
        _ => Err(NOTHING.into()),
    }
}

fn hidden(what: &str) -> Result<String, String> {
    print!("{what}: ");
    let _ = stdout().flush();
    enable_raw_mode().map_err(|e| e.to_string())?;
    let mut said = String::new();
    let done = loop {
        match read() {
            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Enter => break true,
                KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    break false;
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => said.clear(),
                KeyCode::Char(c) => said.push(c),
                KeyCode::Backspace => drop(said.pop()),
                _ => {}
            },
            Ok(Event::Paste(text)) => said.push_str(&text),
            Ok(_) => {}
            Err(_) => break false,
        }
    };
    let _ = disable_raw_mode();
    println!();
    if done {
        Ok(said.trim().into())
    } else {
        Err(NOTHING.into())
    }
}

pub fn setup() -> Result<String, String> {
    if !stdin().is_terminal() {
        return Err("run `gray mail setup` in a terminal".into());
    }
    println!(
        "Gray will read your mail and calendar. It can't send, move or delete anything.\n\
         What it reads goes to the AI you use in Gray. Press Enter to skip a question.\n"
    );
    let mut about = settings();
    let address = ask("Mail address")?;
    if !address.is_empty() {
        let domain = address.rsplit('@').next().unwrap_or("").to_lowercase();
        if matches!(
            domain.as_str(),
            "outlook.com" | "hotmail.com" | "live.com" | "msn.com"
        ) {
            return Err(
                "Microsoft no longer lets programs read these mailboxes with a password, \
                        so this one can't be used."
                    .into(),
            );
        }
        let host = match HOSTS.iter().find(|(one, _)| *one == domain) {
            Some((_, host)) => host.to_string(),
            None => ask("Your provider's IMAP server, such as imap.example.com\n\
                 (for Proton Mail Bridge, 127.0.0.1:1143)")?,
        };
        println!(
            "Use an app password, not your normal one. Your provider makes one under its security \
             settings.\nFor Google that is myaccount.google.com/apppasswords, which needs 2-Step \
             Verification."
        );
        let mut password = hidden("App password (nothing shows while you type)")?;
        if host == "imap.gmail.com" {
            password = password.replace(' ', "");
        }
        let account = Account {
            address,
            host,
            password,
        };
        Mailbox::open(&account)?.examine("INBOX")?;
        about.mail = Some(account);
        println!("The mailbox opens.\n");
    }
    println!(
        "For the calendar, use its private address. In Google Calendar on a computer: Settings, \
         your calendar,\nIntegrate calendar, Secret address in iCal format. Whoever has it can \
         read that calendar."
    );
    let mut urls = Vec::new();
    loop {
        let url = hidden("Private address of a calendar (nothing shows), or Enter to finish")?;
        let url = match url.strip_prefix("webcal://") {
            _ if url.is_empty() => break,
            Some(rest) => format!("https://{rest}"),
            None => url,
        };
        if !url.starts_with("https://") {
            println!("It has to start with https://");
            continue;
        }
        match fetch(&url) {
            Ok(text) => {
                println!(
                    "It opens, with {} events.",
                    Calendar::parse(&text).events.len()
                );
                urls.push(url);
            }
            Err(e) => println!("Not added: {e}"),
        }
    }
    if !urls.is_empty() {
        about.calendars = urls;
    }
    put(
        "settings.json",
        &serde_json::to_string_pretty(&about).map_err(|e| e.to_string())?,
    )?;
    let _ = std::fs::remove_file(folder().join("unread.json"));
    Ok("Done. Ask in any chat: \"what's on today, and who is waiting for an answer?\"".into())
}
