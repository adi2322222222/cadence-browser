//! Runs the scripts of agents in a page, and remembers what a page writes to its console.
//!
//! A script runs with everything that the page itself can do, and with a few things less. A fence keeps
//! the page on the websites that it already used, see `hedgewren_gate::fence`. No click or key from
//! before counts, so it can't open tabs or reach the clipboard. And it ends when the browser wants
//! that, even in the middle of a loop.

use std::collections::VecDeque;

use hedgewren_gate::fence;
use hedgewren_gate::{Log, Mailbox};
use servo::{ConsoleLogLevel, JSValue, JavaScriptEvaluationError};
use uuid::Uuid;

use crate::Page;
use crate::reader::{Later, NoAnswer};

const RUNNER: &str = include_str!("script.js");
/// `script.js` stops a bit earlier, but the page could answer in its place.
const MOST_LETTERS: usize = 20_000_000;
/// How many lines of its console a page keeps, and how long each can be.
const MOST_LINES: usize = 300;
const MOST_IN_LINE: usize = 1000;
/// What the engine writes in front of an error in a script that has no address, as those of an agent.
const NAMELESS: &str = "Error at :";

/// How to read what an agent wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// It is one value, or one function to call.
    Value,
    /// It is several commands, with a `return` for the value.
    Commands,
}

/// A script that runs in a page, or did.
#[derive(Clone, Debug)]
pub struct Script(String);

/// What came of starting a script.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    Runs,
    /// The code makes no sense in this form. [`Page::take_mistake`] knows why.
    Senseless,
    /// It ended before it was done, because the browser wanted that.
    Stopped,
}

/// What is wrong with a script, and in which line of the code.
pub type Mistake = (String, Option<u32>);

/// The start of a script.
#[derive(Default)]
pub(crate) enum Trial {
    #[default]
    Over,
    Starts,
    Failed(Mistake),
}

/// How a script is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// It waits for something.
    Waiting,
    Nothing,
    Text(String),
    Json(String),
    /// What went wrong, and in which line of the code.
    Error(String, Option<u32>),
    /// The page that it ran in is gone.
    Gone,
}

/// Something that a page wrote to its console.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub level: &'static str,
    pub text: String,
}

/// The console of a page, the newest at the end.
#[derive(Clone, Debug, Default)]
pub struct Console {
    pub lines: VecDeque<Line>,
    /// How many older ones are not in here any more.
    pub forgotten: usize,
}

impl Console {
    /// The number that the next line gets.
    pub fn end(&self) -> usize {
        self.forgotten + self.lines.len()
    }

    /// The lines from this number on.
    pub fn since(&self, number: usize) -> impl Iterator<Item = &Line> {
        self.lines.iter().skip(number.saturating_sub(self.forgotten))
    }

    pub(crate) fn add(&mut self, level: &ConsoleLogLevel, text: &str) {
        let level = match level {
            ConsoleLogLevel::Error => "error",
            ConsoleLogLevel::Warn => "warning",
            ConsoleLogLevel::Info => "info",
            ConsoleLogLevel::Debug | ConsoleLogLevel::Trace => "debug",
            ConsoleLogLevel::Log | ConsoleLogLevel::Dir | ConsoleLogLevel::Table => "log",
        };
        // An error that comes later, for example in a timer.
        let text = match error_in_script(text) {
            Some((text, Some(line))) => format!("{text} (line {line} of your script)"),
            Some((text, None)) => text,
            None => text.to_owned(),
        };
        let text = match text.char_indices().nth(MOST_IN_LINE) {
            Some((end, _)) => format!("{}...", &text[..end]),
            None => text,
        };
        if self.lines.len() == MOST_LINES {
            self.lines.pop_front();
            self.forgotten += 1;
        }
        self.lines.push_back(Line { level, text });
    }

    /// Forgets the lines of the page before. The numbers go on, so that nobody mixes them up.
    pub(crate) fn clear(&mut self) {
        self.forgotten += self.lines.len();
        self.lines.clear();
    }
}

/// An error in the script of an agent, and its line in what the agent wrote.
pub(crate) fn error_in_script(message: &str) -> Option<Mistake> {
    let (place, text) = message.strip_prefix(NAMELESS)?.split_once(' ')?;
    let line = place.split(':').next()?.parse().ok()?;
    Some((text.to_owned(), line_in_code(line)))
}

/// The line in the code of an agent for one in the whole script.
fn line_in_code(line: u32) -> Option<u32> {
    let before = RUNNER.trim_end().lines().count() as u32;
    line.checked_sub(before).filter(|line| *line > 0)
}

impl Page {
    /// Starts the script of an agent in the page that is here now. If the tab moves on before that, the
    /// script doesn't run. If the code makes no sense in one form, it did nothing.
    pub fn run_script(&self, code: &str, form: Form) -> (Script, Later<Start>) {
        let listener = self.listener().clone();
        listener.forget_input();
        listener.is_running.set(true);
        listener.sleep.touched.set(true);
        listener.trial.replace(Trial::Starts);
        // Nobody can guess the name, and nobody can list the names of constants.
        let name = format!("hedgewren_{}", Uuid::new_v4().simple());
        let (open, code, close) = match form {
            Form::Value => ("return (", code.trim_end_matches([';', ' ', '\t', '\r', '\n']), ")"),
            Form::Commands => ("", code, ""),
        };
        let mark = fence::mark(self.address().as_ref());
        let runner = RUNNER.trim_end();
        let script =
            format!("{mark}const {name} = {runner}(async ref => {{ {open}\n{code}\n{close} }}); 0");
        let (later, answer) = Later::new();
        self.view().evaluate_javascript(script, move |result| {
            listener.is_running.set(false);
            // The reason is a message to the console, which may still be on its way.
            if !matches!(result, Err(JavaScriptEvaluationError::CompilationFailure)) {
                listener.trial.replace(Trial::Over);
            }
            answer(match result {
                Ok(_) => Ok(Start::Runs),
                Err(JavaScriptEvaluationError::CompilationFailure) => Ok(Start::Senseless),
                Err(JavaScriptEvaluationError::EvaluationFailure(None)) => Ok(Start::Stopped),
                Err(error) => {
                    log::warn!("a script of an agent didn't start: {error:?}");
                    Err(NoAnswer)
                }
            });
        });
        (Script(name), later)
    }

    /// What was wrong with the last script that made no sense, and in which line. This can come a moment
    /// after the answer.
    pub fn take_mistake(&self) -> Option<Mistake> {
        let trial = &self.listener().trial;
        match trial.take() {
            Trial::Failed(mistake) => Some(mistake),
            before => {
                trial.replace(before);
                None
            }
        }
    }

    /// Asks how a script is doing.
    pub fn look_at_script(&self, Script(name): &Script) -> Later<Outcome> {
        let listener = self.listener().clone();
        listener.is_running.set(true);
        let (later, answer) = Later::new();
        let look = format!("typeof {name} === 'undefined' ? ['gone'] : {name}()");
        self.view().evaluate_javascript(look, move |result| {
            listener.is_running.set(false);
            answer(Ok(match &result {
                Ok(JSValue::Array(parts)) => read_outcome(parts).unwrap_or(Outcome::Gone),
                _ => Outcome::Gone,
            }));
        });
        later
    }

    /// Ends the script that has the page at the moment, if an agent ran one here. The page goes on. This
    /// may take several tries, because a page can start it again and again. If nothing runs, it could
    /// end the next script of the page instead.
    pub fn stop_script(&self) {
        fence::stop_script(self.view().id());
    }

    /// Whether the script of an agent has the page at the moment.
    pub fn is_running_script(&self) -> bool {
        self.listener().is_running.get()
    }

    /// Keeps what the page writes to its console and what it loads, or forgets it.
    pub fn keep_logs(&self, keeps: bool) {
        let listener = self.listener();
        listener.console.replace_with(|console| keeps.then(|| console.take().unwrap_or_default()));
        if let Some(mailbox) = listener.news.get() {
            mailbox.keep_log(keeps);
        }
    }

    pub fn console(&self) -> Console {
        self.listener().console.borrow().clone().unwrap_or_default()
    }

    /// What the page asked for from the internet.
    pub fn files(&self) -> Log {
        self.listener().news.get().map(Mailbox::log).unwrap_or_default()
    }
}

fn read_outcome(parts: &[JSValue]) -> Option<Outcome> {
    let text = |text: &String| (text.len() <= MOST_LETTERS).then(|| text.clone());
    Some(match parts {
        [JSValue::String(what)] if what == "waiting" => Outcome::Waiting,
        [JSValue::String(what)] if what == "nothing" => Outcome::Nothing,
        [JSValue::String(what), JSValue::String(value)] if what == "text" => {
            Outcome::Text(text(value)?)
        }
        [JSValue::String(what), JSValue::String(value)] if what == "json" => {
            Outcome::Json(text(value)?)
        }
        [JSValue::String(what), JSValue::String(error), JSValue::Number(line)]
            if what == "error" =>
        {
            Outcome::Error(text(error)?, line_in_code(*line as u32))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_names_the_line_that_the_agent_wrote() {
        let before = RUNNER.trim_end().lines().count();
        let error =
            |line: usize| error_in_script(&format!("Error at :{}:7 Oops: no", before + line));
        assert_eq!(error(1), Some(("Oops: no".to_owned(), Some(1))));
        assert_eq!(error(12), Some(("Oops: no".to_owned(), Some(12))));
        assert_eq!(error(0), Some(("Oops: no".to_owned(), None)));
        assert_eq!(error_in_script("Error at https://a.example/a.js:3:7 Oops"), None);
    }

    #[test]
    fn a_console_keeps_the_newest_lines() {
        let mut console = Console::default();
        for number in 0..MOST_LINES + 5 {
            console.add(&ConsoleLogLevel::Log, &format!("line {number}"));
        }
        assert_eq!((console.lines.len(), console.forgotten), (MOST_LINES, 5));
        let end = console.end();
        console.add(&ConsoleLogLevel::Warn, &"a".repeat(2 * MOST_IN_LINE));
        let new: Vec<_> = console.since(end).collect();
        assert_eq!((new.len(), new[0].level), (1, "warning"));
        assert_eq!(new[0].text.len(), MOST_IN_LINE + 3);
        console.clear();
        assert_eq!((console.since(0).count(), console.end()), (0, end + 1));
    }
}
