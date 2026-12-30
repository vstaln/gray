#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Request {
    Prompt,
    Command,
    Steer,
    Unqueue,
    Interrupt,
    Approve,
    ListCommands,
    ListModels,
    Connect,
    Disconnect,
    SetModel,
    Status,
    ListSessions,
    History,
    Relocate,
    Resume,
    Rewind,
    Jobs,
    StopJob,
    Accounts,
    Account,
    ChatAccount,
    Spend,
    Fallbacks,
    Background,
    Returned,
    Shutdown,
}

impl Request {
    const ALL: [Request; 27] = [
        Request::Prompt,
        Request::Command,
        Request::Steer,
        Request::Unqueue,
        Request::Interrupt,
        Request::Approve,
        Request::ListCommands,
        Request::ListModels,
        Request::Connect,
        Request::Disconnect,
        Request::SetModel,
        Request::Status,
        Request::ListSessions,
        Request::History,
        Request::Relocate,
        Request::Resume,
        Request::Rewind,
        Request::Jobs,
        Request::StopJob,
        Request::Accounts,
        Request::Account,
        Request::ChatAccount,
        Request::Spend,
        Request::Fallbacks,
        Request::Background,
        Request::Returned,
        Request::Shutdown,
    ];

    pub(crate) fn parse(name: &str) -> Option<Request> {
        if name == "quit" {
            return Some(Request::Shutdown);
        }
        Self::ALL.into_iter().find(|r| r.row().0 == name)
    }

    fn row(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Request::Prompt => (
                "prompt",
                "`text`, `attachments?`",
                "a turn, like typing in the REPL (`@mentions` resolve the same way)",
            ),
            Request::Command => (
                "command",
                "`line`, `pick?`",
                "any slash command through the real dispatcher; `/` added if missing; optional `pick` passes `--pick <id>`; output as `say`, `picker`, or `panel`",
            ),
            Request::Steer => (
                "steer",
                "`text`, `attachments?`",
                "queue input for the running turn",
            ),
            Request::Unqueue => (
                "unqueue",
                "`requests`",
                "take queued inputs back by the ids that sent them; `removed` lists the ones not used yet",
            ),
            Request::Interrupt => (
                "interrupt",
                "`steer?`",
                "cancel the running turn, as SIGINT does; optional `steer` is the id of a queued plain-text input and cancels only while that input is still queued",
            ),
            Request::Approve => (
                "approve",
                "`ask_id`, `answers`",
                "answer an `ask`; `answers` = `{question_id: [label, …]}`; fails if no such ask is open",
            ),
            Request::ListCommands => ("list_commands", "—", "builtin registry + plugin commands"),
            Request::ListModels => (
                "list_models",
                "`live?`, `provider?`",
                "the full catalog with this session's effort levels. With `live`, set `provider` to refresh only that provider",
            ),
            Request::Connect => (
                "connect",
                "`provider` or `base_url`, `key?`",
                "connect a provider from the catalog's `offers`, or a server at `base_url`, without switching to it; answers with the connected `provider`, or with `needs`: `key` (ask again with one) or `terminal` (`run` = the sign-in command to run in a terminal); a browser sign-in can take 5 minutes",
            ),
            Request::Disconnect => (
                "disconnect",
                "`provider`",
                "forget a connected provider's key or sign-in",
            ),
            Request::SetModel => (
                "set_model",
                "`provider?`, `model?`, `parts?`, `effort?`, `fast?`",
                "`/models` semantics, incl. variant suffixes and clamping; at least one field. `parts` is `{<slot>: <option>}` for a model made of several, such as Fusion; `hello` and `status` list the choices in `composite`. `fast` is saved as the default, like `effort`",
            ),
            Request::Status => (
                "status",
                "—",
                "session/model/context/usage snapshot, `turn_in_flight`, `queued_inputs`, `cache_ttl_ms`, `cache_left_ms`, `statuses`",
            ),
            Request::ListSessions => (
                "list_sessions",
                "`all?`, `limit?`",
                "saved sessions for this cwd, newest first",
            ),
            Request::History => (
                "history",
                "`session?`",
                "a saved session as ordered `items` (`user`, `thinking`, `text`, `tool`, `relay`, `report`, `notice`, `compacted`, `turn_end` with `interrupted` when the turn was stopped), compacted turns included, with your `context_window?`, `cache_ttl_ms` and `cache_left_ms`; reads the file without opening the session",
            ),
            Request::Relocate => (
                "relocate",
                "`session`, `cwd`",
                "makes `cwd` the folder a saved session belongs to; close the session first, then reopen it there",
            ),
            Request::Resume => (
                "resume",
                "`session`, `last?`, `all?`",
                "`/resume` through the real handler",
            ),
            Request::Rewind => (
                "rewind",
                "`text`, `skip?`, `files?`, `ask?`",
                "`/undo` back to a chosen message, dropping it and everything after it; see Rewind",
            ),
            Request::Jobs => (
                "jobs",
                "—",
                "running background jobs and what plugins are watching, also during a turn: `jobs` = `[{id, command, elapsed_ms, stopping, log?, output, title?, status?}]`, where a watch has a `title` and the key of the `statuses` entry that counts it, `command` is the shell line without setup steps and `output` is the end of the log",
            ),
            Request::StopJob => (
                "stop_job",
                "`job`",
                "stop one running background job or watch, also during a turn; fails if it is not running",
            ),
            Request::Accounts => (
                "accounts",
                "`live?`, `provider?`",
                "the accounts behind each installed provider, also during a turn: `providers` = `[{id, provider, name, strategy, pinned, ambient, add, error?, accounts}]`, where each account has its `label`, `email`, `org`, `plan`, `serving`, `pinned`, `cooling`, `cooling_until`, `signed_out`, `error`, `checked_at` and quota `windows`; without `live` the windows are the last ones seen, with it each provider is asked, which can take 25 s",
            ),
            Request::Account => (
                "account",
                "`provider`, `action`, `value?`",
                "change one provider's accounts, also during a turn: `provider` is an `id` from `accounts`; `action` is `use` (pin the account `value`), `auto` (drop the pin), `strategy` (`auto`, `fill_first` or `least_used`) or `remove`; answers with that provider's `providers` row",
            ),
            Request::Fallbacks => (
                "fallbacks",
                "`models?`",
                "the models that take over, in order, when a turn ends at a usage limit, also during a turn: `models` = `[{provider, model}]` replaces the list; answers with `models`",
            ),
            Request::Background => (
                "background",
                "—",
                "move the shell commands the turn is waiting on to the background, as ctrl+b does; `moved` says whether any were running",
            ),
            Request::ChatAccount => (
                "chat_account",
                "`provider`, `account?`",
                "the account this chat uses, saved with it, also during a turn and from the next request on: `provider` is an `id` from `accounts` whose row has `per_chat`, `account` one of its labels; without `account` the chat goes back to the provider's own choice, which also serves while the chat's account cannot; answers with `account` = `{provider, label}` or null, as `hello`, `status` and `history` do",
            ),
            Request::Spend => (
                "spend",
                "—",
                "what every saved chat used, counted request by request, so a turn that was cut off counts too, also during a turn: `rows` = `[{day, model, provider, provider_name, plan, account, helper, turns, input_tokens, cache_read_tokens, cache_write_tokens, output_tokens, cost_usd}]`, one for each combination on each local day. `cost_usd` is an estimate at today's API prices, null when no price is known; `plan` is true where a subscription served the turns, so nothing was charged for them, and null where the chat did not record its provider. Reads saved chats for about 1.5 s at a time, newest first: ask again while `left`, the chats still to read, is above 0",
            ),
            Request::Returned => (
                "returned",
                "`away_secs`",
                "the user came back to the window after this long; plugins hear it as `user_return`",
            ),
            Request::Shutdown => (
                "shutdown",
                "—",
                "graceful exit: hooks then shell tasks; `quit` is an alias",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    Hello,
    TurnStart,
    Text,
    Thinking,
    ToolStart,
    ToolProgress,
    ToolCall,
    ToolOutput,
    ToolResult,
    Usage,
    TurnUsage,
    Statuses,
    Ghost,
    Cache,
    Steered,
    Compacting,
    Compacted,
    CompactSkipped,
    Notice,
    Say,
    Picker,
    Panel,
    Ask,
    TurnEnd,
    Result,
    Error,
}

impl Event {
    const ALL: [Event; 26] = [
        Event::Hello,
        Event::TurnStart,
        Event::Text,
        Event::Thinking,
        Event::ToolStart,
        Event::ToolProgress,
        Event::ToolCall,
        Event::ToolOutput,
        Event::ToolResult,
        Event::Usage,
        Event::TurnUsage,
        Event::Statuses,
        Event::Ghost,
        Event::Cache,
        Event::Steered,
        Event::Compacting,
        Event::Compacted,
        Event::CompactSkipped,
        Event::Notice,
        Event::Say,
        Event::Picker,
        Event::Panel,
        Event::Ask,
        Event::TurnEnd,
        Event::Result,
        Event::Error,
    ];

    pub(crate) fn name(self) -> &'static str {
        self.row().0
    }

    fn row(self) -> (&'static str, &'static str) {
        match self {
            Event::Hello => (
                "hello",
                "`gray_version`, `cwd`, `model`, `effort`, `provider_id`, `base_url`, `unconfigured`, `context_window`, `limits_key` (always the first row)",
            ),
            Event::TurnStart => (
                "turn_start",
                "`prompt`, `items?` (background turns and plugin commands: the prompt as `history` items)",
            ),
            Event::Text => ("text", "`delta`"),
            Event::Thinking => ("thinking", "`delta`"),
            Event::ToolStart => ("tool_start", "`id`, `name`"),
            Event::ToolProgress => (
                "tool_progress",
                "`id`, `name`, `args_so_far` (first ~128K chars; large drafts are throttled)",
            ),
            Event::ToolCall => ("tool_call", "`id`, `name`, `args`"),
            Event::ToolOutput => (
                "tool_output",
                "`id`, `lines` (the last few lines a running command printed, secrets redacted; each row replaces the one before)",
            ),
            Event::ToolResult => (
                "tool_result",
                "`id`, `name`, `args`, `output`, `exit?`, `is_error`, `images` (output ~8K, secrets redacted; `images` = paths of the pictures the tool returned)",
            ),
            Event::Usage => (
                "usage",
                "`step: true`, `usage`, `context_window`, `cache_ttl_ms`",
            ),
            Event::TurnUsage => ("turn_usage", "`usage`, `stop_reason`"),
            Event::Statuses => (
                "statuses",
                "`statuses` = `{key: text}`, what plugins put in the status line; sent when one changes",
            ),
            Event::Ghost => (
                "ghost",
                "`text`, a plugin's guess at the next prompt, to offer while the input is empty; empty text withdraws it; stale once a turn starts",
            ),
            Event::Cache => (
                "cache",
                "`cache_left_ms`; sent when a plugin renewed the idle prompt cache",
            ),
            Event::Steered => (
                "steered",
                "`text`, `items` (the text and pictures as `history` items)",
            ),
            Event::Compacting => (
                "compacting",
                "earlier messages are being summarized; ends with `compacted` or `compact_skipped`",
            ),
            Event::Compacted => (
                "compacted",
                "`tokens_before/after`, `messages_before/after`, `reason`, `summary`",
            ),
            Event::CompactSkipped => (
                "compact_skipped",
                "the last `compacting` ended without a summary: it failed, was stopped or had nothing to gain, and the context is unchanged",
            ),
            Event::Notice => ("notice", "`kind`, `cause`"),
            Event::Say => (
                "say",
                "`level`, `text`, `kind?`, `card?` — anything the REPL would print; `in_turn` repeats in the next `turn_start` `items`",
            ),
            Event::Picker => (
                "picker",
                "`command`, `argv`, `spec` — interactive plugin picker; answer by re-sending `command` with `pick`",
            ),
            Event::Panel => (
                "panel",
                "`command`, `argv`, `spec` — tabbed styled plugin panel",
            ),
            Event::Ask => ("ask", "`ask_id`, `questions` — answer with `approve`"),
            Event::TurnEnd => (
                "turn_end",
                "`ok`, `interrupted`, `usage`, `error?` (errors arrive as `say` before it)",
            ),
            Event::Result => (
                "result",
                "`id`, `ok`, `error?` and the payload keys inline; `req` equals `id`, `turn_id` is set only when the result closes that turn",
            ),
            Event::Error => ("error", "`code`, `message`"),
        }
    }

    pub(crate) fn listed(self) -> bool {
        Self::ALL.contains(&self)
    }
}

const HEAD: &str = r#"# `gray --stdio`

Generated by `gray --dump-protocol`; edit `crates/gray/src/stdio/protocol.rs`.

One long-lived `gray` driving the same engine the REPL uses —
`run_prompt_turn` for turns, `dispatch_command` for slash commands — over
newline-delimited JSON on stdin/stdout. Built for gray-gui: one process per
IDE thread.

```
gray --stdio [--model M] [--provider P] [--base-url U] [--api-key K] \
             [--session ID | -r [ID] | -c] [--bare]
```

stdout carries protocol rows only; diagnostics go to stderr. Interactive-only
surfaces (`/models` with no arg, `/plugins`, login flows, pagers) degrade to
`say` text or an error result.

## Envelope

```json
{"protocol": 2, "seq": 17, "session_id": "abc123",
 "req": 5, "turn_id": "turn-…", "type": "…", "...": "…"}
```

`seq` is monotonic; `session_id` is null before a session exists; `req` is the
request id that produced the row (null = ambient); `turn_id` is null outside a
turn. Clients should refuse a `protocol` they do not know.

Requests are `{"type": "…", "id": <any JSON>}`. Every request gets exactly one
`result`; a line that is not JSON gets an `error` row with code `bad_json`.
Requests *queued* mid-turn first get `{"queued": true}`, then a second
`result` when their work completes: `{"turn_id": …}` if they ran as their own
turn, `{"steered": true}` if the running turn consumed them, or
`{"unqueued": true}` if `unqueue` took them back.

## Requests

| type | fields | behavior |
|------|--------|----------|
"#;

const MID: &str = r#"
## Events

Turn-local events carry `turn_id` + `req`; ambient ones carry `req: null`.

| type | fields |
|------|--------|
"#;

const TAIL: &str = r#"
## Concurrency

One turn at a time per process, like the REPL. `interrupt`, `approve` and
`steer` are answered immediately even mid-turn. A `command` for a turn-local
`/btw` runs alongside the turn. Its asynchronous answer is an ambient `say`
with `kind: "btw"` and no `turn_id`. Other `prompt`/`command`/`steer` requests
sent mid-turn are queued: the running turn may consume them as a steer,
leftovers run in order after it, and the deferred `turn_start` carries their
original `req`. Background work (jobs, cron, mailbox) emits `say` and may run
auto-turns between requests — poll `status` to tell idle from busy.

## Rewind

`rewind` names the message by its `text`, as `history` shows it; `skip` passes
over that many later messages with the same text. It fails, changing nothing,
when a turn is running or the message is no longer in context.

Without `files`, a rewind that could restore files changes nothing and answers
`{"rewound": false, "files": [{"path", "edited"}]}`: the files changed by the
dropped turns, relative to the top of the git worktree, with `edited` true when
one was also changed outside those turns. Name them to the user, then send the
request again with `files` set to the paths to restore, or `[]` to rewind the
conversation only. When there is nothing to restore, the first request rewinds,
unless it has `ask: true`, which answers with an empty list instead.

A rewind answers `{"rewound": true, "text", "restored", "restore_error"}`, and
`/redo` brings back the messages and the files it replaced, until the next
prompt. File changes are known only to the process that ran the turns, so after
a restart a rewind changes the conversation only.

## Client notes

Spawn one process per thread and correlate on `result`; `req` on events saves
tracking turn ownership. Don't drive no-arg `/models`, `/plugins` or
`/sessions` — use `list_models` / `set_model` / `resume`.
"#;

pub fn render() -> String {
    let mut out = String::from(HEAD);
    for r in Request::ALL {
        let (name, fields, behavior) = r.row();
        out.push_str(&format!("| `{name}` | {fields} | {behavior} |\n"));
    }
    out.push_str(MID);
    for e in Event::ALL {
        let (name, fields) = e.row();
        out.push_str(&format!("| `{name}` | {fields} |\n"));
    }
    out.push_str(TAIL);
    out
}
