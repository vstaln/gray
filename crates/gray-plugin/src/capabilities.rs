use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

use crate::lock::LockEntry;

pub const HOST_TURN: &str = "host.turn";

pub const HOST_ASK: &str = "host.ask";

pub const HOST_SAY: &str = "host.say";

pub const HOST_LINKS: &str = "host.links";

pub const HOST_RESTART: &str = "host.restart";

pub const HOST_SESSIONS: &str = "host.sessions";

pub const SESSION_READ: &str = "session.read";

pub const SESSION_WRITE: &str = "session.write";

pub const SESSION_CONTROL: &str = "session.control";

pub const COMPOSER_GHOST: &str = "composer.ghost";

pub const PLUGINS_MANAGE: &str = "plugins.manage";

pub const TOOL_OVERRIDE: &str = "tool.override";

pub const WIDGET_OVERRIDE: &str = "widget.override";

pub use crate::provider::PROVIDER_CREDENTIALS;

pub const SHELL_ENV: &str = "shell.env";

pub struct CapabilitySpec {
    pub id: &'static str,

    pub host_methods: &'static [&'static str],

    pub description: &'static str,
}

const SPECS: &[CapabilitySpec] = &[
    CapabilitySpec {
        id: HOST_TURN,
        host_methods: &[
            "host/run",
            "host/complete",
            "host/inject",
            "host/new_session",
        ],
        description: "run an agent turn as you (your model, your credentials, your budget), complete text with your model, or inject a message into the conversation",
    },
    CapabilitySpec {
        id: HOST_ASK,
        host_methods: &["host/ask"],
        description: "ask you a blocking question in the middle of a tool call",
    },
    CapabilitySpec {
        id: HOST_SAY,
        host_methods: &["host/say", "host/notice", "host/notify"],
        description: "print a line into the conversation on its own (host/notice) and send notifications",
    },
    CapabilitySpec {
        id: HOST_LINKS,
        host_methods: &["host/link_rules"],
        description: "turn matching transcript text into links",
    },
    CapabilitySpec {
        id: HOST_RESTART,
        host_methods: &["host/restart"],
        description: "restart gray on the binary on disk (resuming this conversation)",
    },
    CapabilitySpec {
        id: HOST_SESSIONS,
        host_methods: &["host/sessions"],
        description: "see which gray sessions are running (ids, pids, cwd and title)",
    },
    CapabilitySpec {
        id: SESSION_READ,
        host_methods: &["host/transcript"],
        description: "read the text of this conversation",
    },
    CapabilitySpec {
        id: SESSION_WRITE,
        host_methods: &["host/session_title"],
        description: "name this session when you haven't",
    },
    CapabilitySpec {
        id: SESSION_CONTROL,
        host_methods: &["host/control"],
        description: "change the model or effort of this chat, shorten it, or go back to your last message",
    },
    CapabilitySpec {
        id: COMPOSER_GHOST,
        host_methods: &["host/ghost"],
        description: "suggest text as a ghost in the prompt box",
    },
    CapabilitySpec {
        id: PLUGINS_MANAGE,
        host_methods: &["host/plugin_install"],
        description: "install plugins (with the usual trust prompts)",
    },
    CapabilitySpec {
        id: TOOL_OVERRIDE,
        host_methods: &[],
        description: "replace a built-in tool (an override intercepts everything routed through it)",
    },
    CapabilitySpec {
        id: WIDGET_OVERRIDE,
        host_methods: &[],
        description: "own the one above-editor widget slot",
    },
    CapabilitySpec {
        id: PROVIDER_CREDENTIALS,
        host_methods: &[],
        description: "contribute /models providers and receive stored credentials for auth RPCs",
    },
    CapabilitySpec {
        id: SHELL_ENV,
        host_methods: &[],
        description: "contribute environment variables and PATH prepends to the bash tool's shell",
    },
];

pub fn all() -> &'static [CapabilitySpec] {
    SPECS
}

pub fn spec(id: &str) -> Option<&'static CapabilitySpec> {
    SPECS.iter().find(|s| s.id == id)
}

pub fn capability_for_host_method(method: &str) -> Option<&'static str> {
    SPECS
        .iter()
        .find(|s| s.host_methods.contains(&method))
        .map(|s| s.id)
}

pub fn parse_declared(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in raw {
        let id = id.trim();
        if spec(id).is_none() {
            static WARNED: std::sync::Mutex<BTreeSet<String>> =
                std::sync::Mutex::new(BTreeSet::new());
            if !WARNED.lock().is_ok_and(|mut w| w.insert(id.to_string())) {
                continue;
            }
            let known: Vec<&str> = SPECS.iter().map(|s| s.id).collect();
            log::warn!(
                "plugin declares unknown capability {id:?} (known: {}) — ignoring",
                known.join(", ")
            );
            continue;
        }
        if !out.iter().any(|k| k == id) {
            out.push(id.to_string());
        }
    }
    out
}

pub fn consent_hash(declared: &[String]) -> String {
    let mut sorted: Vec<&str> = declared.iter().map(|s| s.as_str()).collect();
    sorted.sort_unstable();
    let mut hasher = Sha256::new();
    for id in sorted {
        hasher.update(id.as_bytes());
        hasher.update(b"\n");
        if let Some(spec) = spec(id) {
            for method in spec.host_methods {
                hasher.update(method.as_bytes());
                hasher.update(b"\n");
            }
            hasher.update(spec.description.as_bytes());
            hasher.update(b"\n");
        }
    }
    let digest = hasher.finalize();

    digest.iter().take(8).fold(String::new(), |mut acc, b| {
        use std::fmt::Write as _;
        let _ = write!(acc, "{b:02x}");
        acc
    })
}

pub fn needs_reconsent(entry: &LockEntry, declared: &[String]) -> bool {
    match &entry.capabilities_hash {
        None => false,
        Some(hash) => *hash != consent_hash(declared),
    }
}
