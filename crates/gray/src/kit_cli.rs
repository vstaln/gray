use std::io::{BufRead, BufReader, IsTerminal, Read, Write};

use serde_json::{Value, json};

const USAGE: &str = "Usage:
  kit                       list available kit tools
  kit --list                list available kit tools
  kit search <query>        search tools by keyword
  kit <tool> --help         show a tool's flags
  kit <tool> --flag value   run a tool (nested input: a JSON object on stdin via <<'EOF')
  kit <server>              list an MCP server's tools
  kit <server> <tool> ...   run an MCP server tool";

fn send_request(req: &Value) -> anyhow::Result<Value> {
    let sock = std::env::var("GRAY_KIT_SOCK")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!("GRAY_KIT_SOCK is not set — run `kit` inside a live Gray session")
        })?;
    let mut payload = req.clone();
    if let Ok(tok) = std::env::var("GRAY_KIT_TOKEN")
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("token".to_string(), Value::String(tok));
    }
    let mut line = serde_json::to_vec(&payload)?;
    line.push(b'\n');

    #[cfg(unix)]
    let raw = {
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(&sock)?;
        stream.write_all(&line)?;
        stream.flush()?;
        let mut reader = BufReader::new(stream);
        let mut resp = String::new();
        reader.read_line(&mut resp)?;
        resp
    };

    #[cfg(not(unix))]
    let raw = {
        let mut stream = std::net::TcpStream::connect(&sock)?;
        stream.write_all(&line)?;
        stream.flush()?;
        let mut reader = BufReader::new(stream);
        let mut resp = String::new();
        reader.read_line(&mut resp)?;
        resp
    };

    if raw.trim().is_empty() {
        anyhow::bail!("kit host closed connection without a reply");
    }
    Ok(serde_json::from_str(&raw)?)
}

fn read_piped_stdin() -> anyhow::Result<Option<String>> {
    if std::io::stdin().is_terminal() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(None);
    }
    let text = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("invalid UTF-8 on stdin"))?;
    Ok(Some(text))
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let first = args.first().map(String::as_str);
    if matches!(first, Some("-h") | Some("--help")) {
        println!("{USAGE}");
        return Ok(());
    }
    if let (Some("--shell"), Some(id)) = (first, args.get(1)) {
        let reply = send_request(&json!({
            "action": "shell",
            "target": id,
            "cwd": std::env::current_dir()?,
        }))?;
        if let Some(error) = reply["error"].as_str() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        println!("{}", reply["content"].as_str().unwrap_or_default());
        std::process::exit(reply["code"].as_i64().unwrap_or(1) as i32);
    }
    let req = match first {
        None | Some("--list") | Some("list") => json!({"action": "list"}),
        Some("search") => {
            let query = args[1..].join(" ");
            json!({"action": "search", "target": query})
        }
        Some("help") | Some("open") => {
            if args.len() < 2 {
                println!("{USAGE}");
                return Ok(());
            }
            json!({"action": "help", "argv": &args[1..]})
        }
        Some(_) => {
            if args.iter().any(|a| a == "--help" || a == "-h") {
                let target_argv: Vec<String> = args
                    .iter()
                    .take_while(|a| *a != "--help" && *a != "-h")
                    .cloned()
                    .collect();
                json!({"action": "help", "argv": target_argv, "help_flag": !args.iter().any(|a| a == "-h")})
            } else {
                let mut req = json!({"action": "run", "argv": args});
                if let Some(stdin_text) = read_piped_stdin()? {
                    req["stdin"] = Value::String(stdin_text);
                }
                req
            }
        }
    };

    let mut reply = send_request(&req)?;
    if let Some(name) = reply["run_help"].as_str() {
        reply = send_request(&json!({
            "action": "run", "argv": args, "run_help": name,
            "turn": reply["turn"], "stdin": read_piped_stdin()?,
        }))?;
    }
    let ok = reply.get("ok").and_then(Value::as_bool).unwrap_or(false);
    if let Some(text) = reply.get("text").and_then(Value::as_str) {
        print!("{text}");
        if !text.ends_with('\n') {
            println!();
        }
        return Ok(());
    }
    if let Some(content) = reply.get("content").and_then(Value::as_str) {
        if ok {
            print!("{content}");
            if !content.ends_with('\n') {
                println!();
            }
            return Ok(());
        }
        eprintln!("{content}");
        std::process::exit(1);
    }
    if let Some(err) = reply.get("error").and_then(Value::as_str) {
        eprintln!("{err}");
        std::process::exit(1);
    }
    if !ok {
        std::process::exit(1);
    }
    Ok(())
}
