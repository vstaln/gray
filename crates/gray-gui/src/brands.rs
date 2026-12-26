use gpui_kit::component::IconNamed;
use gpui_kit::*;

use crate::icons::GIcon;
use crate::plugins;
use crate::theme::{Ink, px};

macro_rules! drawings {
    ($($name:literal),* $(,)?) => {
        pub fn drawing(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/brands/", $name, ".svg"))),)*
                "antigravity-color" => {
                    Some(include_bytes!("../assets/brands/antigravity-color.png"))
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
    "cloudflare",
    "cohere",
    "discord",
    "docker",
    "figma",
    "github",
    "gitlab",
    "gmail",
    "googledrive",
    "groq",
    "huggingface",
    "hunyuan",
    "jira",
    "linear",
    "meta",
    "microsoft",
    "minimax",
    "mistral",
    "mongodb",
    "neon",
    "notion",
    "nvidia",
    "obsidian",
    "openrouter",
    "perplexity",
    "postgresql",
    "posthog",
    "redis",
    "sentry",
    "shopify",
    "slack",
    "stripe",
    "supabase",
    "telegram",
    "todoist",
    "unity",
    "vercel",
    "voyage",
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

pub fn model(id: &str, name: &str, from: &str) -> Option<&'static str> {
    let short = id.rsplit('/').next().unwrap_or(id);
    known(MAKERS, short)
        .or_else(|| known(MAKERS, name))
        .or_else(|| known(MAKERS, id))
        .or_else(|| provider(from, ""))
}

pub fn serving(id: &str, name: &str, from: &str) -> Option<&'static str> {
    provider(from, name)
        .filter(|p| *p == "antigravity")
        .or_else(|| model(id, name, from))
}

pub fn server(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    let name = name.trim_end_matches("-mcp").trim_start_matches("mcp-");
    let named = |(_, words): &&(&str, &[&str])| words.contains(&name);
    SERVERS.iter().find(named).map(|(brand, _)| *brand)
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
