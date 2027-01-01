use std::sync::RwLock;

use gpui_kit::component::IconNamed;
use gpui_kit::*;

use crate::art::icons::GIcon;
use crate::config::prefs::{gray_home, read_object};
use crate::extend::plugins;
use crate::look::theme::{Ink, px};

macro_rules! drawings {
    ($($name:literal),* $(,)?) => {
        pub fn drawing(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../../assets/brands/", $name, ".svg"))),)*
                "antigravity-color" => {
                    Some(include_bytes!("../../assets/brands/antigravity-color.png"))
                }
                _ => plugins::drawing(name).map(str::as_bytes),
            }
        }
    };
}

drawings![
    "airtable",
    "apify",
    "atlassian",
    "aws",
    "baai",
    "blender",
    "c",
    "cloudflare",
    "cohere",
    "cplusplus",
    "css",
    "discord",
    "docker",
    "email",
    "figma",
    "fireworks",
    "fusion",
    "gchat",
    "github",
    "gitlab",
    "gmail",
    "gnubash",
    "go",
    "googledrive",
    "groq",
    "html5",
    "huggingface",
    "hunyuan",
    "irc",
    "javascript",
    "jira",
    "json",
    "kotlin",
    "linear",
    "lua",
    "manus",
    "markdown",
    "mastodon",
    "matrix",
    "mattermost",
    "meta",
    "microsoft",
    "minimax",
    "mistral",
    "mongodb",
    "neon",
    "notion",
    "ntfy",
    "nvidia",
    "obsidian",
    "openclaw",
    "openjdk",
    "openrouter",
    "perplexity",
    "php",
    "postgresql",
    "posthog",
    "python",
    "react",
    "redis",
    "ruby",
    "rust",
    "sentry",
    "shopify",
    "signal",
    "slack",
    "stripe",
    "supabase",
    "swift",
    "telegram",
    "todoist",
    "toml",
    "twilio",
    "typescript",
    "unity",
    "vercel",
    "voyage",
    "whatsapp",
    "yaml",
];

const MAKERS: &[(&str, &[&str])] = &[
    ("claude", &["claude", "opus", "sonnet", "haiku", "fable"]),
    ("deepseek", &["deepseek"]),
    ("nvidia", &["nemotron", "nvidia"]),
    ("nous", &["hermes"]),
    ("chatgpt", &["gpt", "codex", "text-embedding"]),
    ("gemini", &["gemini", "gemma"]),
    ("grok", &["grok"]),
    ("zai", &["glm"]),
    ("kimi", &["kimi", "moonshot"]),
    ("qwen", &["qwen", "qwq", "gte-"]),
    ("muse", &["muse"]),
    ("devin", &["swe-"]),
    ("minimax", &["minimax"]),
    (
        "mistral",
        &["mistral", "codestral", "devstral", "magistral"],
    ),
    ("meta", &["llama", "meta-"]),
    ("cohere", &["cohere", "command-"]),
    ("hunyuan", &["hunyuan", "hy3", "hy4"]),
    ("voyage", &["voyage"]),
    ("baai", &["bge-"]),
    ("aws", &["amazon", "nova-"]),
    ("microsoft", &["phi-"]),
    ("perplexity", &["sonar"]),
];

const PROVIDERS: &[(&str, &[&str])] = &[
    ("antigravity", &["antigravity"]),
    ("claude", &["claude", "anthropic"]),
    ("codex", &["codex"]),
    ("copilot", &["copilot"]),
    ("cursor", &["cursor"]),
    ("devin", &["devin"]),
    ("cline", &["cline"]),
    ("gray", &["gray"]),
    ("neon", &["neon"]),
    ("opencode", &["opencode"]),
    ("openrouter", &["openrouter"]),
    ("fireworks", &["fireworks"]),
    ("chatgpt", &["openai", "chatgpt"]),
    ("gemini", &["gemini", "google", "vertex"]),
    ("grok", &["grok", "xai"]),
    ("groq", &["groq"]),
    ("kimi", &["kimi", "moonshot"]),
    ("zai", &["zai", "z.ai", "zhipu"]),
    ("qwen", &["qwen", "alibaba", "dashscope"]),
    ("deepseek", &["deepseek"]),
    ("mistral", &["mistral"]),
    ("minimax", &["minimax"]),
    ("nvidia", &["nvidia"]),
    ("nous", &["nous"]),
    ("cohere", &["cohere"]),
    ("perplexity", &["perplexity"]),
    ("huggingface", &["huggingface"]),
    ("aws", &["bedrock"]),
    ("microsoft", &["azure"]),
    ("muse", &["muse"]),
    ("lmstudio", &["lmstudio", "lm studio"]),
    ("ollama", &["ollama"]),
];

const SERVERS: &[(&str, &[&str])] = &[
    ("airtable", &["airtable"]),
    ("apify", &["apify"]),
    ("atlassian", &["atlassian", "confluence"]),
    ("aws", &["aws"]),
    ("blender", &["blender"]),
    ("cloudflare", &["cloudflare"]),
    ("discord", &["discord"]),
    ("docker", &["docker"]),
    ("figma", &["figma"]),
    ("github", &["github"]),
    ("gitlab", &["gitlab"]),
    ("gmail", &["gmail"]),
    ("googledrive", &["googledrive", "gdrive", "google-drive"]),
    ("gray", &["gray"]),
    ("huggingface", &["huggingface", "hf"]),
    ("jira", &["jira"]),
    ("linear", &["linear"]),
    ("mongodb", &["mongodb"]),
    ("neon", &["neon"]),
    ("notion", &["notion"]),
    ("obsidian", &["obsidian"]),
    ("perplexity", &["perplexity"]),
    ("postgresql", &["postgres", "postgresql"]),
    ("posthog", &["posthog"]),
    ("redis", &["redis"]),
    ("sentry", &["sentry"]),
    ("shopify", &["shopify"]),
    ("slack", &["slack"]),
    ("stripe", &["stripe"]),
    ("supabase", &["supabase"]),
    ("telegram", &["telegram"]),
    ("todoist", &["todoist"]),
    ("unity", &["unity"]),
    ("vercel", &["vercel"]),
];

fn known(table: &[(&'static str, &[&str])], text: &str) -> Option<&'static str> {
    let text = text.to_lowercase();
    let named = |(_, words): &&(&str, &[&str])| words.iter().any(|w| text.contains(w));
    table.iter().find(named).map(|(brand, _)| *brand)
}

pub fn provider(id: &str, name: &str) -> Option<&'static str> {
    known(PROVIDERS, name).or_else(|| known(PROVIDERS, id))
}

fn fused(id: &str, name: &str) -> bool {
    id == "gray-fusion" || matches!(name, "Fusion" | "Devin Fusion")
}

pub fn model(id: &str, name: &str, from: &str) -> Option<&'static str> {
    if fused(id, name) {
        return Some("fusion");
    }
    let short = id.rsplit('/').next().unwrap_or(id);
    known(MAKERS, short)
        .or_else(|| known(MAKERS, name))
        .or_else(|| known(MAKERS, id))
        .or_else(|| provider(from, ""))
}

pub fn serving(id: &str, name: &str, from: &str) -> Option<&'static str> {
    provider(from, name)
        .filter(|p| *p == "antigravity" && !fused(id, name))
        .or_else(|| model(id, name, from))
}

pub fn server(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    let name = name.trim_end_matches("-mcp").trim_start_matches("mcp-");
    let named = |(_, words): &&(&str, &[&str])| words.contains(&name);
    SERVERS.iter().find(named).map(|(brand, _)| *brand)
}

static CONNECTED: RwLock<Vec<String>> = RwLock::new(Vec::new());

pub fn reload() {
    let listed = read_object(&gray_home().join("mcp.json")).unwrap_or_default();
    let servers = listed.get("mcpServers").and_then(|s| s.as_object());
    let names = servers.into_iter().flatten().map(|(name, _)| name);
    if let Ok(mut all) = CONNECTED.write() {
        *all = names.map(|name| name.to_lowercase()).collect();
    }
}

pub fn connected(name: &str) -> Option<&'static str> {
    let first = |server: &String| server.split(['-', '_']).next() == Some(name);
    server(name).or_else(|| {
        let all = CONNECTED.read().ok()?;
        all.iter().any(|s| s == name || first(s)).then_some("mcp")
    })
}

pub fn drawn(name: &str) -> bool {
    matches!(name, "antigravity" | "gray") || drawing(name).is_some()
}

pub fn logo(brand: Option<&str>, size: f32, ink: &Ink) -> AnyElement {
    if brand == Some("antigravity") {
        return img("brands/antigravity-color")
            .flex_none()
            .size(px(size))
            .into_any_element();
    }
    let path = brand.map_or_else(|| GIcon::Bot.path(), path);
    let drawn = mark(path, size, ink);
    match brand {
        Some("claude") => drawn.text_color(rgb(0xd97757)).into_any_element(),
        _ => drawn.into_any_element(),
    }
}

pub fn path(brand: &str) -> SharedString {
    match brand {
        "gray" => "icons/gray-logo.svg".into(),
        name => format!("brands/{name}").into(),
    }
}

pub fn mark(path: SharedString, size: f32, ink: &Ink) -> Svg {
    svg()
        .flex_none()
        .path(path)
        .size(px(size))
        .text_color(ink.text)
}

pub fn file(name: &str) -> Option<(&'static str, Hsla)> {
    let (_, end) = name.rsplit_once('.')?;
    let (brand, color) = match end.to_ascii_lowercase().as_str() {
        "rs" => ("rust", 0xe07a5f),
        "ts" => ("typescript", 0x4ea1f3),
        "js" | "mjs" | "cjs" => ("javascript", 0xe6c35c),
        "tsx" | "jsx" => ("react", 0x5cc8e6),
        "py" => ("python", 0x5da9e9),
        "go" => ("go", 0x4dc4d6),
        "md" | "markdown" => ("markdown", 0x9aa5b1),
        "json" | "jsonl" => ("json", 0xd9a74a),
        "toml" => ("toml", 0xc389e6),
        "yaml" | "yml" => ("yaml", 0xc389e6),
        "sh" | "bash" | "zsh" => ("gnubash", 0x6ec97c),
        "css" | "scss" => ("css", 0x9d7be0),
        "html" | "htm" => ("html5", 0xe07a5f),
        "c" | "h" => ("c", 0x7ca2e8),
        "cc" | "cpp" | "hpp" => ("cplusplus", 0x7ca2e8),
        "java" => ("openjdk", 0xe0895c),
        "kt" => ("kotlin", 0xa67be8),
        "swift" => ("swift", 0xe0895c),
        "rb" => ("ruby", 0xd95f6b),
        "php" => ("php", 0x8f95d9),
        "lua" => ("lua", 0x7ca2e8),
        _ => return None,
    };
    Some((brand, rgb(color).into()))
}
