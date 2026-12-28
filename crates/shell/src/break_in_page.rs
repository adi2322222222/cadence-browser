//! The page on which someone can watch a hacked page try to get out.
//!
//! The attacks are in `break_in.rs` of `hedgewren-sandbox`. This page only shows what came of them,
//! also when one gets out. `hedgewren --break-in-test` shows the same in a terminal.

use std::process::ExitCode;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use egui::{
    Align, Button, CentralPanel, Frame, Id, Key, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::{NAME, Url};
use hedgewren_sandbox::{ATTACKS, Attempt};

use crate::chrome::Action;
use crate::dots;
use crate::look::{self, accent, faded, ink, shade};
use crate::motion;
use crate::parts::{self, icon_button};
use crate::updates::VERSION;

/// Where to tell us about a way out.
const REPORT: &str = "https://github.com/adi2322222222/cadence-browser/security/advisories/new";
/// How wide the page is at most.
const PAGE: f32 = 760.0;
/// The most room that a line of text gets.
const TEXT: f32 = 560.0;
const EDGE: f32 = 24.0;
/// How high an attack is.
const ROW: f32 = 24.0;
/// How wide the names of the attacks are.
const NAMES: f32 = 272.0;
/// How far the way without the lock is from the one behind it.
const GAP: f32 = 24.0;
/// Where the hedge stands on the way of a page.
const HEDGE: f32 = 0.6;
/// Someone who hears nothing for this long won't hear anything any more. One attack alone can take
/// 45 seconds.
const PATIENCE: Duration = Duration::from_secs(100);

const REHEARSAL: &str = "Linux has no lock for pages yet, so nothing is tried here. This is only a \
                         rehearsal of what Windows shows.";

enum News {
    Tried(Attempt),
    Ended(Result<(), String>),
}

enum State {
    Running,
    Done,
    Failed(String),
}

/// Which attacks worked without the lock, and which ones behind it, as far as they are over.
#[derive(Default)]
struct Results {
    free: Vec<bool>,
    locked_in: Vec<bool>,
}

/// One run of the test.
struct Test {
    news: Receiver<News>,
    results: Results,
    state: State,
    last: Instant,
}

#[derive(Default)]
pub struct BreakInPage {
    test: Option<Test>,
}

impl Test {
    fn start(ui: &Ui) -> Self {
        let (sender, news) = channel();
        let ctx = ui.ctx().clone();
        thread::spawn(move || {
            let tell = |news| {
                // Nobody listens any more once the page is closed.
                let _ = sender.send(news);
                ctx.request_repaint();
            };
            let ended = run(|attempt| tell(News::Tried(attempt)));
            tell(News::Ended(ended.map_err(|error| error.to_string())));
        });
        Self { news, results: Results::default(), state: State::Running, last: Instant::now() }
    }

    fn listen(&mut self) {
        while let Ok(news) = self.news.try_recv() {
            self.last = Instant::now();
            match news {
                News::Tried(attempt) => self.results.add(attempt),
                News::Ended(Ok(())) => self.state = State::Done,
                News::Ended(Err(error)) => self.state = State::Failed(error),
            }
        }
        if self.is_running() && self.last.elapsed() > PATIENCE {
            self.state = State::Failed("the played page went silent".to_owned());
        }
    }

    fn is_running(&self) -> bool {
        matches!(self.state, State::Running)
    }
}

impl Results {
    fn add(&mut self, attempt: Attempt) {
        let list = if attempt.is_locked_in { &mut self.locked_in } else { &mut self.free };
        list.push(attempt.worked);
    }

    /// How many attacks worked without the lock, and how many behind it.
    fn counts(&self) -> (usize, usize) {
        let count = |list: &[bool]| list.iter().filter(|worked| **worked).count();
        (count(&self.free), count(&self.locked_in))
    }

    /// The results as a text for others.
    fn report(&self) -> String {
        let (free, locked_in) = self.counts();
        let all = ATTACKS.len();
        let mut text = format!(
            "Break-in test of {NAME} {VERSION}\nWithout the lock, {free} of {all} attacks worked. \
             Behind it: {locked_in}.\n"
        );
        if !cfg!(windows) {
            text = format!("{REHEARSAL}\n{text}");
        }
        for (index, attack) in ATTACKS.iter().enumerate() {
            let what = result(self.free.get(index).copied(), self.locked_in.get(index).copied());
            text += &format!("- {attack}: {what}\n");
        }
        text + "This doesn't show that no other attack can work.\n"
    }
}

/// Runs the test for a terminal. It succeeds if every attack works without the lock, and none does
/// behind it.
pub fn run_in_terminal() -> ExitCode {
    let mut results = Results::default();
    if let Err(error) = run(|attempt| results.add(attempt)) {
        println!("The test broke off, so it shows nothing: {error}.");
        return ExitCode::FAILURE;
    }
    print!("{}", results.report());
    let is_good = cfg!(windows) && results.counts() == (ATTACKS.len(), 0);
    if is_good { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(windows)]
fn run(tell: impl FnMut(Attempt)) -> std::io::Result<()> {
    hedgewren_sandbox::break_in(hedgewren_sandbox::MachineCode::OnlyFromFiles, tell)
}

#[cfg(not(windows))]
fn run(tell: impl FnMut(Attempt)) -> std::io::Result<()> {
    hedgewren_sandbox::rehearse_break_in(tell);
    Ok(())
}

impl BreakInPage {
    /// Returns whether the person wants to close it.
    pub fn show(&mut self, root: &mut Ui, actions: &mut Vec<Action>) -> bool {
        if let Some(test) = &mut self.test {
            test.listen();
            if test.is_running() {
                root.ctx().request_repaint_after(PATIENCE);
            }
        }
        let mut leaves = false;
        let width = (root.available_width() - 2.0 * EDGE).min(PAGE);
        let side = ((root.available_width() - width) / 2.0).max(0.0);
        CentralPanel::default().frame(Frame::NONE).show(root, |ui| {
            ScrollArea::vertical().id_salt("break-in").auto_shrink(false).show(ui, |ui| {
                let edges = Margin { left: 0, right: 0, top: 10, bottom: 24 };
                Frame::new().inner_margin(edges).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(side);
                        let layout = Layout::top_down(Align::Min);
                        ui.allocate_ui_with_layout(vec2(width, 0.0), layout, |ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                            leaves = self.contents(ui, actions);
                        });
                    });
                });
            });
        });
        leaves || root.input(|input| input.key_pressed(Key::Escape))
    }

    fn contents(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) -> bool {
        let mut leaves = false;
        ui.horizontal(|ui| {
            ui.label(look::title("Break-in test", 2.0).color(ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                leaves = icon_button(ui, "Close (Esc)", true, dots::CROSS).clicked();
            });
        });
        words(
            ui,
            "Every website is locked in a process of its own. Here you can watch a page that somebody \
             has hacked try to get out: first without the lock, so that you see that the attacks are \
             real, and then behind it.",
        );
        if !cfg!(windows) {
            words(ui, REHEARSAL);
        }
        self.start_and_result(ui);
        self.attacks(ui);

        ui.add_space(8.0);
        ui.label(look::heading("What this doesn't show"));
        words(
            ui,
            "These attacks fail, but that doesn't mean that no other one can work. Nobody outside has \
             checked Hedgewren yet, and it draws pages and loads them in a process that has no such \
             lock. A website for which you turned on faster scripts can also do the two things with \
             machine code.",
        );
        if ui.button("I know a way out").on_hover_text("Tell us in private, on GitHub").clicked()
            && let Ok(address) = Url::parse(REPORT)
        {
            actions.push(Action::OpenInNewTab(address));
        }
        ui.add_space(8.0);
        ui.label(look::heading("What happens on your computer"));
        words(
            ui,
            "Hedgewren starts itself once more and plays the hacked page. Everything that it attacks \
             is only there for this test, so your own files stay untouched. It also tries to reach \
             example.com and 1.1.1.1 on the internet, without your proxy if you have one.",
        );
        leaves
    }

    /// The button, and next to it how far the test is or what came of it.
    fn start_and_result(&mut self, ui: &mut Ui) {
        let is_running = self.test.as_ref().is_some_and(Test::is_running);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let name = if self.test.is_some() { "Try again" } else { "Try to break in" };
            if ui.add_enabled(!is_running, Button::new(name)).clicked() {
                self.test = Some(Test::start(ui));
            }
            let Some(test) = &self.test else { return };
            if matches!(test.state, State::Done) && ui.button("Copy the result").clicked() {
                ui.ctx().copy_text(test.results.report());
            }
        });
        let Some(test) = &self.test else {
            ui.label("It takes a few seconds.");
            return;
        };
        match &test.state {
            State::Running if test.results.free.len() < ATTACKS.len() => {
                ui.label(format!(
                    "Without the lock: {} of {}",
                    test.results.free.len(),
                    ATTACKS.len()
                ));
            }
            State::Running => {
                ui.label(format!(
                    "Behind the lock: {} of {}",
                    test.results.locked_in.len(),
                    ATTACKS.len()
                ));
            }
            State::Failed(why) => {
                words(ui, &format!("The test broke off, so it shows nothing: {why}."));
            }
            State::Done => {
                let (free, locked_in) = test.results.counts();
                let stopped = free.saturating_sub(locked_in);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let strong = |text: String| RichText::new(text).font(look::bold(look::body()));
                    ui.label(format!(
                        "Without the lock, {free} of {} attacks worked.",
                        ATTACKS.len()
                    ));
                    if locked_in == 0 {
                        ui.label("The lock stopped");
                        ui.label(strong(format!("all {stopped}")).color(accent()));
                        ui.label("of them.");
                    } else {
                        ui.label(strong(format!(
                            "{locked_in} worked behind it too. Please tell us."
                        )));
                    }
                });
            }
        }
    }

    /// All attacks, with the way that each of them went.
    fn attacks(&self, ui: &mut Ui) {
        let (free, locked_in) = self
            .test
            .as_ref()
            .map_or((&[][..], &[][..]), |test| (&test.results.free, &test.results.locked_in));
        ui.add_space(4.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let size = vec2(ui.available_width(), ROW * (ATTACKS.len() + 1) as f32);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let room = ((area.width() - NAMES - GAP) / 2.0).max(60.0);
            let left = area.with_min_x(area.left() + NAMES).with_max_x(area.left() + NAMES + room);
            let right = left.translate(vec2(room + GAP, 0.0));
            for (column, name) in [(left, "Without the lock"), (right, "Behind the lock")] {
                let head = column.with_max_y(column.top() + ROW);
                parts::text(ui, head, name, look::bold(look::body()), ink());
            }
            let hedge = right.left() + (room * HEDGE).round();
            for (index, name) in ATTACKS.iter().enumerate() {
                let top = area.top() + ROW * (index + 1) as f32;
                let row = |column: Rect| Rect::from_x_y_ranges(column.x_range(), top..=top + ROW);
                let (free, locked_in) = (free.get(index).copied(), locked_in.get(index).copied());
                let id = Id::new(("attack", index));
                let response = ui.interact(row(area), id, Sense::hover());
                let label = format!("{name}: {}", result(free, locked_in));
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
                parts::text(ui, row(area).with_max_x(left.left()), name, look::body(), ink());
                way(ui, id.with("free"), row(left), free, None);
                way(ui, id.with("locked in"), row(right), locked_in, Some(hedge));
            }
            dots::hedge(ui.painter(), hedge, right.top() + ROW..=right.bottom(), faded());
        });
    }
}

/// Draws how far a page got: to the end, or only to the hedge.
fn way(ui: &Ui, id: Id, place: Rect, worked: Option<bool>, hedge: Option<f32>) {
    let state = worked.map_or(0, |worked| 1 + u64::from(worked));
    motion::mark(ui.ctx(), id, place, state);
    let start = place.left_center();
    let end = place.right() - 10.0;
    match (worked, hedge) {
        (None, _) => dots::trail(ui.painter(), start, end - 8.0, shade()),
        (Some(true), _) => {
            dots::trail(ui.painter(), start, end - 8.0, ink());
            dots::draw(ui.painter(), pos2(end, start.y), ink(), dots::FORWARD);
        }
        (Some(false), Some(hedge)) => {
            dots::trail(ui.painter(), start, end - 8.0, shade());
            dots::trail(ui.painter(), start, hedge - 12.0, ink());
            dots::thorn(ui.painter(), pos2(hedge, start.y), accent());
        }
        // For example without a connection to the internet.
        (Some(false), None) => {
            parts::text(ui, place, "Didn't work here", look::small(), faded());
        }
    }
}

/// What came of an attack, in words.
fn result(free: Option<bool>, locked_in: Option<bool>) -> &'static str {
    match (free, locked_in) {
        (None, _) => "not tried yet",
        (Some(true), None) => "works without the lock",
        (Some(false), None) => "doesn't work here even without the lock",
        (Some(true), Some(false)) => "works without the lock, and is stopped behind it",
        (Some(false), Some(false)) => "works neither without the lock nor behind it",
        (_, Some(true)) => "gets out from behind the lock",
    }
}

fn words(ui: &mut Ui, text: &str) {
    let width = ui.available_width().min(TEXT);
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| ui.label(text));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_out_is_never_hidden() {
        let all = ATTACKS.len();
        let mut locked_in = vec![false; all];
        let good = Results { free: vec![true; all], locked_in: locked_in.clone() }.report();
        assert!(good.contains("16 of 16 attacks worked. Behind it: 0."), "{good}");
        assert!(!good.contains("gets out"), "{good}");
        locked_in[5] = true;
        let bad = Results { free: vec![true; all], locked_in }.report();
        assert!(bad.contains("Behind it: 1."), "{bad}");
        assert!(bad.contains("- Start a program: gets out from behind the lock"), "{bad}");
        // An attack that doesn't work anyway is no success of the lock.
        let offline = Results { free: vec![false; all], locked_in: vec![false; all] }.report();
        assert!(offline.contains("0 of 16 attacks worked"), "{offline}");
        assert!(!offline.contains("is stopped"), "{offline}");
    }
}
