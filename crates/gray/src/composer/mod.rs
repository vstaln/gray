use std::io::{Stdout, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::backend::CrosstermBackend;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use gray_markdown::HyperlinkTarget;

use crate::text_width::display_width;
use draw::footer_badge_visible;

pub(crate) const PANEL_ROWS: usize = 6;

pub(crate) const FRAME_INTERVAL: Duration = Duration::from_millis(16);

pub(crate) const MIN_VIEWPORT_H: u16 = 4;

pub(crate) mod action;
pub(crate) mod kitty;
mod plugin_widget;
mod terminal;
pub(crate) use terminal::{CustomTerminal, LeveledBackend};

type Term = CustomTerminal<LeveledBackend<CrosstermBackend<Stdout>>>;

pub(crate) mod draw;
pub(crate) mod input;
pub(crate) mod scroll_view;
pub(crate) mod transcript;

pub type SharedTui = Arc<std::sync::Mutex<Tui>>;

pub(crate) const COMPACTION_HEADER: &str = "Compacting context";

#[derive(Debug, Clone)]
pub(crate) struct ActiveCompaction {
    pub(crate) id: String,
    pub(crate) started_at: Instant,
}

pub(crate) const MAX_LIVE_TOOLS: usize = 3;

mod text_area;
pub(crate) use text_area::TextArea;

pub(crate) struct HistSearch {
    pub query: String,
    pub saved: KilledDraft,
    pub saved_cursor: usize,
    pub idx: Option<usize>,
}

pub(crate) const HINT_TTL: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, Default)]
pub(crate) struct KilledDraft {
    pub(crate) text: String,
    pub(crate) pending_pastes: Vec<(String, String)>,
    pub(crate) attachments: Vec<PathBuf>,
}

#[derive(Default)]
pub(crate) enum BackgroundSlot {
    #[default]
    Empty,
    Loaded(background::Background),
    Closed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum StreamRoundState {
    #[default]
    Fresh,
    StreamingText,
    Boundary {
        target: Option<usize>,
    },
}

impl StreamRoundState {
    pub(crate) fn is_boundary(self) -> bool {
        matches!(self, Self::Boundary { .. })
    }

    pub(crate) fn boundary_target(self) -> Option<usize> {
        match self {
            Self::Boundary { target } => target,
            _ => None,
        }
    }
}

pub struct Tui {
    pub(crate) terminal: Term,
    pub(crate) background: BackgroundSlot,
    pub(crate) textarea: TextArea,
    pub(crate) matches: Vec<(String, String)>,
    pub(crate) muted_text: Option<String>,
    pub(crate) search: Option<HistSearch>,
    pub(crate) input_badge: Option<String>,
    pub(crate) action: action::ActionState,
    pub(crate) sel: usize,
    status: Option<(Instant, String)>,

    pub(crate) gap_owed: bool,

    sync_depth: u32,

    batch_depth: u32,

    pub(crate) stream_round: StreamRoundState,

    stream_punct_hold: String,
    active_compaction: Option<ActiveCompaction>,
    pub(crate) turn_started: Option<Instant>,
    pub(crate) heard: Option<Instant>,
    turn_had_thinking: bool,
    turn_failed: bool,

    pub(crate) outage_shown: bool,
    pub is_task_running: bool,

    pub allow_empty_submit: bool,

    pub(crate) modal_open: bool,

    pub(crate) modal_pending: Vec<BatchedInsert>,

    pub(crate) insert_batch: Option<Vec<BatchedInsert>>,

    pub(crate) painted_palette: crate::theme::UiTheme,
    pub queued_inputs: std::collections::VecDeque<(String, Vec<PathBuf>)>,

    pub queued_sends: Vec<(String, Vec<PathBuf>)>,

    pub local_command: Option<String>,
    pending: String,
    thinking_tail: Option<ThinkingTail>,
    thinking: bool,
    hide_thinking: bool,
    pub(crate) history: Vec<crate::prompt_history::Entry>,
    pub(crate) history_idx: Option<usize>,
    pub(crate) draft: KilledDraft,

    pub(crate) killed_draft: Option<KilledDraft>,

    pub(crate) hint: Option<(Instant, String)>,
    pub(crate) hint_line: Option<Line<'static>>,

    pub(crate) attachments: Vec<PathBuf>,
    pub(crate) pending_pastes: Vec<(String, String)>,
    model_name: String,

    model_label: Option<String>,
    model_label_parts: Option<Vec<(String, Option<usize>)>>,
    cwd: String,
    thinking_effort: String,

    turn_show_effort: Option<bool>,

    pub(crate) background_work: Option<String>,
    pub(crate) history_entries: Vec<TranscriptEntry>,
    pub transcript: Vec<Line<'static>>,
    pub(crate) last_width: u16,

    pub(crate) last_height: u16,
    pub latest_usage: Option<gray_core::event::Usage>,
    pub cumulative_usage: Option<gray_core::event::Usage>,

    pub(crate) cache: crate::cache::CacheTracker,

    pub(crate) painted_cache_clock: Option<String>,

    pub(crate) painted_widget: Vec<Line<'static>>,

    pub(crate) warm_refreshed: Option<gray_core::cache_warm::WarmRefreshed>,

    pub(crate) cold_confirm_armed: Option<String>,

    markdown_renderer: gray_markdown::StreamingMarkdownRenderer,
    committed_markdown_lines: usize,
    committed_markdown_bytes: usize,
    reveal_buf: String,
    reveal_pacing: bool,
    reveal_steps: usize,
    last_frame: Option<Instant>,
    frame_due: bool,
    feeding_markdown: bool,
    pub(crate) pending_resize: Option<(u16, Instant)>,

    pub(crate) turn_billed_output: Option<usize>,
    pub(crate) turn_cost: Option<f64>,

    pub(crate) streamed_bytes: u64,

    pub(crate) turn_output_accum: usize,

    pub(crate) turn_stream_ms: u64,

    live_tools: Vec<LiveTool>,
    plugin_widget: plugin_widget::Widget,
    pub(crate) ask_modal: Option<AskModal>,

    pub(crate) home_notice: Option<String>,

    pub(crate) plugin_stats: Option<String>,

    pub(crate) home_update: Option<String>,
    pub(crate) home_quality_of_life: Option<String>,
    home_rows: Vec<(String, String, String)>,
    pub(crate) home_actions: Vec<String>,
    pub(crate) strip_hits: Vec<(u16, u16, u16, String)>,
    pub(crate) popup_hits: Vec<(u16, u16, u16, usize)>,
    pub(crate) input_hit: Option<InputHit>,

    pub(crate) home_session: Option<String>,

    pub(crate) left_home: bool,

    pub(crate) intro_started: Option<std::time::Instant>,
    pub(crate) home_reveal: Option<std::time::Instant>,
    pub(crate) replay_queue: Option<Box<ReplayQueue>>,

    status_line_seen: u64,
}

struct ThinkingTail {
    text: String,
    width: usize,
    theme: crate::theme::UiTheme,
    rows: Vec<Line<'static>>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct InputHit {
    pub x: u16,
    pub top: u16,
    pub rows: u16,
    pub width: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AskModal {
    pub rows: Vec<(String, String, String)>,

    pub cursor: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct LiveTool {
    pub(crate) id: String,
    pub(crate) header: Vec<Line<'static>>,
    pub(crate) running: bool,
    pub(crate) verbless: bool,
    pub(crate) started: Option<std::time::Instant>,
    pub(crate) tail: LiveToolTail,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LiveToolTail {
    lines: std::collections::VecDeque<String>,
    carry: String,
}

const LIVE_TAIL_LINES: usize = 5;
const LIVE_TAIL_CARRY_MAX: usize = 4 * 1024;

pub(crate) type BatchedInsert = (Line<'static>, Vec<HyperlinkTarget>, ratatui::style::Color);

#[derive(Clone, Debug)]
pub enum TranscriptEntry {
    Welcome,
    UserPrompt(String, Vec<std::path::PathBuf>),
    ToolBox {
        header: Line<'static>,
        body: Vec<Line<'static>>,
    },

    ToolBoxLines {
        header: Vec<Line<'static>>,
        body: Vec<Line<'static>>,
        links: Vec<HyperlinkTarget>,
    },
    StyledLines {
        lines: Vec<Line<'static>>,
        hyperlinks: Vec<HyperlinkTarget>,
        table_source: Option<String>,
    },

    ThinkingRun(String),
    Gap(usize),

    Mascot,
}

pub(crate) struct ReplayQueue {
    pub history: Arc<Vec<gray_core::Message>>,
    pub next: usize,
    pub tail: Vec<String>,
    pub tool_calls: std::collections::HashMap<String, (String, serde_json::Value)>,
    pub labels: Option<std::collections::HashMap<String, String>>,
    pub previews: Option<std::collections::HashMap<String, String>>,
    pub cwd: std::path::PathBuf,
    pub estimate: usize,
    pub asks: std::collections::HashMap<String, Vec<crate::tool_fmt::ask_card::AskedRow>>,
}

pub(crate) fn palette_repaint_due(
    painted: crate::theme::UiTheme,
    current: crate::theme::UiTheme,
    modal_open: bool,
) -> bool {
    !modal_open && painted != current
}

impl Tui {
    pub fn new() -> anyhow::Result<Self> {
        crate::composer::kitty::warm_cell_pixels();
        Self::with_intro(true)
    }

    pub fn new_no_intro() -> anyhow::Result<Self> {
        crate::composer::kitty::warm_cell_pixels();
        Self::with_intro(false)
    }

    fn with_intro(play: bool) -> anyhow::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);

        let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));

        let mut terminal = match CustomTerminal::with_options(LeveledBackend::new(
            CrosstermBackend::new(std::io::stdout()),
        )) {
            Ok(terminal) => terminal,
            Err(e) => {
                let _ = crossterm::terminal::disable_raw_mode();
                let _ = crossterm::execute!(
                    std::io::stdout(),
                    crossterm::event::DisableBracketedPaste,
                    crossterm::cursor::Show,
                );
                return Err(e.into());
            }
        };

        let welcome_lines = build_welcome_lines(cols as usize);
        let welcome_h = welcome_lines.len() as u16;

        let intro = if play && crate::setup::intro_enabled() {
            intro_stage(
                &mut terminal,
                cols as usize,
                rows as usize,
                welcome_h as usize,
            )
            .map(|_| std::time::Instant::now())
        } else {
            None
        };
        let _ = terminal.insert_before(welcome_h, |buf| {
            Paragraph::new(welcome_lines.clone())
                .style(Style::default().bg(crate::theme::theme().window()))
                .render(buf.area, buf);
        });

        let mut tui = Self::base(
            terminal,
            cols,
            rows,
            welcome_lines,
            vec![TranscriptEntry::Welcome],
            intro,
        );
        tui.history = crate::prompt_history::load();
        Ok(tui)
    }

    fn base(
        terminal: Term,
        cols: u16,
        rows: u16,
        transcript: Vec<Line<'static>>,
        history_entries: Vec<TranscriptEntry>,
        intro: Option<std::time::Instant>,
    ) -> Self {
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        Self {
            terminal,
            background: BackgroundSlot::Empty,
            textarea: TextArea::new(),
            matches: Vec::new(),
            muted_text: None,
            search: None,
            input_badge: None,
            action: action::ActionState::Idle,
            sel: 0,
            status: None,
            gap_owed: false,
            sync_depth: 0,
            batch_depth: 0,
            stream_round: StreamRoundState::Fresh,
            stream_punct_hold: String::new(),
            active_compaction: None,
            turn_started: None,
            heard: None,
            turn_had_thinking: false,
            turn_failed: false,
            outage_shown: false,
            is_task_running: false,
            allow_empty_submit: false,
            modal_open: false,
            modal_pending: Vec::new(),
            insert_batch: None,
            painted_palette: crate::theme::theme(),
            queued_inputs: std::collections::VecDeque::new(),
            queued_sends: Vec::new(),
            local_command: None,
            pending: String::new(),
            thinking_tail: None,
            thinking: false,
            hide_thinking: false,
            history: Vec::new(),
            history_idx: None,
            draft: KilledDraft::default(),
            killed_draft: None,
            hint: None,
            hint_line: None,
            attachments: Vec::new(),
            pending_pastes: Vec::new(),
            model_name: String::new(),
            model_label: None,
            model_label_parts: None,
            cwd,
            thinking_effort: String::new(),
            turn_show_effort: None,
            background_work: None,
            history_entries,
            transcript,
            last_width: cols,
            last_height: rows,
            latest_usage: None,
            cumulative_usage: None,
            cache: crate::cache::CacheTracker::default(),
            painted_cache_clock: None,
            painted_widget: Vec::new(),
            warm_refreshed: None,
            cold_confirm_armed: None,
            markdown_renderer: gray_markdown::StreamingMarkdownRenderer::new(
                gray_markdown::gray_markdown_style(),
                true,
            ),
            committed_markdown_lines: 0,
            committed_markdown_bytes: 0,
            reveal_buf: String::new(),
            reveal_pacing: false,
            reveal_steps: 0,
            last_frame: None,
            frame_due: false,
            feeding_markdown: false,
            pending_resize: None,
            turn_billed_output: None,
            turn_cost: None,
            streamed_bytes: 0,
            turn_output_accum: 0,
            turn_stream_ms: 0,
            live_tools: Vec::new(),
            plugin_widget: plugin_widget::Widget::new(std::env::current_dir().unwrap_or_default()),
            status_line_seen: crate::statusline::version(),
            ask_modal: None,
            home_notice: None,
            plugin_stats: None,
            home_update: None,
            home_quality_of_life: None,
            home_rows: Vec::new(),
            home_actions: Vec::new(),
            strip_hits: Vec::new(),
            popup_hits: Vec::new(),
            input_hit: None,
            home_session: None,
            left_home: false,
            intro_started: intro,
            home_reveal: None,
            replay_queue: None,
        }
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        crate::composer::kitty::flush_transmits();
        let _ = self.hide_background();
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::DisableBracketedPaste,
            crossterm::event::DisableFocusChange
        );
        let _ = std::io::Write::write_all(&mut std::io::stdout(), b"\x1b[?1006l\x1b[?1000l");
        let _ = crossterm::execute!(std::io::stdout(), crossterm::cursor::Show);
    }
}

mod background;

mod live;
pub(crate) use live::*;
mod intro;
pub use intro::*;

mod frame;
mod home;
mod intro_anim;
mod live_tools;
mod render;
mod turn;
mod usage;
