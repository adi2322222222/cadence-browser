//! The page of the settings about AI: which programs may use the browser, and what their agents may
//! do. Everything about AI belongs here.

use std::sync::mpsc::{Receiver, channel};
use std::thread;

use egui::{Align, Button, Layout, Ui, WidgetInfo, WidgetType, vec2};

use crate::chrome::{Action, Sources};
use crate::downloads::open_file;
use crate::memory::Memory;
use crate::mode;
use crate::parts::{self, check, option, segments};
use crate::programs::{self, Problem, Program};
use crate::remote::{State, Wish};
use crate::remote_page::RemotePage;
use crate::rights::Rights;
use crate::shield::site_row;

/// What the page knows from the disk. It looks there once, when someone opens it.
pub struct AgentPage {
    rights: Rights,
    programs: Vec<Program>,
    /// The line whose button someone pressed last, and what came of it.
    answer: Option<(String, String)>,
    /// Why the last change of the rights isn't saved.
    problem: Option<String>,
    /// Whether there are files of agents.
    has_files: bool,
    /// The program that gets connected or disconnected right now, and where the result arrives.
    work: Option<(&'static str, Receiver<Outcome>)>,
    /// The programs whose own command didn't work.
    failed: Vec<&'static str>,
    remote: RemotePage,
}

type Outcome = (Program, Result<(), Problem>);

impl Default for AgentPage {
    fn default() -> Self {
        Self {
            rights: Rights::read(&mode::folder()),
            programs: programs::find(),
            answer: None,
            problem: None,
            has_files: mode::folder().join(mode::AGENT_FILES).exists(),
            work: None,
            failed: Vec::new(),
            remote: RemotePage::default(),
        }
    }
}

impl AgentPage {
    /// Returns what someone wants the window to do.
    pub fn show(&mut self, ui: &mut Ui, memory: &mut Memory, sources: &Sources) -> Option<Action> {
        let clean_pages = sources.sight.pages.len();
        let before = self.rights;
        ui.label(
            "An agent is an AI program, such as Claude, that uses websites for you. It works here \
             in your window, and a card says what it does. It can't see your other tabs, bookmarks, \
             history or passwords. What it reads usually goes to the company behind the AI.",
        );
        ui.add_space(4.0);
        check(ui, &mut self.rights.allowed, "Let agents use Hedgewren");
        if !self.rights.allowed {
            ui.label("Agents are turned off. One that was at work had to stop.");
        }
        let mut closes = false;
        if clean_pages > 0 {
            let what = match clean_pages {
                1 => "One is open now.".to_owned(),
                count => format!("{count} are open now."),
            };
            let what = format!("{what} They close ten minutes after the agent used them last.");
            ui.add_space(4.0);
            closes = offer(ui, "Clean pages", &what, "Close them");
        }

        self.places(ui, memory, sources.remote.is_some());

        ui.add_space(8.0);
        parts::heading(ui, "Connect an AI program");
        ui.label(
            "Do this once for each program. Then ask it, for example, to look something up with \
             Hedgewren.",
        );
        ui.add_space(4.0);
        self.connections(ui);

        let wish = sources.remote.and_then(|remote| match self.rights.allowed {
            true => self.remote.show(ui, remote),
            false => (!matches!(remote.state, State::Off)).then_some(Wish::TurnOff),
        });

        ui.add_space(8.0);
        parts::heading(ui, "What agents may do");
        for (acts, name, meaning) in [
            (
                true,
                "Read, click and type",
                "They can use a page as you do, also fill in and send forms, in your name where you \
                 are signed in. Many AI programs ask you before that.",
            ),
            (
                false,
                "Only read",
                "They can open pages, read them and look at them. Opening an address can still \
                 tell a website something.",
            ),
        ] {
            if option(ui, acts == self.rights.acts, name, meaning) {
                self.rights.acts = acts;
            }
        }
        ui.add_space(4.0);
        if self.rights.acts {
            explained(
                ui,
                &mut self.rights.scripts,
                "Let them run scripts",
                "A script can read and change everything in a page at once. In clean pages it just \
                 runs. In your tabs, you see it first and decide for each website. Afterwards the page \
                 can only reach websites that it already used, so nothing gets out to a new one.",
            );
        }
        explained(
            ui,
            &mut self.rights.asks,
            "Ask me before one starts",
            "Nothing happens until you press Allow. An agent that did nothing for half an hour, or \
             that you stopped, asks again. Without this, a program that you connected can start at \
             any time.",
        );
        explained(
            ui,
            &mut self.rights.home,
            "Let them open this computer and the home network",
            "You need this only for websites that you build yourself. It also lets agents open \
             your router and other devices at home.",
        );
        explained(
            ui,
            &mut self.rights.keeps_files,
            "Keep the files that agents get",
            "Long lists and other big results go into a file on this computer, where the agent can \
             read them. They are deleted when it is done, unless you turn this on. Clean slate \
             deletes them anyway.",
        );
        if self.has_files {
            let what = "Each agent has a folder of its own in there.";
            if offer(ui, "Files of agents", what, "Open folder")
                && let Err(error) = open_file(&mode::folder().join(mode::AGENT_FILES))
            {
                self.problem = Some(format!("The folder didn't open. {error}"));
            }
        }
        if self.rights != before {
            let result = self.rights.write(&mode::folder());
            self.problem = result.err().map(|error| {
                format!(
                    "Hedgewren couldn't save this, so agents may do what they could before. {error}"
                )
            });
        }
        if let Some(problem) = &self.problem {
            ui.label(problem);
        }
        closes.then_some(Action::CloseCleanPages).or(wish.map(Action::Remote))
    }

    /// Whether agents get real tabs or only clean pages.
    fn places(&mut self, ui: &mut Ui, memory: &mut Memory, has_remote: bool) {
        const PLACES: [(bool, &str); 2] = [(true, "Real tabs"), (false, "Clean pages")];
        ui.add_space(8.0);
        parts::heading(ui, "Where agents work");
        ui.label(
            "A real tab is one of yours, with the size and the settings of your window. Websites know \
             the agent as you there, so it can see and use whatever you are signed in to. You can use \
             the same tab with your mouse and keyboard.",
        );
        ui.label(
            "A clean page is shut off from all that: nobody is signed in, and nothing of yours is \
             known. You can watch it. An agent with real tabs can open clean pages too.",
        );
        ui.add_space(4.0);
        ui.label("Agents on this computer");
        segments(ui, &mut self.rights.tabs, &PLACES);
        if !has_remote {
            return;
        }
        ui.add_space(4.0);
        ui.label("Agents from afar, such as Claude on your phone");
        ui.push_id("afar", |ui| segments(ui, &mut self.rights.tabs_afar, &PLACES));
        if !self.rights.tabs_afar {
            return;
        }
        ui.add_space(4.0);
        explained(
            ui,
            &mut self.rights.asks_sites,
            "Ask me for each website",
            "Before an agent from afar uses a website in a real tab, you say yes for this time or for \
             always. Without this, it can use every website where you are signed in, also while you \
             are away.",
        );
        if !self.rights.asks_sites {
            return;
        }
        let sites = memory.contents().agent_sites().to_vec();
        if !sites.is_empty() {
            ui.add_space(4.0);
            ui.label("It can always use these:");
        }
        for site in sites {
            if site_row(ui, &site, "Remove") {
                memory.set_agent_site(&site, false);
                ui.ctx().request_repaint();
            }
        }
    }

    fn connections(&mut self, ui: &mut Ui) {
        if let Some((name, result)) = &self.work
            && let Ok((program, result)) = result.try_recv()
        {
            if matches!(result, Err(Problem::Command)) {
                self.failed.push(name);
            }
            let answer = result.err().map(|problem| explain(name, problem));
            self.answer = answer.map(|answer| ((*name).to_owned(), answer));
            let place = self.programs.iter_mut().find(|other| other.name == *name);
            place.into_iter().for_each(|place| *place = program.clone());
            self.work = None;
        }
        let mut wish = None;
        let said = |name: &str| {
            let answer = self.answer.as_ref().filter(|(line, _)| *line == name);
            answer.map(|(_, answer)| answer.as_str())
        };
        let at_work = self.work.as_ref().map(|(name, _)| *name);
        for program in &self.programs {
            let (name, is_connected) = (program.name, program.is_connected);
            let state = match (at_work == Some(name), is_connected) {
                (true, false) => "Connecting. This can take some seconds.".to_owned(),
                (true, true) => "Disconnecting. This can take some seconds.".to_owned(),
                (_, true) => {
                    format!("Connected. If it doesn't know Hedgewren yet, {}", program.then)
                }
                _ => "It is on this computer.".to_owned(),
            };
            let button = if is_connected { "Disconnect" } else { "Connect" };
            // Two at once could get into each other's way.
            if offer_if(ui, at_work.is_none(), name, said(name).unwrap_or(&state), button) {
                wish = Some(program.clone());
            }
        }
        const COMMAND: &str = "Paste the command into a terminal and press Enter.";
        const ENTRY: &str = "Paste the entry where the program lists its MCP servers.";
        const EXAMPLE: &str = "Read pages, collect rows and take pictures with commands. They only \
                               work in clean pages. Paste the example into a terminal.";
        let mut copied = None;
        for (name, what, button, text) in [
            ("Claude Code", COMMAND, "Copy command", programs::claude_code as fn() -> String),
            ("Codex", COMMAND, "Copy command", programs::codex),
            ("Other programs", ENTRY, "Copy entry", programs::entry),
            ("Terminal and scripts", EXAMPLE, "Copy example", programs::example),
        ] {
            // Its own button is above, unless that didn't work.
            let is_above = self.programs.iter().any(|program| program.name == name);
            let has_failed = self.failed.contains(&name);
            if is_above && !has_failed {
                continue;
            }
            let (label, what) = match has_failed {
                true => (format!("{name}, by hand"), format!("{what} It says what is wrong.")),
                false => (name.to_owned(), what.to_owned()),
            };
            if offer(ui, &label, said(&label).unwrap_or(&what), button) {
                ui.ctx().copy_text(text());
                copied = Some((label, format!("Copied. {what}")));
            }
        }
        if wish.is_some() || copied.is_some() {
            self.answer = copied;
            // The answer takes the place of a line that is already drawn.
            ui.ctx().request_repaint();
        }
        if let Some(mut program) = wish {
            let (sender, result) = channel();
            self.failed.retain(|name| *name != program.name);
            self.work = Some((program.name, result));
            let window = ui.ctx().clone();
            // Some of them only take a command of their own, which needs a moment.
            thread::spawn(move || {
                let result = program.connect(!program.is_connected);
                let _ = sender.send((program, result));
                window.request_repaint();
            });
        }
    }
}

/// Why a program isn't connected, or still is.
fn explain(name: &str, problem: Problem) -> String {
    match problem {
        Problem::File(error) => format!("Hedgewren couldn't change its file. {error}"),
        Problem::Strange(file) => format!(
            "Hedgewren doesn't understand {}, so it left the file as it is. Copy the entry for other \
             programs below, and add it there by hand.",
            file.display()
        ),
        Problem::Command => format!("{name} didn't take it. You can do it by hand below."),
    }
}

/// Something to turn on or off, with what it means below.
pub fn explained(ui: &mut Ui, value: &mut bool, name: &str, meaning: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        check(ui, value, name);
        ui.horizontal(|ui| {
            // Below the name, as with the parts that `option` draws.
            ui.add_space(28.0);
            ui.vertical(|ui| ui.label(meaning));
        });
    });
}

/// A program, what to know about it, and a button for it. Returns whether someone pressed that.
pub fn offer(ui: &mut Ui, name: &str, what: &str, button: &str) -> bool {
    offer_if(ui, true, name, what, button)
}

/// The same with a button that may do nothing at the moment.
fn offer_if(ui: &mut Ui, works: bool, name: &str, what: &str, button: &str) -> bool {
    let size = vec2(ui.available_width(), 0.0);
    let row = ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        let response = ui.add_enabled(works, Button::new(button));
        let label = format!("{button}: {name}");
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, works, &label));
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            parts::heading(ui, name);
            ui.label(what);
        });
        response.clicked()
    });
    row.inner
}
