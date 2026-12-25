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
    "aws",
    "baai",
    "cohere",
    "groq",
    "huggingface",
    "hunyuan",
    "meta",
    "microsoft",
    "minimax",
    "mistral",
    "neon",
    "nvidia",
    "openrouter",
    "perplexity",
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

pub fn logo(brand: Option<&str>, size: f32, ink: &Ink) -> AnyElement {
    if brand == Some("antigravity") {
        return img("brands/antigravity-color")
            .flex_none()
            .size(px(size))
            .into_any_element();
    }
    let path = match brand {
        Some("gray") => "icons/gray-logo.svg".into(),
        Some(name) => format!("brands/{name}").into(),
        None => GIcon::Bot.path(),
    };
    let drawn = mark(path, size, ink);
    match brand {
        Some("claude") => drawn.text_color(rgb(0xd97757)).into_any_element(),
        _ => drawn.into_any_element(),
    }
}

pub fn mark(path: SharedString, size: f32, ink: &Ink) -> Svg {
    svg()
        .flex_none()
        .path(path)
        .size(px(size))
        .text_color(ink.text)
}
