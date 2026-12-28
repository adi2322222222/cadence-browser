//! The part of the settings about remote agents: turning them on and off, pairing a program, and who
//! is paired. It is on the page about agents.

use egui::{Button, Ui};
use hedgewren_frontdesk::{Address, CODE_LETTERS, MOST_PROGRAMS, Program};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};

use crate::agent_page::{explained, offer};
use crate::look::{self, ink};
use crate::parts::{check, deletes, field, segments};
use crate::remote::{Known, Remote, State, Wish};

/// What the page remembers while someone looks at it.
#[derive(Default)]
pub struct RemotePage {
    /// What is in the field for the address, once someone typed there.
    address: Option<String>,
    /// What is wrong with that.
    wrong: Option<String>,
    /// What someone copied last.
    copied: Option<&'static str>,
    /// The program for which the page asks whether to remove it.
    removes: Option<Program>,
}

impl RemotePage {
    /// Returns what the person wants to change.
    pub fn show(&mut self, ui: &mut Ui, remote: &Remote) -> Option<Wish> {
        let mut wish = None;
        let saved = remote.saved();
        ui.add_space(8.0);
        ui.label(look::heading("Remote agents"));
        ui.label(
            "Claude can also use Hedgewren from somewhere else, such as your phone, without the Claude \
             app on this computer. It only gets clean pages, where nobody is signed in: not your tabs, \
             not your files and not your home network. The card shows every step here, and its Stop \
             button turns remote agents off.",
        );
        ui.add_space(4.0);
        let Some(address) = saved.address() else {
            self.set_up(ui, remote, &mut wish);
            return wish;
        };

        let is_on = !matches!(remote.state, State::Off);
        let mut wants = is_on;
        check(ui, &mut wants, "Let paired programs in from afar");
        if wants != is_on {
            wish = Some(if wants { Wish::TurnOn } else { Wish::TurnOff });
        }
        let state = match &remote.state {
            State::Off => None,
            State::Starting => Some("Starting.".to_owned()),
            State::On(_) => Some(match remote.until() {
                Some(until) => format!("On until {}, while this window is open.", moment(until)),
                None => "On until you turn it off, while this window is open.".to_owned(),
            }),
            State::Failed(why) => Some(why.clone()),
        };
        if let Some(state) = state {
            ui.label(state);
        }
        if matches!(remote.state, State::Failed(_)) && ui.button("Try again").clicked() {
            wish = Some(Wish::TurnOn);
        }
        let (mut stays, mut is_awake) = (saved.stays, saved.is_awake);
        segments(ui, &mut stays, &[(false, "For 8 hours"), (true, "Until I turn it off")]);
        explained(
            ui,
            &mut is_awake,
            "Keep this computer awake meanwhile",
            "Nobody gets in while it sleeps. The screen can still turn off.",
        );
        if (stays, is_awake) != (saved.stays, saved.is_awake) {
            wish = Some(Wish::Choose { stays, is_awake });
        }

        if let State::On(_) = remote.state {
            self.pair(ui, remote, &address, &mut wish);
        }
        for known in remote.known() {
            self.program(ui, &known, &mut wish);
        }
        ui.add_space(4.0);
        ui.label(look::heading("The way to this computer"));
        self.way(ui, remote);
        self.address(ui, address.start(), &mut wish);
        if let Some(problem) = &remote.problem {
            ui.label(problem);
        }
        if wish.is_some() {
            ui.ctx().request_repaint();
        }
        wish
    }

    /// What there is to do before the first time.
    fn set_up(&mut self, ui: &mut Ui, remote: &Remote, wish: &mut Option<Wish>) {
        ui.label(
            "It needs a way from the internet to this computer. Tailscale makes one that is free and \
             can't read what goes through it. Install it from tailscale.com and sign in there first.",
        );
        self.way(ui, remote);
        self.address(ui, String::new(), wish);
    }

    /// The command that leads from the internet to the port of the front desk.
    fn way(&mut self, ui: &mut Ui, remote: &Remote) {
        const COMMAND: &str = "Paste the command into a terminal and press Enter. It says the address \
                               that leads here, which begins with https.";
        let copied = format!("Copied. {COMMAND}");
        let what = if self.copied == Some("command") { &copied } else { COMMAND };
        if offer(ui, "Tailscale", what, "Copy command") {
            ui.ctx().copy_text(format!("tailscale funnel --bg {}", remote.port()));
            self.copied = Some("command");
            ui.ctx().request_repaint();
        }
    }

    /// The field for the address.
    fn address(&mut self, ui: &mut Ui, known: String, wish: &mut Option<Wish>) {
        let text = self.address.get_or_insert_with(|| known.clone());
        let before = text.clone();
        let mut saves = field(ui, "Address", text, "https://my-pc.tail1234.ts.net");
        if *text != before {
            self.wrong = None;
        }
        if *text != known && !text.is_empty() {
            saves |= ui.button("Save address").clicked();
        }
        if saves && *text != known {
            match Address::read(text) {
                Ok(address) => {
                    *text = address.start();
                    *wish = Some(Wish::Address(address));
                    self.wrong = None;
                }
                Err(why) => self.wrong = Some(why.to_string()),
            }
        }
        if let Some(wrong) = &self.wrong {
            ui.label(wrong);
        }
    }

    /// Lets someone pair a program, and shows the code for that.
    fn pair(&mut self, ui: &mut Ui, remote: &Remote, address: &Address, wish: &mut Option<Wish>) {
        ui.add_space(4.0);
        let Some((code, until)) = remote.code() else {
            let is_full = remote.known().len() >= MOST_PROGRAMS;
            let what = if is_full {
                "There are as many as there can be. Remove one first."
            } else if remote.code_was_wrong {
                "Someone typed too many wrong codes, so the last one doesn't work any more. If that \
                 wasn't you, wait a while before you make a new one."
            } else {
                "Shows a code that works once, for five minutes."
            };
            if offer(ui, "Pair a program", what, "Show code") && !is_full {
                *wish = Some(Wish::Invite(true));
            }
            return;
        };
        // The code goes away by itself.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        ui.label(look::heading("Pair a program"));
        ui.label(
            "1. On claude.ai, open the settings, go to Connectors, and add a custom connector with this \
             address.",
        );
        let whole = address.whole();
        let what = if self.copied == Some("address") { "Copied." } else { "Paste it there." };
        if offer(ui, &whole, what, "Copy address") {
            ui.ctx().copy_text(whole);
            self.copied = Some("address");
        }
        ui.label(
            "2. Press Connect there, and type this code on the page that opens. Never tell it to anyone who \
             asks for it.",
        );
        let (first, second) = code.split_at(CODE_LETTERS / 2);
        ui.label(look::title(format!("{first} {second}"), 1.0).color(ink()));
        ui.label(format!("It works until {}.", moment(until)));
        ui.label("3. Press Allow here.");
        if ui.add(Button::new("Hide code")).clicked() {
            *wish = Some(Wish::Invite(false));
        }
    }

    /// A program that is paired.
    fn program(&mut self, ui: &mut Ui, known: &Known, wish: &mut Option<Wish>) {
        ui.add_space(4.0);
        let Known { id, name, last, sites } = known;
        let mut what = format!("Paired. Last here: {}.", moment(*last));
        if !sites.is_empty() {
            what += &format!(" It opened {}.", sites.join(", "));
        }
        if self.removes != Some(*id) {
            if offer(ui, name, &what, "Remove") {
                self.removes = Some(*id);
                ui.ctx().request_repaint();
            }
            return;
        }
        ui.label(look::heading(*name));
        let mut asks = true;
        let question = "It can't come back then, until you pair it again.";
        if deletes(ui, &mut asks, "Remove", question) {
            *wish = Some(Wish::Remove(*id));
        }
        if !asks {
            self.removes = None;
        }
    }
}

/// A time in words: "at 14:05", or with the day if that isn't today.
fn moment(seconds: u64) -> String {
    let time = Timestamp::from_second(i64::try_from(seconds).unwrap_or(i64::MAX));
    let time = time.unwrap_or(Timestamp::MAX).to_zoned_datetime(TimeZone::system());
    in_words(&time, &ZonedDateTime::now())
}

fn in_words(time: &ZonedDateTime, now: &ZonedDateTime) -> String {
    let clock = time.strftime("%H:%M");
    let day = time.date();
    if day == now.date() {
        clock.to_string()
    } else if now.date().checked_add(1.day()).ok() == Some(day) {
        format!("tomorrow at {clock}")
    } else {
        format!("{} at {clock}", time.strftime("%-d %B"))
    }
}
