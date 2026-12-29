//! What is new in each version, in words for the people who use it.
//!
//! The start page shows it once after an update, and the settings show it again. Nothing is loaded
//! for it, because every version carries its own.

use egui::{Sense, Ui, vec2};

use crate::dots::{self, Icon};
use crate::look::{self, faded, ink};

pub struct Version {
    number: &'static str,
    changes: &'static [Change],
}

struct Change {
    icon: Icon,
    what: &'static str,
    /// What someone can do with it, in one to three short sentences.
    how: &'static str,
    /// Whether to offer the choices for the look of the window.
    offers_look: bool,
}

/// The newest version comes first. A test fails if the version in `Cargo.toml` isn't here, so
/// nobody can forget to say what is new.
pub const VERSIONS: &[Version] = &[
    Version {
        number: "0.0.8",
        changes: &[
            Change {
                icon: dots::LOUDSPEAKER,
                what: "Films and sound play",
                how: "Nothing makes noise before you click in a page. A tab that does has a \
                      loudspeaker in the sidebar, and a click on it makes the tab silent.",
                offers_look: false,
            },
            Change {
                icon: dots::ROBOT,
                what: "Claude can use your tabs from anywhere",
                how: "Choose real tabs for agents from afar in the settings, under Agent. They are \
                      as big as yours and signed in as you, and you decide about each website.",
                offers_look: false,
            },
            Change {
                icon: dots::SCREEN,
                what: "More websites work",
                how: "Pages sit where other browsers put them, and signing in with \
                      Google or another website no longer gets stuck. Pages that load while you scroll don't stay empty.",
                offers_look: false,
            },
            Change {
                icon: dots::MOON,
                what: "Websites know when it is night",
                how: "If your window is dark, websites that have dark colours use them too. They \
                      change at the same moment.",
                offers_look: true,
            },
            Change {
                icon: dots::SEARCH,
                what: "Find any setting",
                how: "Type what you look for at the top of the settings, such as dark mode or \
                      cookies. Enter takes you there, and dots show you the place.",
                offers_look: false,
            },
            Change {
                icon: dots::CHIP,
                what: "See what takes your RAM",
                how: "F12 lists every tab with its RAM and CPU, the largest first. Click on one to see \
                      what it needs the RAM for, or to close it.",
                offers_look: false,
            },
            Change {
                icon: dots::DISSOLVE,
                what: "Every press answers",
                how: "A wave of dots goes over what you press, everywhere in the window. It is \
                      easy to see now, also for the small boxes in the settings.",
                offers_look: false,
            },
            Change {
                icon: dots::SIDEBAR,
                what: "A window without the sidebar",
                how: "Turn it off in the settings, under Look. F9 brings it back when you need it. \
                      If you keep it, its picture fills the top on the start page too.",
                offers_look: true,
            },
            Change {
                icon: dots::BRUSH,
                what: "Icons you can see",
                how: "The icons of websites have the right colour and shape now, also at night. The \
                      dim buttons of Hedgewren are easier to see too.",
                offers_look: false,
            },
            Change {
                icon: dots::SHIELD,
                what: "The shield is called Thornwall",
                how: "It has the same lists as uBlock Origin now. Click the shield next to the \
                      address, then \"Everything it blocked\", to see what never reached you.",
                offers_look: false,
            },
            Change {
                icon: dots::MASK,
                what: "Hidden windows, an experiment",
                how: "They connect through the Tor network, open .onion addresses and forget \
                      everything. Press Ctrl+Shift+N. They don't make you anonymous.",
                offers_look: false,
            },
            Change {
                icon: dots::KEY,
                what: "Try to break in",
                how: "Watch a hacked page attack your computer in 16 ways, first without the lock \
                      around pages and then behind it. It is in the settings, under Thornwall.",
                offers_look: false,
            },
            Change {
                icon: dots::HOURGLASS,
                what: "Tabs that sleep",
                how: "A tab that you haven't looked at for 5 minutes gives its memory back. Once you \
                      come back, its page is where it was. You can turn that off in the settings, \
                      under Look.",
                offers_look: false,
            },
            Change {
                icon: dots::SEARCH,
                what: "Search with Google",
                how: "Choose it in the settings, under Search. DuckDuckGo stays the one you start \
                      with, because Google can use your searches to show you ads.",
                offers_look: false,
            },
            Change {
                icon: dots::BOLT,
                what: "Strict loads pages faster",
                how: "It also removes cookie banners, social buttons and chats. Choose it in the \
                      shield or in the settings. If a page breaks, turn the shield off there.",
                offers_look: false,
            },
            Change {
                icon: dots::RELOAD,
                what: "Updates without the wait",
                how: "Hedgewren looks for a new version at every start and gets it ready while you \
                      browse. Press Update, and the new one opens a moment later.",
                offers_look: false,
            },
            Change {
                icon: dots::ARRIVE,
                what: "Block lists stay fresh",
                how: "New ads and trackers are stopped without a new version. Hedgewren gets the \
                      lists from GitHub every day. You can turn that off under Updates.",
                offers_look: false,
            },
            Change {
                icon: dots::FORWARD,
                what: "Links skip the counter",
                how: "Many links lead to a company first that notes who clicked. If the real address \
                      is inside, Hedgewren opens that one right away.",
                offers_look: false,
            },
            Change {
                icon: dots::HOURGLASS,
                what: "Websites you only pass forget you",
                how: "A website where you never click or type loses its cookies ten minutes after \
                      you leave, so trackers that only send you on don't know you the next day.",
                offers_look: false,
            },
            Change {
                icon: dots::GLOBE,
                what: "Choose who finds websites",
                how: "Under Connection, an encrypted service can do it in place of your internet \
                      provider: Quad9, Cloudflare, AdGuard or your own.",
                offers_look: false,
            },
            Change {
                icon: dots::KEY,
                what: "Go through a proxy",
                how: "SOCKS5 and HTTP proxies are under Connection too. If the proxy doesn't answer, \
                      nothing goes around it.",
                offers_look: false,
            },
            Change {
                icon: dots::ROBOT,
                what: "Agents answer sooner",
                how: "A click of your AI program takes a third of the time or less, and it can fill \
                      in a whole form in one go. The card still shows every step.",
                offers_look: false,
            },
            Change {
                icon: dots::SCREEN,
                what: "Use the pages of an agent yourself",
                how: "They are in the sidebar, below your tabs. Click one, or press Watch on the \
                      card. You see it live, and can click and type there, also while the agent works.",
                offers_look: false,
            },
            Change {
                icon: dots::FOLIO,
                what: "Clean pages for agents",
                how: "Your AI program can look things up in pages of its own, up to eight at once. \
                      Nobody is signed in there, your tab stays yours, and the card shows them.",
                offers_look: false,
            },
            Change {
                icon: dots::ROBOT,
                what: "Claude can come from your phone",
                how: "It gets clean pages on this computer, without your tabs or sign-ins. It is off \
                      until you turn on Remote agents in the settings, under Agent.",
                offers_look: false,
            },
            Change {
                icon: dots::BOLT,
                what: "Twenty pages at once",
                how: "Ask your AI program to compare many pages. It gets their text, links or \
                      tables within seconds, and none of them opens in front of you.",
                offers_look: false,
            },
            Change {
                icon: dots::ROWS,
                what: "Lists become tables",
                how: "Ask your AI program for all products of a shop or all search results. It \
                      goes through the pages and gets one file with a row for each.",
                offers_look: false,
            },
            Change {
                icon: dots::CODE,
                what: "Agents can run scripts",
                how: "In your tabs, you see each script first and decide for the website. Nothing \
                      from the page gets to a website that it didn't use before.",
                offers_look: false,
            },
            Change {
                icon: dots::FILM,
                what: "Pictures and films of pages",
                how: "Ask your AI program for a picture of a page from top to bottom, or for a \
                      short film of what moves. You get both as files too.",
                offers_look: false,
            },
            Change {
                icon: dots::ROBOT,
                what: "Connect Claude Code and Codex",
                how: "One press under Agent is enough now, and they get a short guide. There are \
                      also commands for a terminal, such as hedgewren do read example.com.",
                offers_look: false,
            },
        ],
    },
    Version {
        number: "0.0.7",
        changes: &[Change {
            icon: dots::NOTE,
            what: "Rusty the bluebird and Dot the blue tit",
            how: "They fly in when you open the start page, and look at what you type. Click on \
                  one, and it sings. Click again for a trick.",
            offers_look: true,
        }],
    },
    Version {
        number: "0.0.6",
        changes: &[Change {
            icon: dots::DISSOLVE,
            what: "The window answers in dots",
            how: "Buttons, menus, tabs and colours turn over dot by dot, beginning at your \
                  pointer. If you want everything to stand still, turn that off under Movement.",
            offers_look: true,
        }],
    },
    Version {
        number: "0.0.5",
        changes: &[
            Change {
                icon: dots::SAVE,
                what: "Files are easy to save",
                how: "Right-click a link or an image, or press Ctrl+S for the page. Ctrl+J shows \
                      all files, and you can choose where each one goes.",
                offers_look: false,
            },
            Change {
                icon: dots::COPY,
                what: "Copying works everywhere",
                how: "The copy buttons of websites work now. You can also copy an image with a \
                      right click, and every text field has a menu.",
                offers_look: false,
            },
            Change {
                icon: dots::SIDEBAR,
                what: "Tabs come back",
                how: "Ctrl+Shift+T opens the tab again that you closed last. The middle mouse \
                      button opens a link behind the page you read.",
                offers_look: false,
            },
            Change {
                icon: dots::SEARCH,
                what: "Pages you know, as you type",
                how: "The search bar suggests your own bookmarks and pages from your history. \
                      Nothing that you type leaves the computer for that.",
                offers_look: false,
            },
            Change {
                icon: dots::SCREEN,
                what: "The whole screen, and any size",
                how: "F11 gives the page the whole screen. Hold Ctrl and turn the mouse wheel to \
                      make it larger or smaller. Websites can also ask you for a file now.",
                offers_look: false,
            },
            Change {
                icon: dots::FULL_BOLT,
                what: "Faster on sites you come back to",
                how: "Heavy pages run about twice as fast from your second visit to a site. The \
                      lightning bolt next to the address turns that on or off at once.",
                offers_look: false,
            },
        ],
    },
    Version {
        number: "0.0.4",
        changes: &[
            Change {
                icon: dots::ROBOT,
                what: "Agents work in your window",
                how: "If you allow it, an AI agent uses the tab that you have open. Websites know \
                      it as you. A card shows each step and has a button that stops it.",
                offers_look: false,
            },
            Change {
                icon: dots::FOLIO,
                what: "Folios",
                how: "A folio keeps pages together, like a folder. Drag a tab onto New folio in \
                      the sidebar to make one.",
                offers_look: false,
            },
            Change {
                icon: dots::SIDEBAR,
                what: "Every space is a place",
                how: "Each one has a picture and colours of its own at the top of the sidebar. \
                      Below are the websites you opened last, now with their real icons.",
                offers_look: false,
            },
            Change {
                icon: dots::SEARCH,
                what: "A search bar where you want it",
                how: "It can stay above the page or move into the sidebar, which leaves more room \
                      for the page.",
                offers_look: true,
            },
        ],
    },
    Version {
        number: "0.0.3",
        changes: &[
            Change {
                icon: dots::HOURGLASS,
                what: "Three ways to remember",
                how: "Everyday keeps everything, Short memory forgets your history, and Clean \
                      slate deletes all you have at every start. Choose under Privacy in Settings.",
                offers_look: false,
            },
            Change {
                icon: dots::KEY,
                what: "You stay signed in",
                how: "Until now, you had to sign in to websites again after every start. Clean \
                      slate still works that way.",
                offers_look: false,
            },
            Change {
                icon: dots::CLOCK,
                what: "A history you can search",
                how: "Ctrl+H shows the pages that you visited. You can delete one of them, or the \
                      whole list.",
                offers_look: false,
            },
            Change {
                icon: dots::ROBOT,
                what: "Settings for AI agents",
                how: "Connect a program such as Claude with one click, and choose what its agents \
                      may do. It is all under Agent in Settings.",
                offers_look: false,
            },
        ],
    },
    Version {
        number: "0.0.2",
        changes: &[
            Change {
                icon: dots::SLIDERS,
                what: "Settings with a page for everything",
                how: "Look, search, protection, passphrase, updates, and a list of all keyboard \
                      shortcuts. Open them with Ctrl+comma.",
                offers_look: false,
            },
            Change {
                icon: dots::ARRIVE,
                what: "Updates you can follow",
                how: "The settings say when Hedgewren last looked for a new version. You can look \
                      right away, or update without waiting until you close the window.",
                offers_look: false,
            },
            Change {
                icon: dots::BRUSH,
                what: "One look, up to the edge",
                how: "On Windows 11, the title bar now takes the colours of your window. Hedgewren \
                      also has a new icon.",
                offers_look: true,
            },
            Change {
                icon: dots::WREN,
                what: "This note",
                how: "It opens once after an update. To read it again, go to Updates in the \
                      settings.",
                offers_look: false,
            },
        ],
    },
    Version {
        number: "0.0.1",
        changes: &[
            Change {
                icon: dots::BRUSH,
                what: "Make it yours",
                how: "Choose a picture, the colours, day or night, and a clock. The whole window \
                      follows the picture.",
                offers_look: false,
            },
            Change {
                icon: dots::SIDEBAR,
                what: "Tabs and bookmarks on the side",
                how: "Bookmarks are tiles at the top, and tabs are below them. The dots at the \
                      bottom are spaces, for example one for work. F9 hides it all.",
                offers_look: false,
            },
            Change {
                icon: dots::ROBOT,
                what: "AI agents can browse",
                how: "Programs such as Claude can open and read pages for you. They get a browser \
                      of their own and never see your cookies or bookmarks.",
                offers_look: false,
            },
        ],
    },
];

/// The number of the newest version that has something to say.
pub fn latest() -> &'static str {
    VERSIONS[0].number
}

/// The versions after the one whose news someone saw last. That is only the newest one if they
/// never saw any.
pub fn since(seen: &str) -> &'static [Version] {
    let place = VERSIONS.iter().position(|version| version.number == seen);
    &VERSIONS[..place.unwrap_or(1).max(1)]
}

/// Returns whether someone wants to choose the look of the window.
pub fn show(ui: &mut Ui, versions: &[Version]) -> bool {
    let mut wants_look = false;
    // What belongs together is closer together.
    ui.spacing_mut().item_spacing.y = 4.0;
    for version in versions {
        ui.colored_label(faded(), format!("Version {}", version.number));
        for change in version.changes {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                dots::draw(ui.painter(), rect.center(), ink(), change.icon);
                ui.label(look::heading(change.what));
            });
            ui.label(change.how);
            if change.offers_look {
                ui.add_space(4.0);
                wants_look |= ui.button("Customise").clicked();
            }
        }
        ui.add_space(24.0);
    }
    wants_look
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_version_says_what_is_new() {
        assert_eq!(latest(), env!("CARGO_PKG_VERSION"), "Add the version to `VERSIONS`.");
        for version in VERSIONS {
            assert!(!version.changes.is_empty());
            for Change { what, how, .. } in version.changes {
                assert!(what.len() <= 40 && how.len() <= 180, "This is too long to read: {what}");
            }
        }
    }

    #[test]
    fn people_see_what_they_missed() {
        assert_eq!(since(latest()).len(), 1);
        assert_eq!(since("").len(), 1);
        assert_eq!(since("a version that nobody knows").len(), 1);
        for (place, version) in VERSIONS.iter().enumerate().skip(1) {
            assert_eq!(since(version.number).len(), place);
        }
    }
}
