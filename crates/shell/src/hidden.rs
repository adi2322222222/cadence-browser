//! The hidden window: this program once more, connected only through the Tor network.
//!
//! It is a process of its own, so nothing of the other windows is in it: no sign-ins, no bookmarks, no
//! open connections and no agent. That also makes "start afresh" simple, because a new process knows
//! nothing. The engine there refuses every connection that doesn't go through the relay (see
//! `hedgewren_core::Route::is_hidden`).

use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::{env, error};

use egui::{RichText, Ui, vec2};
use hedgewren_core::{Proxy, ProxyKind, RelayNews, Route, Url, parse_address};
use hedgewren_engine::EventLoopWaker;

use crate::chrome::Action;
use crate::look::{self, ink};
use crate::memory::Memory;
use crate::parts::note;
use crate::relay::Relay;
use crate::{dots, mode, window};

/// With this argument, the program opens a hidden window. An address can follow.
pub const FLAG: &str = "--hidden";
/// What the window is called.
pub const NAME: &str = "Hidden window";
pub const HELP: &str = "Opens a window that connects through the Tor network";
/// This in place of the address says that it comes through a pipe. Other programs can read the
/// arguments of this one.
const FROM_PIPE: &str = "-";
/// Websites can ask for the time zone. In a hidden window, it is the same for everyone.
const TIME_ZONE: (&str, &str) = ("TZ", "UTC");

const WORDS: &str = "Websites see the address of a relay instead of yours, and addresses that end in \
                     .onion open here. That doesn't make you anonymous: websites can still \
                     recognise this browser, because few people use it. If your safety depends on \
                     not being recognised, use Tor Browser. Hedgewren isn't made or endorsed by the \
                     Tor Project.";

/// Opens a hidden window, with the start page if there is no address.
pub fn open(address: Option<&Url>) -> io::Result<()> {
    let mut window = Command::new(env::current_exe()?)
        .args([FLAG, FROM_PIPE])
        .env(TIME_ZONE.0, TIME_ZONE.1)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut pipe = window.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    writeln!(pipe, "{}", address.map_or("", Url::as_str))
}

/// What the program does with [`FLAG`]. `folder` is a temporary one.
pub fn run(args: &[String], folder: &Path) -> Result<ExitCode, Box<dyn error::Error>> {
    let search = hedgewren_core::Search::default();
    let is_ready = env::var(TIME_ZONE.0).is_ok_and(|zone| zone == TIME_ZONE.1);
    let address = match args {
        [] => None,
        [from] if from == FROM_PIPE && is_ready => {
            let mut address = String::new();
            io::stdin().read_line(&mut address)?;
            hedgewren_engine::hide();
            let url = Url::parse(address.trim()).ok();
            window::run(url, Memory::hidden(folder.join("memory")), folder)?;
            return Ok(ExitCode::SUCCESS);
        }
        [address] => Some(parse_address(address, search)?),
        _ => return Err(format!("{FLAG} takes at most one address.").into()),
    };
    open(address.as_ref())?;
    Ok(ExitCode::SUCCESS)
}

/// The connection of this window.
pub struct Hidden {
    relay: Option<Relay>,
    state: State,
    waker: Box<dyn EventLoopWaker>,
    /// What someone wanted to open before there was a connection.
    pub next: Option<Url>,
}

enum State {
    /// The relay gets to know the network.
    Joining {
        percent: u8,
        problem: Option<String>,
    },
    Open {
        port: u16,
    },
    Ended(String),
}

impl Hidden {
    /// The number that the system gave the relay, if it runs.
    pub fn relay(&self) -> Option<u32> {
        self.relay.as_ref().map(Relay::process)
    }

    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        let state = State::Ended(String::new());
        let mut hidden = Self { relay: None, state, waker, next: None };
        hidden.join();
        hidden
    }

    /// Starts the relay, or starts it again.
    pub fn join(&mut self) {
        // The last one has to go first, because only one can write to the folder.
        self.relay = None;
        let waker = self.waker.clone_box();
        let folder = mode::folder().join(mode::RELAY);
        self.state = match Relay::start(&folder, move || waker.wake()) {
            Ok(relay) => {
                self.relay = Some(relay);
                State::Joining { percent: 0, problem: None }
            }
            Err(error) => State::Ended(error.to_string()),
        };
    }

    /// Takes in what the relay says. Returns whether something changed.
    pub fn work(&mut self) -> bool {
        let news: Vec<_> = self.relay.iter().flat_map(Relay::take_news).collect();
        let has_news = !news.is_empty();
        for news in news {
            self.state = match news {
                RelayNews::Progress { percent, problem } => State::Joining { percent, problem },
                RelayNews::Open { port } => State::Open { port },
                RelayNews::Ended { why } => State::Ended(why),
            };
        }
        has_news
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open { .. })
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.state, State::Ended(_))
    }

    /// The only way out of this window. There is none without the relay.
    pub fn route(&self) -> Route {
        let proxy = match (&self.state, &self.relay) {
            (State::Open { port }, Some(relay)) => Some(Proxy {
                kind: ProxyKind::Socks5,
                host: "127.0.0.1".to_owned(),
                port: *port,
                user: String::new(),
                password: relay.password().to_owned(),
            }),
            _ => None,
        };
        Route { is_hidden: true, proxy, ..Route::default() }
    }

    /// Says on the start page how far it is, and what this window is.
    pub fn show(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let (title, count) = match &self.state {
            State::Joining { percent, .. } => {
                (format!("Connecting to the Tor network: {percent}%"), *percent)
            }
            State::Open { .. } => ("Connected through the Tor network".to_owned(), 100),
            State::Ended(_) => ("Not connected".to_owned(), 0),
        };
        note(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(look::heading(title));
                if !self.has_ended() {
                    let size = vec2(ui.available_width(), 6.0);
                    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    dots::bar(ui.painter(), area, count.into(), 100, ink());
                }
                let small = |text: &str| RichText::new(text).font(look::small()).color(ink());
                match &self.state {
                    State::Joining { problem: Some(problem), .. } => {
                        ui.label(small(problem));
                    }
                    State::Ended(why) => {
                        ui.label(small(why));
                        if ui.button("Try again").clicked() {
                            actions.push(Action::JoinAgain);
                        }
                    }
                    _ => {}
                }
                if let Some(next) = &self.next {
                    let name = next.host_str().unwrap_or(next.as_str());
                    ui.label(small(&format!("{name} opens as soon as there is a connection.")));
                }
                ui.label(small(WORDS))
            })
            .inner
        });
    }
}
