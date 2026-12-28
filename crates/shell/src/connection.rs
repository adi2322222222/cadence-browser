//! The page in the settings about the way to the internet: who finds websites, and whether everything
//! goes through a proxy.

use egui::Ui;
use hedgewren_core::{Names, Proxy, ProxyKind, Route, RouteError};
use zeroize::Zeroizing;

use crate::look;
use crate::memory::Memory;
use crate::mode::Mode;
use crate::parts::{field, forget_typing, option, secret, segments};

const SERVICE: &str = "Address of the service";
const PROXY: &str = "Address and port";
const USER: &str = "User name";
const PASSWORD: &str = "Password";

/// What someone types on this page.
#[derive(Default)]
pub struct Connection {
    /// Whether the fields have what is set already.
    is_filled: bool,
    /// Whether someone wants to type the address of a service.
    wants_own: bool,
    service: String,
    kind: Option<ProxyKind>,
    address: String,
    user: String,
    password: Zeroizing<String>,
    service_problem: Option<RouteError>,
    proxy_problem: Option<RouteError>,
}

impl Connection {
    pub fn show(&mut self, ui: &mut Ui, memory: &mut Memory) {
        let route = memory.contents().route.clone();
        if !self.is_filled {
            self.fill(&route);
        }
        self.names(ui, memory, &route);
        ui.add_space(8.0);
        self.proxy(ui, memory, &route);
    }

    fn fill(&mut self, route: &Route) {
        self.is_filled = true;
        if let Names::Other(address) = &route.names {
            self.service = address.to_string();
        }
        if let Some(proxy) = &route.proxy {
            self.kind = Some(proxy.kind);
            self.address = proxy.address();
            self.user.clone_from(&proxy.user);
            self.password = Zeroizing::new(proxy.password.clone());
        }
    }

    fn names(&mut self, ui: &mut Ui, memory: &mut Memory, route: &Route) {
        ui.label(look::heading("Who finds websites (DNS)"));
        ui.label(
            "Before a page opens, someone has to say where its name leads. They could write down \
             every website that you visit. The services below get the question encrypted, so \
             nobody on the way can read or change it. With one of them, websites that offer it also \
             hide their name from the network when a page opens.",
        );
        let is_own = self.wants_own || matches!(route.names, Names::Other(_));
        for names in Names::KNOWN {
            let meaning = match names {
                Names::Quad9 => {
                    "A foundation in Switzerland. It doesn't find websites that are known to do \
                     harm."
                }
                Names::Cloudflare => "A company in the USA. It is often the fastest one.",
                Names::AdGuard => {
                    "A company in Cyprus. It doesn't find ads and trackers either, which is a \
                     second net behind the shield."
                }
                _ => {
                    "Whoever your computer asks. That is mostly your internet provider, without \
                     encryption."
                }
            };
            if option(ui, !is_own && names == route.names, names.name(), meaning) {
                self.wants_own = false;
                self.service_problem = None;
                memory.set_route(Route { names, ..route.clone() });
            }
        }
        let meaning = "Any other service that speaks DNS over HTTPS.";
        if option(ui, is_own, "Your own", meaning) {
            self.wants_own = true;
        }
        if is_own {
            let enter = field(ui, SERVICE, &mut self.service, "https://dns.example/dns-query");
            if ui.button("Use this service").clicked() || enter {
                match Names::parse(&self.service) {
                    Ok(names) => {
                        self.service_problem = None;
                        self.wants_own = false;
                        memory.set_route(Route { names, ..route.clone() });
                    }
                    Err(problem) => self.service_problem = Some(problem),
                }
            }
            if let Some(problem) = self.service_problem {
                ui.label(problem.to_string());
            }
        }
        if route.proxy.is_some() {
            ui.label("While you use a proxy, the proxy finds all websites.");
        } else if route.names != Names::Computer {
            ui.label(
                "If the service doesn't answer, no page opens. Hedgewren never asks anyone else \
                 without telling you. Your provider can still see which addresses you connect to.",
            );
        }
    }

    fn proxy(&mut self, ui: &mut Ui, memory: &mut Memory, route: &Route) {
        ui.label(look::heading("Proxy"));
        ui.label(
            "A proxy is a computer between you and the internet. Websites see its address and not \
             yours, and your provider sees only the proxy. Whoever runs it sees which websites you \
             visit.",
        );
        let before = self.kind;
        let kinds =
            [(None, "None"), (Some(ProxyKind::Socks5), "SOCKS5"), (Some(ProxyKind::Http), "HTTP")];
        segments(ui, &mut self.kind, &kinds);
        let Some(kind) = self.kind else {
            if before.is_some() && route.proxy.is_some() {
                memory.set_route(Route { proxy: None, ..route.clone() });
            }
            self.proxy_problem = None;
            return;
        };
        let enter = [
            field(ui, PROXY, &mut self.address, "127.0.0.1:9050"),
            field(ui, USER, &mut self.user, "If it needs one"),
            secret(ui, PASSWORD, &mut self.password),
        ];
        if ui.button("Use this proxy").clicked() || enter.contains(&true) {
            match Proxy::parse(kind, &self.address) {
                Ok(proxy) => {
                    // The address can have them too, as in `me:secret@proxy.example:1080`.
                    if self.user.is_empty() && !proxy.user.is_empty() {
                        self.user.clone_from(&proxy.user);
                        self.password = Zeroizing::new(proxy.password.clone());
                    }
                    self.address = proxy.address();
                    let (user, password) = (self.user.clone(), self.password.to_string());
                    self.proxy_problem = None;
                    let proxy = Some(Proxy { user, password, ..proxy });
                    memory.set_route(Route { proxy, ..route.clone() });
                }
                Err(problem) => self.proxy_problem = Some(problem),
            }
        }
        if let Some(problem) = self.proxy_problem {
            ui.label(problem.to_string());
        }
        match &route.proxy {
            Some(proxy) if proxy.kind == kind => {
                ui.label(format!(
                    "Every page and file goes through {}, apart from your own network. If the \
                     proxy doesn't answer, no page opens. Hedgewren doesn't look for updates in \
                     the meantime, because that would go around it.",
                    proxy.address()
                ));
                if memory.mode() == Mode::CleanSlate && !proxy.password.is_empty() {
                    ui.label(
                        "You chose Clean slate, so Hedgewren forgets the password when it closes.",
                    );
                }
            }
            _ => {
                ui.label("This proxy isn't in use yet.");
            }
        }
    }

    /// Wipes what was typed.
    pub fn forget(&mut self, ui: &Ui) {
        [SERVICE, PROXY, USER, PASSWORD].iter().for_each(|name| forget_typing(ui, name));
        *self = Self::default();
    }
}
