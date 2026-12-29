//! Runs the scripts of agents, and shows what a page wrote to its console and what it loaded.
//!
//! In clean pages a script just runs. In a tab of the person, they see it first and decide for each
//! website. What a script can do is in `hedgewren_engine::Script` and `hedgewren_gate::fence`.

use std::thread;
use std::time::{Duration, Instant};

use hedgewren_agent::{Code, Outline, PageLog, Part, RunScript, visible};
use hedgewren_core::{RequestKind, Unwanted};
use hedgewren_engine::{
    Console, File, Form, Later, Line, Log, Mistake, NoAnswer, Outcome, Page, Start,
};

use super::{
    ANSWERING, DECIDING, Done, QUIET, REACTING, REST, RESTLESS, Session, Stop, TICK, clean, shown,
};
use crate::guest::Permit;
use crate::shield;

/// How long a script may take, if the agent doesn't say it, and at most.
const USUAL: f32 = 10.0;
const LONGEST: f32 = 30.0;
/// How often to stop a page that starts the same thing again and again.
const MOST_STOPS: usize = 4;
/// How often to call the page while the reason for a mistake is on its way.
const MOST_CALLS: usize = 20;
/// How many letters of a value, of the console and of a log an agent gets at once.
const MOST_VALUE: usize = 12_000;
const MOST_CONSOLE: usize = 4_000;
/// No line of a log is longer than this.
const MOST_LINE: usize = 600;
/// How many websites that a script couldn't reach the agent gets to know.
const MOST_ESCAPES: usize = 5;

/// How a script ended.
struct Ran {
    outcome: Outcome,
    /// Whether it had the page for so long that Hedgewren ended it.
    was_stopped: bool,
}

impl Session {
    /// Runs a script and tells the agent what came of it.
    pub(super) fn run_script(
        &mut self,
        RunScript { code: Code(code), seconds }: RunScript,
    ) -> Done {
        if !self.rights.scripts {
            return Err(NO_SCRIPTS.into());
        }
        self.settle(QUIET)?;
        let state = self.state()?;
        if state.has_message || state.has_failed || state.has_crashed {
            return Err(Stop::Look);
        }
        let seconds = seconds.filter(|seconds| seconds.is_finite()).unwrap_or(USUAL);
        let most = Duration::from_secs_f32(seconds.clamp(1.0, LONGEST));
        let (before, since) = (self.page(Page::console)?.end(), Instant::now());

        let result = self.script_through(&code, most);
        if result.is_err() {
            // Nobody waits for it any more. If the page is gone too, there is nothing to end.
            let ends = |page: &Page| {
                if page.is_running_script() {
                    page.stop_script();
                }
            };
            let _ = self.page(ends);
        }
        if result.is_err() && self.known().is_stuck {
            // Some scripts go on whatever happens, for example one that only makes promises.
            if let Some(address) = self.page(Page::address)? {
                self.visit(&address)?;
                self.note(RELOADED)?;
                let mut answer = self.whole_page()?;
                answer.failed = true;
                return Ok(answer);
            }
        }
        let ran = match result {
            // It goes on once someone answered.
            Err(Stop::Look) => {
                self.note(
                    "Your script waits until then. You don't get its value, so let it write that to \
                     the console and use page_log.",
                )?;
                return Err(Stop::Look);
            }
            result => result?,
        };

        self.acts(REACTING);
        // It can leave something behind that never ends either.
        let call = self.page(Page::call)?;
        if self.answer_of(&call, Instant::now() + RESTLESS)?.1 {
            self.note(
                "Something that the script left behind kept the page busy, so Hedgewren stopped that \
                 too.",
            )?;
        }
        // What it wrote to the console has arrived once the page answered.
        self.settle(QUIET)?;
        let console = self.page(Page::console)?;
        let files = self.page(Page::files)?;
        self.word(&code, most, ran, &lines_since(&console, before), &escapes(&files, since))
    }

    /// Runs a script until its end, but not for longer than `most`.
    fn script_through(&mut self, code: &str, most: Duration) -> Done<Ran> {
        let mut forms = [Form::Value, Form::Commands].into_iter();
        let stopped = Ran { outcome: Outcome::Waiting, was_stopped: true };
        let (script, end) = loop {
            // The second one always has the better error.
            let form = forms.next().unwrap_or(Form::Commands);
            let (script, start) = self.ask_for_script(code, form)?;
            let end = Instant::now() + most;
            match self.answer_of(&start, end)? {
                (Some(Start::Runs), false) => break (script, end),
                (Some(Start::Senseless), _) => {
                    let (why, line) = self.mistake()?;
                    if form == Form::Commands {
                        let outcome = Outcome::Error(format!("SyntaxError: {why}"), line);
                        return Ok(Ran { outcome, was_stopped: false });
                    }
                }
                _ => return Ok(stopped),
            }
        };
        let mut rest = TICK / 4;
        loop {
            let own = script.clone();
            let look = self.page(move |page| page.look_at_script(&own))?;
            match self.answer_of(&look, end)? {
                (Some(Outcome::Waiting) | None, true) => return Ok(stopped),
                (Some(Outcome::Waiting), false) if Instant::now() < end => {
                    thread::sleep(rest);
                    rest = (rest * 2).min(TICK * 6);
                }
                (Some(outcome), was_stopped) => return Ok(Ran { outcome, was_stopped }),
                (None, false) => return Ok(Ran { outcome: Outcome::Gone, was_stopped: false }),
            }
        }
    }

    /// Starts a script, once the person allowed that.
    fn ask_for_script(
        &mut self,
        code: &str,
        form: Form,
    ) -> Done<(hedgewren_engine::Script, Later<Start>)> {
        let start = Instant::now();
        let result = loop {
            let own = code.to_owned();
            match self.ask_there(move |browser, seat| browser.agent_scripts(seat, &own, form)) {
                Ok(Permit::Runs(script, start)) => return Ok((script, start)),
                Ok(Permit::Refused(site)) => {
                    break Err(format!(
                        "The person didn't allow scripts on {site}. Go on without one, or do it in a \
                         clean page: use open_page with clean."
                    )
                    .into());
                }
                // The question stays, so that they can still say yes.
                Ok(Permit::Asking) if start.elapsed() > DECIDING => return Err(UNANSWERED.into()),
                Ok(Permit::Asking) => {}
                Err(stop) => break Err(stop),
            }
            thread::sleep(TICK * 6);
            if let Err(stop) = self.state() {
                break Err(stop);
            }
        };
        self.ask(|browser, seat| browser.agent_asks_no_more(seat.session))?;
        result
    }

    /// Finds out what is wrong with a script.
    fn mistake(&mut self) -> Done<Mistake> {
        for _ in 0..MOST_CALLS {
            if let Some(mistake) = self.page(Page::take_mistake)? {
                return Ok(mistake);
            }
            // It has arrived at the latest when the page answered a few times.
            let call = self.page(Page::call)?;
            self.wait_for(&call, ANSWERING)?;
        }
        Ok(("this is no script".to_owned(), None))
    }

    /// Waits for an answer of a page in which a script runs. If there is none in the end, that script
    /// has to stop. Returns whether that was so, and no answer if the page has none.
    fn answer_of<T: 'static>(&mut self, later: &Later<T>, end: Instant) -> Done<(Option<T>, bool)> {
        let (mut end, mut stops) = (end, 0);
        loop {
            match later.wait(TICK) {
                Some(Ok(answer)) => return Ok((Some(answer), stops > 0)),
                Some(Err(NoAnswer)) => return Ok((None, stops > 0)),
                None => {}
            }
            let state = self.state()?;
            if state.has_message || state.has_crashed {
                return Err(Stop::Look);
            }
            if Instant::now() < end {
                continue;
            }
            if stops == MOST_STOPS {
                self.known().is_stuck = true;
                return Err(STUCK.into());
            }
            self.page(Page::stop_script)?;
            stops += 1;
            end = Instant::now() + REST;
        }
    }

    /// Tells the agent what came of its script. What the page could have written is between the marks.
    fn word(
        &mut self,
        code: &str,
        most: Duration,
        Ran { outcome, was_stopped }: Ran,
        console: &[String],
        escapes: &[String],
    ) -> Done {
        let mut inside = Vec::new();
        let mut notes = Vec::new();
        let seconds = most.as_secs_f32().round();
        let failed = was_stopped
            || !matches!(outcome, Outcome::Nothing | Outcome::Text(_) | Outcome::Json(_));
        if was_stopped {
            notes.push(format!(
                "The script was still busy after {seconds} seconds, so Hedgewren stopped it. The page \
                 goes on. Do less at once, or give it more seconds."
            ));
        }
        let mut file = None;
        match outcome {
            Outcome::Text(value) => file = self.put_value(&value, "txt", &mut inside, &mut notes),
            Outcome::Json(value) => file = self.put_value(&value, "json", &mut inside, &mut notes),
            Outcome::Nothing => {
                notes.push("It is done and returned nothing. Use return to get a value.".to_owned());
            }
            Outcome::Error(what, line) => {
                inside.push(clean(&what));
                notes.push(match line.and_then(|line| Some((line, code.lines().nth(line as usize - 1)?))) {
                    Some((number, line)) => {
                        let line: String = line.trim().chars().take(200).collect();
                        format!("The script failed in line {number}: {line}")
                    }
                    None => "The script failed.".to_owned(),
                });
            }
            Outcome::Waiting if was_stopped => {}
            Outcome::Waiting => notes.push(format!(
                "The script still waits for something after {seconds} seconds, so there is no value. \
                 What it started goes on. Give it more seconds, or let it write to the console and use \
                 page_log later."
            )),
            Outcome::Gone => notes.push(
                "Another page came before the script was done, so there is no value. Use read_page to \
                 see it."
                    .to_owned(),
            ),
        }
        if !console.is_empty() {
            // The newest say most about what went wrong.
            let (shown, left) = newest(console, MOST_CONSOLE);
            inside.push(format!("\nConsole:\n{}", shown.join("\n")));
            if left > 0 {
                notes
                    .push(format!("{left} older lines of the console are left out. Use page_log."));
            }
        }
        if !escapes.is_empty() {
            inside.push(format!("\nNot reached:\n{}", escapes.join("\n")));
            notes.push(NOT_REACHED.to_owned());
        }
        if self.is_news()? {
            notes.push("The page shows something new. Use read_page to see it.".to_owned());
        }
        let text = inside.join("\n");
        let mut answer = self.describe(Some(text.trim_start_matches('\n')))?;
        answer.text = [answer.text].into_iter().chain(notes).collect::<Vec<_>>().join("\n");
        answer.failed |= failed;
        answer.file = file;
        Ok(answer)
    }

    /// Puts what a script returned into the answer. If it is too much, all of it is in a file, and
    /// for a command it always is. Returns where that is.
    fn put_value(
        &self,
        value: &str,
        kind: &str,
        inside: &mut Vec<String>,
        notes: &mut Vec<String>,
    ) -> Option<String> {
        let value = visible(value);
        if self.agent.is_command {
            let file = self.write_file("result", kind, value.as_bytes());
            return file.map_err(|why| notes.push(why)).ok();
        }
        let Some((end, _)) = value.char_indices().nth(MOST_VALUE) else {
            inside.push(if value.is_empty() { "(an empty text)".to_owned() } else { value });
            return None;
        };
        inside.push(format!("{}...", &value[..end]));
        let count = value.chars().count();
        let file = self.write_file("result", kind, value.as_bytes());
        notes.push(match &file {
            Ok(file) => format!(
                "These are the first {MOST_VALUE} of {count} letters. All of it is in this file, \
                 which stays until you are done with Hedgewren: {file}"
            ),
            Err(why) => format!(
                "These are the first {MOST_VALUE} of {count} letters. {why} Let the script return \
                 less."
            ),
        });
        file.ok()
    }

    /// Whether the page shows something else than what the agent saw last.
    fn is_news(&mut self) -> Done<bool> {
        let visits = self.state()?.visits;
        let Some((_, seen)) = self.known().seen.clone().filter(|(visit, _)| *visit == visits)
        else {
            return Ok(false);
        };
        match self.outline(false) {
            Ok(now) => Ok(now != seen),
            // The answer about the script counts more than this.
            Err(Stop::Because(_) | Stop::Look) => Ok(false),
            Err(Stop::Unwanted) => Err(Stop::Unwanted),
        }
    }

    /// Shows what the page wrote to its console and what it loaded.
    pub(super) fn page_log(&mut self, PageLog { get, find, from_line }: PageLog) -> Done {
        // What the page wrote just now has arrived once it answers.
        let call = self.page(Page::call)?;
        self.wait_for(&call, ANSWERING)?;
        let console = self.page(Page::console)?;
        let Log { files, forgotten } = self.page(Page::files)?;
        let mut lines = Vec::new();
        if get != Part::Files {
            lines.extend(lines_since(&console, 0));
        }
        if get != Part::Console {
            lines.extend(files.iter().map(describe_file));
        }
        let count = lines.len();
        let find = find.filter(|text| !text.trim().is_empty()).map(|text| text.to_lowercase());
        if let Some(find) = &find {
            lines.retain(|line| line.to_lowercase().contains(find));
        }
        let from = from_line.unwrap_or(1).max(1);
        let (text, last) = Outline::new(&lines.join("\n")).part(from, MOST_VALUE);
        let total = lines.len();
        self.note(match (total, &find) {
            (0, None) => {
                "There is nothing in the log yet. It begins when you start to use the tab. To \
                          see everything, load the page again with go_to and reload."
                    .to_owned()
            }
            (0, Some(_)) => format!("None of the {count} lines has this text."),
            _ if from > total => format!("There are only {total} lines."),
            _ if last < total => format!(
                "Lines {from} to {last} of {total}. Go on with from_line {}, or use find.",
                last + 1
            ),
            _ => format!("Lines {from} to {last} of {total}."),
        })?;
        if forgotten > 0 && get != Part::Console {
            self.note(format!("The page loaded {forgotten} more before these."))?;
        }
        self.describe(Some(&text))
    }
}

/// The lines of the console from this number on.
fn lines_since(console: &Console, number: usize) -> Vec<String> {
    let word = |Line { level, text }: &Line| one_line(&format!("{level}: {text}"));
    console.since(number).map(word).collect()
}

/// The addresses that the page wanted to reach since then, but didn't use before.
fn escapes(log: &Log, since: Instant) -> Vec<String> {
    let is_new = |file: &&File| file.blocked == Some(Unwanted::Escape) && file.since >= since;
    let mut found: Vec<String> = Vec::new();
    for file in log.files.iter().filter(is_new) {
        let address = shown(&file.address);
        if !found.contains(&address) && found.len() < MOST_ESCAPES {
            found.push(address);
        }
    }
    found
}

fn describe_file(file: &File) -> String {
    let kind = match file.kind {
        RequestKind::Page => "page",
        RequestKind::Frame => "frame",
        RequestKind::Script => "script",
        RequestKind::Style => "style",
        RequestKind::Image => "image",
        RequestKind::Font => "font",
        RequestKind::Media => "media",
        RequestKind::Object => "object",
        RequestKind::Data => "data",
        RequestKind::Other => "other",
    };
    let what = match (&file.blocked, &file.answer) {
        (Some(why), _) => format!("blocked ({})", shield::name(*why).to_lowercase()),
        (None, None) => format!("no answer for {}", time(file.since.elapsed())),
        (None, Some(answer)) => match answer.status {
            Some(status) => format!("{status}, {}, {}", size(answer.size), time(answer.took)),
            None => {
                let why = answer.failure.as_ref().map(|why| format!(" ({why})"));
                format!("failed after {}{}", time(answer.took), why.unwrap_or_default())
            }
        },
    };
    let from = file.answer.as_ref().and_then(|answer| answer.from.as_ref());
    let from = from.map(|from| format!(" from {}", shown(from))).unwrap_or_default();
    let method = if file.method == "GET" { String::new() } else { format!("{} ", file.method) };
    one_line(&format!("{kind}: {what}: {method}{}{from}", shown(&file.address)))
}

fn time(time: Duration) -> String {
    match time.as_millis() {
        short @ ..1000 => format!("{short} ms"),
        _ => format!("{:.1} s", time.as_secs_f32()),
    }
}

fn size(bytes: usize) -> String {
    match bytes {
        ..1000 => format!("{bytes} bytes"),
        1000..1_000_000 => format!("{} kB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// A text as one line of a log.
fn one_line(text: &str) -> String {
    let line = visible(text).split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MOST_LINE) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line,
    }
}

/// The last lines that fit into this many letters, but at least one, and how many are left out.
fn newest(lines: &[String], most: usize) -> (&[String], usize) {
    let mut letters = 0;
    let fits = |line: &&String| {
        letters += line.chars().count() + 1;
        letters <= most
    };
    let count = lines.iter().rev().take_while(fits).count().max(1).min(lines.len());
    let left = lines.len() - count;
    (&lines[left..], left)
}

const NO_SCRIPTS: &str = "The person doesn't let agents run scripts. Use the other tools, or ask them \
                          to change that in the settings of Hedgewren, under Agent.";
const UNANSWERED: &str = "Hedgewren showed your script to the person and asked whether it may run on \
                          this website. They haven't answered yet. Ask them to press Allow at the \
                          bottom of the window of Hedgewren and to tell you when they did. Then try \
                          again. In a clean page (open_page with clean), a script needs no answer.";
const RELOADED: &str = "The script didn't end, and nothing could stop it. So Hedgewren loaded the page \
                        again, and what was changed there is gone. Don't run the same script again.";
const STUCK: &str =
    "The script doesn't end, and the page can't go on. Use open_page to load it again.";
const NOT_REACHED: &str = "After a script, a page can only reach websites that it already used, so \
                           what is under \"Not reached\" didn't load and got nothing. Use open_page \
                           for another website.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_console_shows_its_end() {
        let lines: Vec<_> = (0..10).map(|number| format!("line {number}")).collect();
        assert_eq!(newest(&lines, 14), (&lines[8..], 8));
        assert_eq!(newest(&lines, 1000), (&lines[..], 0));
        assert_eq!(newest(&lines, 0), (&lines[9..], 9));
        assert_eq!(newest(&[], 10), (&[][..], 0));
    }

    #[test]
    fn a_line_of_a_log_stays_one_line() {
        assert_eq!(one_line("log: a\n  b\u{200b}\tc"), "log: a b c");
        assert_eq!(one_line(&"ä".repeat(2 * MOST_LINE)).chars().count(), MOST_LINE + 3);
    }

    #[test]
    fn sizes_and_times_are_short() {
        assert_eq!([size(999), size(1001), size(2_500_000)], ["999 bytes", "2 kB", "2.5 MB"]);
        assert_eq!(time(Duration::from_millis(40)), "40 ms");
        assert_eq!(time(Duration::from_millis(1540)), "1.5 s");
    }
}
