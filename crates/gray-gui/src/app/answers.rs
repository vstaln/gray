use super::*;
use crate::chat::model::Offer;

const SETTLED: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Answers {
    turn: u64,
    at: usize,
    given: Vec<Given>,
    closed: bool,
    moved: Option<Instant>,
}

#[derive(Default, Clone)]
struct Given {
    choice: Option<String>,
    text: String,
    files: Vec<PathBuf>,
}

impl Given {
    fn bare(&self) -> bool {
        self.choice.is_none() && self.text.is_empty() && self.files.is_empty()
    }

    fn said(&self, gap: &str) -> String {
        let typed = Some(self.text.as_str()).filter(|text| !text.is_empty());
        let parts: Vec<&str> = self.choice.as_deref().into_iter().chain(typed).collect();
        parts.join(gap)
    }
}

fn pictures(from: usize, count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some(format!("(Picture {from})")),
        _ => Some(format!("(Pictures {from} to {})", from + count - 1)),
    }
}

fn together(offer: &Offer, given: &[Given]) -> String {
    if let [one] = given {
        return one.said("\n\n");
    }
    let mut seen = 1;
    let told = offer.questions.iter().zip(given).enumerate();
    told.map(|(i, (question, given))| {
        let shown = pictures(seen, given.files.len());
        seen += given.files.len();
        let said = match given.bare() {
            true => "(No answer)".to_string(),
            false => given.said("\n"),
        };
        let parts = [Some(said).filter(|said| !said.is_empty()), shown];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        format!("{}. {}\n{}", i + 1, question.prompt, parts.join("\n"))
    })
    .collect::<Vec<_>>()
    .join("\n\n")
}

impl Conv {
    fn current_answers(&self) -> Option<&Answers> {
        let turn = self.turns.last()?.started;
        Some(&self.answers).filter(|answers| answers.turn == turn)
    }

    pub fn answered(&self) -> bool {
        self.current_answers().is_some_and(|answers| answers.closed)
    }

    pub fn answering(&self) -> (usize, Option<&str>) {
        let Some(answers) = self.current_answers() else {
            return (0, None);
        };
        let given = answers.given.get(answers.at);
        (answers.at, given.and_then(|g| g.choice.as_deref()))
    }

    pub fn half_answered(&self) -> bool {
        let begun = |a: &Answers| !a.closed && a.given.iter().any(|g| !g.bare());
        self.current_answers().is_some_and(begun)
    }
}

impl Gray {
    fn answers(&mut self, count: usize) -> &mut Answers {
        let conv = self.conv_mut();
        let turn = conv.turns.last().map_or(0, |turn| turn.started);
        if conv.answers.turn != turn || conv.answers.given.len() != count {
            conv.answers = Answers {
                turn,
                given: vec![Given::default(); count],
                ..Answers::default()
            };
        }
        &mut conv.answers
    }

    pub fn picked_answer(&self, side: usize) -> bool {
        self.conv_at(side).answering().1.is_some() && self.offer(side).is_some()
    }

    pub fn answer_hint(&self, side: usize) -> Option<&'static str> {
        self.offer(side)?;
        Some(match self.conv_at(side).answering().1 {
            Some(_) => "Add a note or a picture, then press Enter",
            None => "Write your own answer",
        })
    }

    pub fn pick_answer(
        &mut self,
        side: usize,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let Some(offer) = self.offer(side) else {
            return;
        };
        let noted = !self.typed_in(side, cx).trim().is_empty() || !self.conv().bare();
        let answers = self.answers(offer.questions.len());
        if answers.moved.is_some_and(|at| at.elapsed() < SETTLED) {
            return;
        }
        let at = answers.at;
        let choice = &mut answers.given[at].choice;
        let again = choice.as_deref() == Some(label);
        *choice = (!again).then(|| label.to_string());
        if again || noted {
            self.sync(cx);
            return self.focus_composer(side, window, cx);
        }
        self.submit(window, cx);
    }

    pub fn holds_answer(
        &mut self,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let side = self.at;
        let command = typed.strip_prefix('/').is_some_and(|line| {
            let name = line.split_whitespace().next().unwrap_or_default();
            !name.is_empty() && !name.contains('/')
        });
        if command {
            return false;
        }
        let Some(offer) = self.offer(side) else {
            return false;
        };
        if typed.is_empty() && self.conv().bare() && !self.picked_answer(side) {
            return true;
        }
        if self.awaits_files(true, window, cx) {
            return true;
        }
        self.pass_answer(&offer, window, cx)
    }

    fn pass_answer(&mut self, offer: &Offer, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let side = self.at;
        let count = offer.questions.len();
        let at = self.answers(count).at;
        if at + 1 < count {
            self.show_answer(side, at + 1, count, window, cx);
            return true;
        }
        self.keep_answer(count, cx);
        let given = std::mem::take(&mut self.answers(count).given);
        self.conv_mut().answers.closed = true;
        if given.iter().all(Given::bare) {
            self.sync(cx);
            return true;
        }
        let said = together(offer, &given);
        self.conv_mut().files = given.into_iter().flat_map(|given| given.files).collect();
        self.fill(&said, window, cx);
        false
    }

    fn keep_answer(&mut self, count: usize, cx: &mut Context<Self>) {
        let text = self.typed_in(self.at, cx).trim().to_string();
        let files = std::mem::take(&mut self.conv_mut().files);
        let answers = self.answers(count);
        let at = answers.at;
        let given = &mut answers.given[at];
        (given.text, given.files) = (text, files);
    }

    fn show_answer(
        &mut self,
        side: usize,
        at: usize,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        self.keep_answer(count, cx);
        let answers = self.answers(count);
        answers.at = at;
        answers.moved = Some(Instant::now());
        let given = &mut answers.given[at];
        let (text, files) = (
            std::mem::take(&mut given.text),
            std::mem::take(&mut given.files),
        );
        self.conv_mut().files = files;
        self.fill(&text, window, cx);
        self.sync(cx);
    }

    pub fn answer_back(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        if self.awaits_files(false, window, cx) {
            return;
        }
        let Some(offer) = self.offer(side) else {
            return;
        };
        let count = offer.questions.len();
        let at = self.answers(count).at;
        if at > 0 {
            self.show_answer(side, at - 1, count, window, cx);
        }
    }

    pub fn skip_answer(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        if self.awaits_files(false, window, cx) {
            return;
        }
        let Some(offer) = self.offer(side) else {
            return;
        };
        let answers = self.answers(offer.questions.len());
        let at = answers.at;
        answers.given[at] = Given::default();
        self.conv_mut().files.clear();
        self.fill("", window, cx);
        if !self.pass_answer(&offer, window, cx) {
            self.submit(window, cx);
        }
    }

    pub fn close_answers(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        if self.awaits_files(false, window, cx) {
            return;
        }
        let Some(offer) = self.offer(side) else {
            return;
        };
        let count = offer.questions.len();
        self.keep_answer(count, cx);
        let given = std::mem::take(&mut self.answers(count).given);
        let typed: Vec<&str> = given.iter().map(|given| given.text.as_str()).collect();
        let typed: Vec<&str> = typed.into_iter().filter(|text| !text.is_empty()).collect();
        let text = typed.join("\n\n");
        let conv = self.conv_mut();
        conv.answers.closed = true;
        conv.files = given.into_iter().flat_map(|given| given.files).collect();
        self.fill(&text, window, cx);
        self.sync(cx);
    }
}
