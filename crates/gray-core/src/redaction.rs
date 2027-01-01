use std::borrow::Cow;
use std::collections::BTreeSet;

pub const REDACTION_ABSOLUTE_PATH: &str = "absolute_path";
pub const REDACTION_RELATIVE_PATH: &str = "relative_path";
pub const REDACTION_SECRET: &str = "secret";

const PATH_PLACEHOLDER: &str = "<path>";

const SLASH_COMMANDS: &[&str] = &["/compact", "/models", "/new"];

pub const REDACTED: &str = "<redacted>";

const SECRET_NAME_MARKERS: &[&str] = &[
    "api_key",
    "api-key",
    "apikey",
    "secret",
    "token",
    "password",
    "passwd",
    "credential",
    "authorization",
    "auth_token",
    "access_key",
    "private_key",
    "session_key",
    "cookie",
];

const SECRET_VALUE_PREFIXES: &[&str] = &[
    "fw_",
    "sk-",
    "sk_",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
    "xapp-",
];

const AUTH_SCHEMES: &[&str] = &["Bearer", "Basic", "Digest", "Token"];

const SELF_EVIDENT_AUTH_SCHEME: &str = "Bearer";

const AWS_KEY_ID_PREFIXES: &[&str] = &[
    "AKIA", "ASIA", "AGPA", "AIDA", "AROA", "ANPA", "ANVA", "ASCA", "ABIA", "ACCA",
];

const AWS_KEY_ID_LEN: usize = 20;

const CREDENTIAL_VALUE_MIN_LEN: usize = 16;

const TOKEN_OPENERS: &[u8] = b"([\"'<`*";
const TOKEN_CLOSERS: &[u8] = b",.;:)]\"'>!?`*";
const QUOTES: &[u8] = b"\"'`";
const VALUE_OPENERS: &[u8] = b"([{<\"'`\\";
const VALUE_CLOSERS: &[u8] = b".,;)]}>\"'`\\";

const TYPE_NAMES: &[&str] = &[
    "String",
    "str",
    "string",
    "bool",
    "boolean",
    "number",
    "bytes",
    "Option",
    "Optional",
    "Vec",
    "Cow",
    "Box",
    "Arc",
    "Result",
    "SecretString",
    "SecretStr",
];

const CODE_ROOTS: &[&str] = &[
    "self", "this", "config", "cfg", "env", "process", "os", "args", "opts", "options", "settings",
    "params", "req", "request",
];
const PATH_OPENERS: &[u8] = b"([{\"'<`";
const PATH_CLOSERS: &[u8] = b",;:.)]}\"'>`!?";

const SUSPECT_STARTS: [bool; 256] = {
    let mut starts = [false; 256];
    let mut at = 0;
    while at < TOKEN_OPENERS.len() {
        starts[TOKEN_OPENERS[at] as usize] = true;
        at += 1;
    }
    mark_starts(&mut starts, SECRET_VALUE_PREFIXES);
    mark_starts(&mut starts, AUTH_SCHEMES);
    mark_starts(&mut starts, AWS_KEY_ID_PREFIXES);
    starts
};

const fn mark_starts(starts: &mut [bool; 256], words: &[&str]) {
    let mut at = 0;
    while at < words.len() {
        let first = words[at].as_bytes()[0];
        starts[first.to_ascii_lowercase() as usize] = true;
        starts[first.to_ascii_uppercase() as usize] = true;
        at += 1;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redaction {
    text: String,
    kinds: BTreeSet<&'static str>,
}

impl Redaction {
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn into_text(self) -> String {
        self.text
    }

    #[must_use]
    pub fn redacted(&self) -> bool {
        !self.kinds.is_empty()
    }

    #[must_use]
    pub fn has_secret(&self) -> bool {
        self.kinds.contains(REDACTION_SECRET)
    }

    #[must_use]
    pub fn kinds(&self) -> Vec<String> {
        self.kinds.iter().map(|k| k.to_string()).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CredentialArm {
    None,

    IfShaped,

    Certain,
}

impl CredentialArm {
    const fn is_armed(self) -> bool {
        !matches!(self, Self::None)
    }
}

struct TokenOutcome {
    text: Option<Cow<'static, str>>,

    arm: CredentialArm,
}

impl TokenOutcome {
    const fn keep() -> Self {
        Self {
            text: None,
            arm: CredentialArm::None,
        }
    }

    const fn keep_and_arm(arm: CredentialArm) -> Self {
        Self { text: None, arm }
    }

    fn replace(text: impl Into<Cow<'static, str>>) -> Self {
        Self {
            text: Some(text.into()),
            arm: CredentialArm::None,
        }
    }
}

#[must_use]
pub fn redact_for_disclosure(input: &str) -> Redaction {
    redact_impl(input, true)
}

#[must_use]
pub fn redact_secrets(input: &str) -> Redaction {
    redact_impl(input, false)
}

fn redact_impl(input: &str, paths: bool) -> Redaction {
    let bytes = input.as_bytes();
    let mut kinds = BTreeSet::new();
    let mut out = String::with_capacity(input.len());
    let mut copied = 0;
    let mut arm = CredentialArm::None;
    let mut start = 0;

    while start < bytes.len() {
        let (end, marked) = token_end(bytes, start);
        let token = &input[start..end];
        let suspect = marked || arm.is_armed() || SUSPECT_STARTS[bytes[start] as usize];
        if !token.is_empty() && suspect {
            let outcome = if arm.is_armed() && is_auth_scheme(token) {
                TokenOutcome::keep_and_arm(match is_canonical_auth_scheme(token) {
                    true => CredentialArm::Certain,
                    false => arm,
                })
            } else if arm == CredentialArm::Certain
                || (arm.is_armed() && looks_like_credential_value(token))
            {
                let next = || next_token(input, end);
                hide_value("", token, true, next, &mut kinds, paths)
            } else {
                redact_token(token, || next_token(input, end), &mut kinds, paths)
            };
            arm = outcome.arm;
            if let Some(text) = outcome.text {
                out.push_str(&input[copied..start]);
                out.push_str(&text);
                copied = end;
            }
        }
        if matches!(bytes.get(end), Some(b'\n' | b'\r')) {
            arm = CredentialArm::None;
        }
        start = end + 1;
    }

    out.push_str(&input[copied..]);
    Redaction { text: out, kinds }
}

fn token_end(bytes: &[u8], start: usize) -> (usize, bool) {
    let mut marked = false;
    for (at, byte) in bytes[start..].iter().enumerate() {
        match byte {
            b' ' | b'\t' | b'\r' | b'\n' => return (start + at, marked),
            b'=' | b':' | b'/' | b'\\' => marked = true,
            _ => {}
        }
    }
    (bytes.len(), marked)
}

fn next_token(input: &str, end: usize) -> Option<&str> {
    let rest = input[end..].trim_start_matches([' ', '\t']);
    let (len, _) = token_end(rest.as_bytes(), 0);
    (len > 0).then(|| &rest[..len])
}

fn names_a_secret(name: &str) -> bool {
    let name = name.as_bytes();
    (0..name.len()).any(|at| {
        SECRET_NAME_MARKERS.iter().any(|marker| {
            name[at] | 0x20 == marker.as_bytes()[0] && starts_with_ignore_case(&name[at..], marker)
        })
    })
}

fn starts_with_ignore_case(text: &[u8], prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn has_secret_prefix(value: &str) -> bool {
    SECRET_VALUE_PREFIXES
        .iter()
        .any(|prefix| starts_with_ignore_case(value.as_bytes(), prefix))
}

fn trim_token<'a>(token: &'a str, openers: &[u8], closers: &[u8]) -> &'a str {
    let bytes = token.as_bytes();
    let from = bytes.iter().position(|b| !openers.contains(b));
    let from = from.unwrap_or(bytes.len());
    let to = bytes[from..].iter().rposition(|b| !closers.contains(b));
    &token[from..to.map_or(from, |at| from + at + 1)]
}

fn redact_token<'a>(
    token: &str,
    next: impl Fn() -> Option<&'a str>,
    kinds: &mut BTreeSet<&'static str>,
    paths: bool,
) -> TokenOutcome {
    for separator in ['=', ':'] {
        let Some((name, value)) = token.split_once(separator) else {
            continue;
        };
        if names_a_secret(last_word(name)) {
            if is_placeholder(name, value) {
                return TokenOutcome::keep();
            }
            if is_auth_scheme(value) {
                return TokenOutcome::keep_and_arm(if is_canonical_auth_scheme(value) {
                    CredentialArm::Certain
                } else {
                    CredentialArm::IfShaped
                });
            }

            if value.is_empty() {
                return if next()
                    .is_some_and(|next| is_auth_scheme(next) || looks_like_credential_value(next))
                {
                    TokenOutcome::keep_and_arm(CredentialArm::IfShaped)
                } else {
                    TokenOutcome::keep()
                };
            }
            if not_a_secret_value(value) || refers_to_code(value) {
                return TokenOutcome::keep();
            }
            let head = &token[..token.len() - value.len()];
            return hide_value(head, value, false, next, kinds, paths);
        }

        if paths && let Some(kind) = classify_path(value) {
            kinds.insert(kind);
            return TokenOutcome::replace(format!("{name}{separator}{PATH_PLACEHOLDER}"));
        }
    }

    if unwrap_token(token) == SELF_EVIDENT_AUTH_SCHEME {
        return TokenOutcome::keep_and_arm(CredentialArm::Certain);
    }
    if is_auth_scheme(token) && next().is_some_and(looks_like_credential_value) {
        return TokenOutcome::keep_and_arm(CredentialArm::IfShaped);
    }

    let after = token.find(['=', ':']).map_or(token, |at| &token[at + 1..]);
    if has_secret_prefix(unwrap_token(after)) {
        let head = &token[..token.len() - after.len()];
        return hide_value(head, after, true, next, kinds, paths);
    }
    if has_secret_prefix(unwrap_token(token)) || looks_like_aws_access_key(token) {
        return hide_value("", token, true, next, kinds, paths);
    }

    if paths && let Some(kind) = classify_path(token) {
        kinds.insert(kind);
        return TokenOutcome::replace(PATH_PLACEHOLDER);
    }

    TokenOutcome::keep()
}

fn last_word(name: &str) -> &str {
    let name = name.trim_end_matches(['"', '\'', '`', '\\', ')', ']', '*']);
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
    &name[name.trim_end_matches(part).len()..]
}

fn value_span(value: &str, opaque: bool) -> Option<(usize, usize)> {
    let bytes = value.as_bytes();
    let from = bytes.iter().position(|b| !VALUE_OPENERS.contains(b))?;
    let slashes = |at: usize| {
        let before = bytes[..at].iter().rev();
        before.take_while(|b| **b == b'\\').count()
    };
    let opener = bytes[..from].iter().rposition(|b| QUOTES.contains(b));
    let closing = match opener {
        Some(at) => {
            let depth = slashes(at);
            (from..bytes.len()).find(|&i| {
                let escapes = slashes(i);
                bytes[i] == bytes[at]
                    && if depth == 0 {
                        escapes % 2 == 0
                    } else {
                        escapes <= depth
                    }
            })
        }
        None if opaque => (from..bytes.len()).find(|&i| QUOTES.contains(&bytes[i])),
        None => None,
    };
    let to = match closing {
        Some(at) => at - slashes(at),
        None if opener.is_some() => bytes.len(),
        None => {
            let last = bytes.iter().rposition(|b| !VALUE_CLOSERS.contains(b));
            last.map_or(from, |at| at + 1)
        }
    };
    let held = value.get(from..to)?;
    held.contains(char::is_alphanumeric).then_some((from, to))
}

fn hide_value<'a>(
    head: &str,
    value: &str,
    opaque: bool,
    next: impl Fn() -> Option<&'a str>,
    kinds: &mut BTreeSet<&'static str>,
    paths: bool,
) -> TokenOutcome {
    let bare = value.trim_start_matches(['"', '\'', '`', '\\']);
    if names_a_variable(bare) || (opaque && (bare.starts_with(['<', '{']) || is_prose(value))) {
        return TokenOutcome::keep();
    }
    let Some((from, to)) = value_span(value, opaque) else {
        return TokenOutcome::keep();
    };
    kinds.insert(REDACTION_SECRET);
    let rest = &value[to..];
    let after = match rest.contains(['=', ':']) {
        true => redact_token(rest, &next as &dyn Fn() -> Option<&'a str>, kinds, paths),
        false => TokenOutcome::keep(),
    };
    let tail = after.text.as_deref().unwrap_or(rest);
    TokenOutcome {
        text: Some(format!("{head}{}{REDACTED}{tail}", &value[..from]).into()),
        arm: after.arm,
    }
}

fn names_a_variable(value: &str) -> bool {
    value.strip_prefix('$').is_some_and(|rest| {
        let name = rest
            .split(['"', '\'', '`', '\\', ',', ';', ')', '}'])
            .next();
        rest.starts_with(['{', '('])
            || name.is_some_and(|n| {
                !n.is_empty()
                    && n.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            })
    })
}

fn is_prose(value: &str) -> bool {
    matches!(
        unwrap_token(value).to_ascii_lowercase().as_str(),
        "token" | "tokens" | "auth" | "authentication" | "scheme" | "header" | "headers"
    )
}

fn refers_to_code(value: &str) -> bool {
    let value = value.trim_start_matches(['&', '*']);
    if !value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return false;
    }
    let ends = |c: char| !(c.is_ascii_alphanumeric() || c == '_');
    let first = value.split(ends).next().unwrap_or_default();
    if TYPE_NAMES.contains(&first) {
        return true;
    }
    let linked = value.contains("::") || value[first.len()..].starts_with(['.', '(', '[']);
    linked
        && !value.contains(|c: char| c.is_ascii_digit())
        && (value.contains("::")
            || CODE_ROOTS.contains(&first)
            || value.split(ends).any(names_a_secret))
}

fn not_a_secret_value(value: &str) -> bool {
    if value.starts_with([':', '{', '$', '<']) {
        return true;
    }
    let v = unwrap_token(value);
    if !v.is_empty() && v.len() < CREDENTIAL_VALUE_MIN_LEN && v.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    matches!(
        v.to_ascii_lowercase().as_str(),
        "none" | "null" | "nil" | "true" | "false" | "undefined"
    )
}

fn is_placeholder(name: &str, value: &str) -> bool {
    let word = last_word(name);
    let before = &name[..name.len() - word.len()];
    let name = match before.ends_with("{{") {
        true => &name[before.len() - 2..],
        false => &name[before.len() - usize::from(before.ends_with('<'))..],
    };
    let close = if name.starts_with("{{") {
        "}}"
    } else if name.starts_with('<') {
        ">"
    } else {
        return false;
    };
    value.split_once(close).is_some_and(|(id, _)| {
        (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn unwrap_token(token: &str) -> &str {
    trim_token(token, TOKEN_OPENERS, TOKEN_CLOSERS)
}

fn is_auth_scheme(token: &str) -> bool {
    let word = unwrap_token(token);
    !word.is_empty()
        && word.chars().all(|ch| ch.is_ascii_alphabetic())
        && AUTH_SCHEMES
            .iter()
            .any(|scheme| scheme.eq_ignore_ascii_case(word))
}

fn is_canonical_auth_scheme(token: &str) -> bool {
    AUTH_SCHEMES.contains(&unwrap_token(token))
}

fn looks_like_credential_value(token: &str) -> bool {
    let value = unwrap_token(token);
    if value.chars().count() < CREDENTIAL_VALUE_MIN_LEN {
        return false;
    }
    let mut has_digit = false;
    let mut has_alpha = false;
    for ch in value.chars() {
        if ch.is_ascii_digit() {
            has_digit = true;
        } else if ch.is_ascii_alphabetic() {
            has_alpha = true;
        } else if !matches!(ch, '-' | '_' | '.' | '=' | '+' | '/' | '~') {
            return false;
        }
    }
    has_digit && has_alpha
}

fn looks_like_aws_access_key(token: &str) -> bool {
    let value = unwrap_token(token);
    if value.len() < AWS_KEY_ID_LEN {
        return false;
    }
    if !AWS_KEY_ID_PREFIXES
        .iter()
        .any(|prefix| value.starts_with(prefix))
    {
        return false;
    }
    value
        .chars()
        .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
}

fn looks_absolute(token: &str) -> bool {
    let trimmed = token.trim_start_matches(['(', '[', '"', '\'']);
    if trimmed.len() < 2 {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix('/') {
        return rest.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_');
    }
    if trimmed.starts_with("~/") || trimmed.starts_with("~\\") {
        return true;
    }
    if trimmed.starts_with("\\\\") {
        return true;
    }
    let mut chars = trimmed.chars();
    matches!(
        (chars.next(), chars.next(), chars.next()),
        (Some(drive), Some(':'), Some('\\' | '/')) if drive.is_ascii_alphabetic()
    )
}

fn classify_path(token: &str) -> Option<&'static str> {
    if !token.contains(['/', '\\']) {
        return None;
    }
    let raw = trim_path_punctuation(token);
    let unescaped = unescape_path(raw);
    let candidate = trim_path_punctuation(&unescaped);
    if candidate.contains("://") || SLASH_COMMANDS.contains(&candidate) {
        return None;
    }

    if looks_absolute(raw) || looks_absolute(candidate) {
        return Some(REDACTION_ABSOLUTE_PATH);
    }
    if looks_relative(candidate) {
        return Some(REDACTION_RELATIVE_PATH);
    }
    None
}

fn trim_path_punctuation(token: &str) -> &str {
    trim_token(token, PATH_OPENERS, PATH_CLOSERS)
}

fn unescape_path(token: &str) -> Cow<'_, str> {
    if !token.contains('\\') {
        return Cow::Borrowed(token);
    }
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.peek() {
            Some('/') => {
                out.push('/');
                chars.next();
            }
            Some('\\') => {
                out.push('\\');
                chars.next();
            }
            Some('"') | Some('\'') => {
                chars.next();
            }

            _ => out.push('\\'),
        }
    }
    Cow::Owned(out)
}

fn looks_relative(candidate: &str) -> bool {
    if !candidate.contains(['/', '\\']) {
        return false;
    }
    let explicit_prefix = ["./", "../", ".\\", "..\\"]
        .iter()
        .any(|prefix| candidate.starts_with(prefix));
    if explicit_prefix {
        return true;
    }
    let trimmed = candidate.trim_end_matches(['/', '\\']);
    let mut segments = trimmed.split(['/', '\\']);
    if !trimmed.contains(['/', '\\']) || segments.any(str::is_empty) {
        return false;
    }
    let last = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let Some((stem, extension)) = last.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && (1..=8).contains(&extension.chars().count())
        && extension.chars().all(|ch| ch.is_ascii_alphabetic())
}

#[must_use]
pub fn redact_bytes_for_log(chunk: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let Ok(text) = std::str::from_utf8(chunk) else {
        let lossy = String::from_utf8_lossy(chunk);
        let redaction = redact_secrets(&lossy);
        if redaction.has_secret() {
            return std::borrow::Cow::Owned(redaction.into_text().into_bytes());
        } else {
            return std::borrow::Cow::Borrowed(chunk);
        }
    };
    let redaction = redact_secrets(text);
    if redaction.has_secret() {
        std::borrow::Cow::Owned(redaction.into_text().into_bytes())
    } else {
        std::borrow::Cow::Borrowed(chunk)
    }
}

fn scrub_if_secret(s: &str) -> String {
    let redaction = redact_for_disclosure(s);
    if redaction.has_secret() {
        redaction.into_text()
    } else {
        s.to_string()
    }
}

fn redact_json_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => {
            let redacted = redact_for_disclosure(text);
            if redacted.redacted() {
                *text = redacted.into_text();
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                redact_json_value(value);
            }
        }
        serde_json::Value::Object(values) => {
            for value in values.values_mut() {
                redact_json_value(value);
            }
        }
        _ => {}
    }
}

#[must_use]
pub fn redact_message(msg: &crate::message::Message) -> crate::message::Message {
    use crate::message::ContentBlock;
    let mut out = msg.clone();
    for block in &mut out.content {
        match block {
            ContentBlock::Text { text } => {
                *text = scrub_if_secret(text);
            }
            ContentBlock::Thinking { text, .. } => {
                *text = scrub_if_secret(text);
            }
            ContentBlock::ToolResult { content, .. } => {
                *content = scrub_if_secret(content);
            }
            ContentBlock::ToolUse { args, .. } => {
                let raw = args.to_string();
                if redact_for_disclosure(&raw).has_secret() {
                    let redacted = redact_for_disclosure(&raw).into_text();
                    if let Ok(value) = serde_json::from_str(&redacted) {
                        *args = value;
                    }
                }
            }
            ContentBlock::StructuredInput { payload, .. } => {
                redact_json_value(payload);
            }

            ContentBlock::Media { fallback, .. } => {
                for b in fallback {
                    if let ContentBlock::Text { text } = b {
                        *text = scrub_if_secret(text);
                    }
                }
            }
            ContentBlock::Image { .. } => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_only_secrets_and_paths_and_keeps_the_spacing() {
        for (text, expected) in [
            ("plain  words\n\nstay é ", "plain  words\n\nstay é "),
            ("a password=hunter2  b", "a password=<redacted>  b"),
            (
                "\"token\": abcdef0123456789xyz\nabc",
                "\"token\": <redacted>\nabc",
            ),
            ("use (sk-abc123def456ghi789).", "use (<redacted>)."),
            ("api_key=none", "api_key=none"),
            ("see /home/me/notes.md", "see <path>"),
        ] {
            assert_eq!(redact_for_disclosure(text).text(), expected);
        }
    }
}
