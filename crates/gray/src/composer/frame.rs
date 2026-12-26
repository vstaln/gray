use super::*;

impl Tui {
    pub(crate) fn width(&self) -> usize {
        self.last_width.max(20) as usize
    }

    pub(crate) fn set_background(&mut self, path: Option<&std::path::Path>) -> anyhow::Result<()> {
        anyhow::ensure!(
            !matches!(self.background, BackgroundSlot::Closed),
            "the Gray session has closed"
        );
        anyhow::ensure!(
            !self.modal_open,
            "close the modal before changing background"
        );
        let next = if let Some(path) = path {
            anyhow::ensure!(
                !crate::term_keys::in_multiplexer(),
                "background through tmux/screen is not supported"
            );
            anyhow::ensure!(
                matches!(
                    std::env::var("TERM_PROGRAM")
                        .unwrap_or_default()
                        .to_lowercase()
                        .as_str(),
                    "ghostty" | "kitty"
                ),
                "background requires Ghostty or Kitty"
            );
            BackgroundSlot::Loaded(background::Background::load(path)?)
        } else {
            BackgroundSlot::Empty
        };
        self.hide_background()?;
        self.background = next;
        self.draw()
    }

    pub(crate) fn hide_background(&mut self) -> std::io::Result<()> {
        if let BackgroundSlot::Loaded(bg) = &mut self.background {
            bg.hide(&mut std::io::stdout().lock())?;
        }
        Ok(())
    }

    pub(crate) fn release_for_child(&mut self) {
        use std::io::Write as _;
        let mut out = std::io::stdout();
        let rows = crossterm::terminal::size().map(|(_, r)| r).unwrap_or(24);
        let _ = out.write_all(b"\x1b[r");
        let _ = crossterm::execute!(out, crossterm::cursor::MoveTo(0, rows.saturating_sub(1)));
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }

    pub(crate) fn set_modal_open(&mut self, open: bool) {
        if open {
            let _ = self.hide_background();
        }
        self.modal_open = open;
        if !open {
            self.flush_modal_pending();
        }
    }

    pub(crate) fn flush_modal_pending(&mut self) {
        let pending = std::mem::take(&mut self.modal_pending);
        if pending.is_empty() {
            return;
        }
        self.insert_rows(pending);
        let _ = self.draw();
    }

    pub(crate) fn begin_insert_batch(&mut self) {
        self.insert_batch.get_or_insert_with(Vec::new);
    }

    pub(crate) fn end_insert_batch(&mut self) {
        let Some(rows) = self.insert_batch.take() else {
            return;
        };
        self.insert_rows(rows);
    }

    pub(crate) fn draw(&mut self) -> anyhow::Result<()> {
        if self.intro_started.is_some() {
            self.draw_intro();
            return Ok(());
        }
        if self.batch_depth == 0 {
            self.last_frame = Some(Instant::now());
            self.frame_due = false;
        }
        draw::draw(self)
    }

    pub(crate) fn between_frames(&self) -> bool {
        self.reveal_pacing
            && self
                .last_frame
                .is_some_and(|at| at.elapsed() < FRAME_INTERVAL)
    }

    pub(crate) fn draw_paced(&mut self) {
        if self.between_frames() {
            self.frame_due = true;
        } else {
            let _ = self.draw();
        }
    }
}
