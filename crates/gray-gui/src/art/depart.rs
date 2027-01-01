use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::app::Gray;
use crate::look::theme::{ink, px};

const LASTS: Duration = Duration::from_millis(560);

#[derive(Clone, Copy)]
pub struct Depart {
    along: f32,
}

impl Depart {
    fn part(self, from: f32, to: f32) -> f32 {
        let t = ((self.along - from) / (to - from)).clamp(0., 1.);
        1. - (1. - t).powi(4)
    }

    pub fn dims(self) -> f32 {
        let t = self.along;
        t * t * (3. - 2. * t)
    }

    pub fn logo(self) -> f32 {
        (self.along / 0.65).min(1.)
    }

    pub fn chips(self) -> f32 {
        self.part(0., 0.35)
    }

    pub fn glides(self) -> f32 {
        self.part(0., 0.8)
    }

    pub fn row(self, ix: usize) -> f32 {
        match ix {
            0 => self.part(0., 0.9),
            _ => self.part(0.45, 1.),
        }
    }
}

impl Gray {
    pub fn depart(&mut self, key: usize, cx: &App) {
        let shown = self.side_of(key).is_some() && !self.zen;
        self.departed = (shown && ink(cx).moves).then_some((key, None));
    }

    pub fn departing(&self, key: usize) -> Option<Depart> {
        let (_, began) = self.departed.filter(|(k, _)| *k == key)?;
        let passed = began.map_or(0., |at| at.elapsed().as_secs_f32());
        Some(Depart {
            along: (passed / LASTS.as_secs_f32()).min(1.),
        })
    }

    pub fn keep_departing(&mut self, window: &Window) {
        let Some((_, began)) = &mut self.departed else {
            return;
        };
        if began.get_or_insert_with(Instant::now).elapsed() >= LASTS {
            self.departed = None;
        } else {
            window.request_animation_frame();
        }
    }

    pub fn dimming(&self) -> Option<f32> {
        let alone = self.settings.is_none()
            && !self.home
            && !self.paired()
            && self.pane_view.pane.is_none();
        self.departing(self.talks[0].key)
            .filter(|_| alone)
            .map(Depart::dims)
    }

    pub fn settling_dock(&self, depart: Depart, side: usize, cx: &mut Context<Self>) -> Div {
        let below = match self.has_welcome_page(side) {
            true => (self.tall * 0.25).min(180.) + 8.,
            false => 0.,
        };
        let from = 10. - below;
        let dock = div()
            .relative()
            .top(px(from * (1. - depart.glides())))
            .w_full()
            .flex()
            .justify_center()
            .child(self.dock(side, cx));
        if !self.prefs.shows("folder") {
            return dock;
        }
        dock.child(
            div()
                .absolute()
                .bottom(relative(1.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .opacity(1. - depart.chips())
                .child(
                    div()
                        .w_full()
                        .max_w(px(self.prefs.width().1))
                        .child(self.whereabouts(side, cx)),
                ),
        )
    }
}
