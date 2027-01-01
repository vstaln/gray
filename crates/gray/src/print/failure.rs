use super::*;

#[derive(Debug)]
pub struct SavedPrintFailure(pub(super) String);

impl std::fmt::Display for SavedPrintFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SavedPrintFailure {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintFailure {
    pub code: &'static str,
    pub retryable: bool,
    pub exit: i32,
    pub hint: Option<&'static str>,
    pub detail: Option<String>,
}

impl PrintFailure {
    pub fn of(error: &anyhow::Error) -> Self {
        if matches!(
            error.downcast_ref::<gray_sessions::session_store::SessionError>(),
            Some(gray_sessions::session_store::SessionError::Locked { .. })
        ) {
            return Self {
                code: "session_locked",
                retryable: true,
                exit: EXIT_INFRA,
                hint: Self::hint_for("session_locked"),
                detail: None,
            };
        }
        let Some(core) = error.downcast_ref::<gray_core::error::CoreError>() else {
            return Self {
                code: "turn_failed",
                retryable: false,
                exit: EXIT_TURN_FAILED,
                hint: None,
                detail: Self::detail_of(error),
            };
        };
        let detail = Self::detail_of(error);
        if core.code() == "auth_failed"
            && let Some(prompt) = detail
                .as_deref()
                .and_then(gray_core::credential::login_prompt)
        {
            return Self {
                code: core.code(),
                retryable: false,
                exit: EXIT_TURN_FAILED,
                hint: None,
                detail: Some(prompt.to_string()),
            };
        }
        let retryable = core.retryable();
        Self {
            code: core.code(),
            retryable,
            exit: if retryable {
                EXIT_INFRA
            } else {
                EXIT_TURN_FAILED
            },
            hint: Self::hint_for(core.code()),
            detail,
        }
    }

    fn detail_of(error: &anyhow::Error) -> Option<String> {
        let text = scrub_error_text(&format!("{error:#}"));
        let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let trimmed = compact.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(fit_chars(trimmed, 700))
    }

    pub fn message(&self) -> &'static str {
        match self.code {
            "auth_failed" if self.hint.is_none() => "The provider needs you to sign in.",
            "auth_failed" => "The provider rejected the credentials.",
            "request_refused" => "The provider refused this request.",
            "rate_limited" => "The provider is rate limiting this account.",
            "bad_request" => "The provider rejected the request as malformed.",
            "context_overflow" => "The conversation outgrew the context window.",
            "server_error" => "The provider failed on its side.",
            "stream_broken" => "The provider dropped the response stream.",
            "connection_failed" => "Could not reach the provider.",
            "timeout" => "The provider did not answer in time.",
            "budget_exhausted" => "Execution budget reached.",
            "cancelled" => "Cancelled.",
            "serialization" => "Serialization failure.",
            "session_locked" => "The session is already open in another process.",
            "quota_exhausted" => "The provider's usage allowance is exhausted.",
            _ => {
                "Agent turn failed; actions may already have occurred. Do not automatically retry."
            }
        }
    }

    fn hint_for(code: &str) -> Option<&'static str> {
        Some(match code {
            "auth_failed" => {
                "Check the API key for this provider: `gray setup` (or `/models` in the REPL)."
            }
            "request_refused" => "Try again, or switch models with `/models`.",
            "rate_limited" => "Back off and retry, or switch provider/models with `/models`.",
            "bad_request" => {
                "Often a model id the endpoint does not serve; `/models` shows what is configured."
            }
            "context_overflow" => "Start `/new` or run `/compact`.",
            "connection_failed" => {
                "Check the base URL and network; `gray setup` re-points the provider."
            }
            "timeout" => "Retry, or raise the request timeout for slow providers.",
            "server_error" | "stream_broken" => "Retrying the turn usually succeeds.",
            "session_locked" => "Close the other instance, or open a different session.",
            "quota_exhausted" => {
                "Wait for the quota window to reset, or switch models with `/models`."
            }
            _ => return None,
        })
    }
}

impl std::fmt::Display for PrintFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())?;
        if let Some(detail) = &self.detail {
            write!(f, "\n  detail: {detail}")?;
        }
        if let Some(hint) = self.hint {
            write!(f, "\n  hint: {hint}")?;
        }
        write!(f, "\n  (exit code {})", self.exit)
    }
}

impl std::error::Error for PrintFailure {}

pub(super) const DETAIL_CAP: usize = 240;
