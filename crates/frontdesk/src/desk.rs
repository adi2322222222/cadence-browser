//! What the process of the front desk does. It has one thread for everyone who comes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::convert::Infallible;
use std::rc::Rc;
use std::time::Duration;

use bytes::Bytes;
use form_urlencoded::parse;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::header::{
    ALLOW, AUTHORIZATION, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HOST, HeaderMap,
    HeaderName, HeaderValue, LOCATION, ORIGIN, REFERRER_POLICY, WWW_AUTHENTICATE,
    X_CONTENT_TYPE_OPTIONS,
};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioTimer;
use ipc_channel::ipc::{self, IpcSender};
use serde_json::{Value, json};
use tokio::runtime;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{LocalSet, spawn_local};
use tokio::time::timeout;

use crate::address::Address;
use crate::keys::{ACCESS, Keys, Paired, Refused, Said, Tokens};
use crate::mcp::{self, Headers, Message, Reply};
use crate::message::{FromDesk, Hello, Program, ToDesk, Visitor};
use crate::stream::Stream;
use crate::{now, sign_in};

/// With this argument, the program is the front desk. The token for the way to the browser follows.
pub(crate) const FLAG: &str = "--front-desk";

/// How long someone may take to say what they want.
const HEADERS: Duration = Duration::from_secs(10);
const BODY: Duration = Duration::from_secs(20);
/// How large a message of a program can be, and how large everything else that someone sends.
const MOST_MESSAGE: usize = 1 << 20;
const MOST_FORM: usize = 16 << 10;
/// How long the person gets to press Allow.
const DECIDING: Duration = Duration::from_secs(120);
/// How long the browser gets for an answer. Claude waits a little longer than this.
const ANSWERING: Duration = Duration::from_secs(230);
/// How many answers a program can wait for at once.
const MOST_WAITING: usize = 32;
/// How often to note that a program was here, in seconds.
const NOTING: u64 = 10 * 60;

/// The websites that may talk to the front desk from a browser. None does so far.
const ORIGINS: [&str; 2] = ["https://claude.ai", "https://claude.com"];

type Answer = Response<Full<Bytes>>;

/// The token for [`work`], if this process is the front desk.
pub fn token(mut arguments: impl Iterator<Item = String>) -> Option<String> {
    arguments.find(|argument| argument == FLAG)?;
    arguments.next()
}

/// Works until the browser doesn't need this process any more.
pub fn work(token: String) {
    let browser = IpcSender::<Hello>::connect(token).expect("the browser waits for this process");
    let (to_desk, orders) = ipc::channel().expect("there can be another channel");
    let (tell, from_desk) = ipc::channel().expect("there can be another channel");
    browser.send(Hello { to_desk, from_desk }).expect("the browser listens");
    let Ok(ToDesk::Start { host, paired }) = orders.recv() else { return };
    let Ok(address) = Address::read(&host) else { return };

    let (sender, arrived) = mpsc::unbounded_channel();
    std::thread::spawn(
        move || while orders.recv().is_ok_and(|order| sender.send(order).is_ok()) {},
    );
    let desk = Rc::new(Desk {
        address,
        noted: RefCell::new(paired.clone()),
        keys: RefCell::new(Keys::new(paired)),
        browser: tell,
        waiting: RefCell::default(),
        number: Cell::new(0),
        decision: RefCell::default(),
    });
    // It only needs the clock. There is no network here anyway.
    let runtime = runtime::Builder::new_current_thread().enable_time().build();
    let runtime = runtime.expect("there is room for one more thread");
    LocalSet::new().block_on(&runtime, desk.serve(arrived));
}

struct Desk {
    address: Address,
    keys: RefCell<Keys>,
    /// What the browser knows of the keys.
    noted: RefCell<Vec<Paired>>,
    browser: IpcSender<FromDesk>,
    /// Who waits for which answer of the browser.
    waiting: RefCell<HashMap<u64, Waiting>>,
    /// The number of the last request.
    number: Cell<u64>,
    /// Who waits for the person to press Allow.
    decision: RefCell<Option<oneshot::Sender<bool>>>,
}

struct Waiting {
    program: Program,
    /// The number that the program gave the request.
    id: Value,
    answer: oneshot::Sender<Value>,
}

/// Takes a request back if nobody waits for the answer any more, for example because the program hung
/// up. In the newest version of the protocol, that is how it says so.
struct Turn<'a> {
    desk: &'a Desk,
    number: u64,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.desk.cancel(self.number);
    }
}

/// Takes the question back that the window shows.
struct Question<'a>(&'a Desk);

impl Drop for Question<'_> {
    fn drop(&mut self) {
        if self.0.decision.take().is_some() {
            self.0.tell(FromDesk::AsksNoMore);
        }
    }
}

impl Desk {
    async fn serve(self: Rc<Self>, mut orders: mpsc::UnboundedReceiver<ToDesk>) {
        let mut visitors: HashMap<Visitor, mpsc::UnboundedSender<Vec<u8>>> = HashMap::new();
        while let Some(order) = orders.recv().await {
            match order {
                ToDesk::Start { .. } => {}
                ToDesk::Comes(visitor) => {
                    let (sender, arrives) = mpsc::unbounded_channel();
                    visitors.insert(visitor, sender);
                    let stream = Stream::new(visitor, arrives, self.browser.clone());
                    spawn_local(self.clone().welcome(stream));
                }
                ToDesk::Bytes(visitor, bytes) => {
                    if let Some(sender) = visitors.get(&visitor) {
                        let _ = sender.send(bytes);
                    }
                }
                ToDesk::Left(visitor) => drop(visitors.remove(&visitor)),
                ToDesk::Invite(code) => self.keys.borrow_mut().invite(code.as_deref(), now()),
                ToDesk::Decided(allows) => {
                    if let Some(decision) = self.decision.take() {
                        let _ = decision.send(allows);
                    }
                }
                ToDesk::Remove(program) => {
                    self.keys.borrow_mut().remove(program);
                    self.note();
                }
                ToDesk::Line(program, line) => self.take_in(program, &line),
            }
        }
    }

    /// Speaks with one visitor until they hang up.
    async fn welcome(self: Rc<Self>, stream: Stream) {
        let answer = service_fn(|request| {
            let desk = self.clone();
            async move { Ok::<_, Infallible>(desk.answer(request).await) }
        });
        // Whatever goes wrong is their business.
        let _ = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(HEADERS)
            .max_buf_size(64 << 10)
            .serve_connection(stream, answer)
            .await;
    }

    async fn answer(&self, request: Request<Incoming>) -> Answer {
        let host = only(request.headers(), &HOST).unwrap_or_default();
        let authority = request.uri().authority();
        if !self.address.is_host(host)
            || authority.is_some_and(|other| !self.address.is_host(other.as_str()))
        {
            return plain(StatusCode::MISDIRECTED_REQUEST, "This isn't the address of this place.");
        }
        let method = request.method().clone();
        let is_read = method == Method::GET;
        match (request.uri().path(), method == Method::POST) {
            ("/mcp", true) => self.serve_program(request).await,
            ("/token", true) => self.give_keys(request).await,
            ("/revoke", true) => self.take_keys(request).await,
            ("/register", true) => match read(request, MOST_FORM).await {
                Ok(body) => match sign_in::register(&body) {
                    Ok(about) => object(StatusCode::CREATED, &about),
                    Err(why) => refuse(why),
                },
                Err(answer) => answer,
            },
            ("/authorize", true) => self.try_code(request).await,
            ("/authorize", _) if is_read => {
                let question = sign_in::Request::read(request.uri().query().unwrap_or_default());
                let wish = question.as_ref().and_then(|question| question.wish(&self.address));
                match question.zip(wish) {
                    None => page(StatusCode::BAD_REQUEST, sign_in::wrong_question()),
                    Some(_) if !self.keys.borrow().is_open(now()) => {
                        page(StatusCode::OK, sign_in::no_code())
                    }
                    Some((question, wish)) => {
                        page(StatusCode::OK, sign_in::ask_for_code(&question, &wish, None))
                    }
                }
            }
            (
                "/.well-known/oauth-protected-resource"
                | "/.well-known/oauth-protected-resource/mcp",
                _,
            ) if is_read => object(StatusCode::OK, &sign_in::about_resource(&self.address)),
            ("/.well-known/oauth-authorization-server", _) if is_read => {
                object(StatusCode::OK, &sign_in::about_keys(&self.address))
            }
            ("/", _) if is_read => page(StatusCode::OK, sign_in::nothing_here()),
            (path @ ("/mcp" | "/token" | "/revoke" | "/register" | "/authorize"), _) => {
                let mut answer = plain(StatusCode::METHOD_NOT_ALLOWED, "Not like this.");
                let allowed = if path == "/authorize" { "GET, POST" } else { "POST" };
                answer.headers_mut().insert(ALLOW, HeaderValue::from_static(allowed));
                answer
            }
            _ => plain(StatusCode::NOT_FOUND, "There is nothing here."),
        }
    }

    /// Someone typed a code. If it is the right one, the person has to press Allow in the window.
    async fn try_code(&self, request: Request<Incoming>) -> Answer {
        let body = match read(request, MOST_FORM).await {
            Ok(body) => body,
            Err(answer) => return answer,
        };
        let question = sign_in::Request::read(&String::from_utf8_lossy(&body));
        let wish = question.as_ref().and_then(|question| question.wish(&self.address));
        let Some((question, wish)) = question.zip(wish) else {
            return page(StatusCode::BAD_REQUEST, sign_in::wrong_question());
        };
        let was_open = self.keys.borrow().is_open(now());
        let code = question.code.as_deref().unwrap_or_default();
        let said = self.keys.borrow_mut().try_code(code, now());
        match said {
            Said::Right => {}
            Said::Wrong => {
                let page_again = sign_in::ask_for_code(&question, &wish, Some(said));
                return page(StatusCode::OK, page_again);
            }
            Said::Closed => {
                if was_open {
                    self.tell(FromDesk::CodeIsOver);
                }
                return page(StatusCode::OK, sign_in::no_code());
            }
        }
        let (sender, decision) = oneshot::channel();
        self.decision.replace(Some(sender));
        self.tell(FromDesk::Asks(wish.name.to_owned()));
        let _question = Question(self);
        let allows = matches!(timeout(DECIDING, decision).await, Ok(Ok(true)));
        let place = if allows {
            let grant = self.keys.borrow_mut().grant(wish.clone(), now());
            question.way_back(&wish, "code", &grant, &self.address)
        } else {
            question.way_back(&wish, "error", "access_denied", &self.address)
        };
        let mut answer = page(StatusCode::SEE_OTHER, String::new());
        let place = HeaderValue::try_from(place).expect("everything in it is encoded");
        answer.headers_mut().insert(LOCATION, place);
        answer
    }

    /// Gives a program its first keys, or new ones.
    async fn give_keys(&self, request: Request<Incoming>) -> Answer {
        let form = match read_form(request).await {
            Ok(form) => form,
            Err(answer) => return answer,
        };
        let get = |name| form.get(name).map_or("", String::as_str);
        if form.get("resource").is_some_and(|resource| !sign_in::is_ours(resource, &self.address)) {
            return refuse("invalid_target");
        }
        let client = get("client_id");
        let result = {
            let mut keys = self.keys.borrow_mut();
            match get("grant_type") {
                "authorization_code" => {
                    let (redirect, verifier) = (get("redirect_uri"), get("code_verifier"));
                    keys.exchange(get("code"), verifier, redirect, client, now())
                }
                "refresh_token" => keys.renew(get("refresh_token"), client, now()),
                _ => return refuse("unsupported_grant_type"),
            }
        };
        // The browser has to write down the new fingerprint before the program has the key.
        self.note();
        match result {
            Ok(Tokens { access, renewal }) => {
                let keys = json!({
                    "access_token": access,
                    "token_type": "Bearer",
                    "expires_in": ACCESS,
                    "refresh_token": renewal,
                });
                object(StatusCode::OK, &keys)
            }
            Err(Refused::Grant) => refuse("invalid_grant"),
            Err(Refused::Question) => refuse("invalid_request"),
        }
    }

    /// A program gives its keys up.
    async fn take_keys(&self, request: Request<Incoming>) -> Answer {
        match read_form(request).await {
            Ok(form) => {
                if let Some(key) = form.get("token") {
                    self.keys.borrow_mut().revoke(key);
                    self.note();
                }
                // Nobody learns here whether that was a key.
                plain(StatusCode::OK, "")
            }
            Err(answer) => answer,
        }
    }

    /// Passes the message of a program on to the browser.
    async fn serve_program(&self, request: Request<Incoming>) -> Answer {
        let headers = request.headers();
        if headers.contains_key(ORIGIN) {
            let origin = only(headers, &ORIGIN).unwrap_or_default();
            if !ORIGINS.contains(&origin) && origin != self.address.start() {
                return plain(StatusCode::FORBIDDEN, "Websites can't use this place.");
            }
        }
        let key = only(headers, &AUTHORIZATION).and_then(|value| {
            let (kind, key) = value.split_once(' ')?;
            kind.eq_ignore_ascii_case("bearer").then_some(key.trim())
        });
        let program = key.and_then(|key| self.keys.borrow_mut().whose(key, now()));
        let Some(program) = program else {
            let about =
                format!("{}/.well-known/oauth-protected-resource/mcp", self.address.start());
            let error = if key.is_some() { ", error=\"invalid_token\"" } else { "" };
            let how = format!("Bearer resource_metadata=\"{about}\"{error}");
            let mut answer = plain(StatusCode::UNAUTHORIZED, "Sign in first.");
            let how = HeaderValue::try_from(how).expect("an address has only such letters");
            answer.headers_mut().insert(WWW_AUTHENTICATE, how);
            return answer;
        };
        self.note_visit();
        let kind = only(headers, &CONTENT_TYPE).and_then(|kind| kind.split(';').next());
        if !kind.is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json")) {
            return plain(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Send JSON.");
        }
        let names = ["mcp-protocol-version", "mcp-method", "mcp-name"].map(HeaderName::from_static);
        // One that is there twice counts as wrong.
        if names.iter().any(|name| headers.get_all(name).iter().count() > 1) {
            return plain(StatusCode::BAD_REQUEST, "A header is there twice.");
        }
        let [version, method, name] =
            names.map(|name| headers.contains_key(&name).then(|| text(headers, &name)));
        let body = match read(request, MOST_MESSAGE).await {
            Ok(body) => body,
            Err(answer) => return answer,
        };
        let headers = Headers {
            version: version.as_deref(),
            method: method.as_deref(),
            name: name.as_deref(),
        };
        match Message::read(&headers, &body) {
            Ok(Message::Request(request)) => reply(self.ask(program, request).await),
            Ok(Message::Cancels(id)) => {
                // Two conversations can use the same number, and then nobody knows which one this is.
                let is_it = |waiting: &Waiting| waiting.program == program && waiting.id == id;
                let numbers: Vec<_> = {
                    let waiting = self.waiting.borrow();
                    let its = waiting.iter().filter(|(_, waiting)| is_it(waiting));
                    its.map(|(number, _)| *number).collect()
                };
                if let [number] = numbers[..] {
                    self.cancel(number);
                }
                plain(StatusCode::ACCEPTED, "")
            }
            Ok(Message::Nothing) => plain(StatusCode::ACCEPTED, ""),
            Err(wrong) => reply(wrong),
        }
    }

    /// Asks the browser and waits for its answer.
    async fn ask(&self, program: Program, request: mcp::Request) -> Reply {
        let id = request.id.clone();
        let number = self.number.get() + 1;
        self.number.set(number);
        let (line, asked) = request.line(number);
        let count = self.waiting.borrow().values().filter(|other| other.program == program).count();
        if count >= MOST_WAITING {
            return asked.fails("Too much at once. Wait for the other answers first.");
        }
        let (sender, answer) = oneshot::channel();
        self.waiting.borrow_mut().insert(number, Waiting { program, id, answer: sender });
        let _turn = Turn { desk: self, number };
        self.tell(FromDesk::Line(program, line));
        match timeout(ANSWERING, answer).await {
            Ok(Ok(answer)) => asked.reply(answer),
            Ok(Err(_)) => asked.fails("This was cancelled."),
            Err(_) => asked.fails("Hedgewren took too long."),
        }
    }

    /// A line of the browser. Only the program that it is for can have asked.
    fn take_in(&self, program: Program, line: &str) {
        let Some((number, answer)) = mcp::answer(line) else { return };
        let mut waiting = self.waiting.borrow_mut();
        if waiting.get(&number).is_some_and(|waiting| waiting.program == program)
            && let Some(waiting) = waiting.remove(&number)
        {
            let _ = waiting.answer.send(answer);
        }
    }

    /// Nobody waits for the answer to this any more.
    fn cancel(&self, number: u64) {
        let waiting = self.waiting.borrow_mut().remove(&number);
        if let Some(waiting) = waiting {
            self.tell(FromDesk::Line(waiting.program, mcp::cancel(number)));
        }
    }

    /// Tells the browser who is paired, if that changed.
    fn note(&self) {
        let keys = self.keys.borrow();
        if *self.noted.borrow() != keys.paired() {
            self.noted.replace(keys.paired().to_vec());
            self.tell(FromDesk::Paired(keys.paired().to_vec()));
        }
    }

    /// The same after a visit, but not for each one.
    fn note_visit(&self) {
        let is_old = {
            let (keys, noted) = (self.keys.borrow(), self.noted.borrow());
            let last = |all: &[Paired]| all.iter().map(|one| one.last).max().unwrap_or_default();
            keys.paired().len() != noted.len() || last(keys.paired()) >= last(&noted) + NOTING
        };
        if is_old {
            self.note();
        }
    }

    fn tell(&self, message: FromDesk) {
        // Without a browser, this process ends.
        let _ = self.browser.send(message);
    }
}

/// The value of a header, if it is there once.
fn only<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() { None } else { value.to_str().ok() }
}

/// The value of a header, also if it has strange letters.
fn text(headers: &HeaderMap, name: &HeaderName) -> String {
    headers
        .get(name)
        .map_or_else(String::new, |value| String::from_utf8_lossy(value.as_bytes()).into_owned())
}

/// What someone sent, if it isn't too long and they don't take too long.
async fn read(request: Request<Incoming>, most: usize) -> Result<Bytes, Answer> {
    let body = Limited::new(request.into_body(), most).collect();
    match timeout(BODY, body).await {
        Ok(Ok(body)) => Ok(body.to_bytes()),
        Ok(Err(_)) => Err(plain(StatusCode::PAYLOAD_TOO_LARGE, "This is too long.")),
        Err(_) => Err(plain(StatusCode::REQUEST_TIMEOUT, "This took too long.")),
    }
}

/// A form in which nothing is there twice.
async fn read_form(request: Request<Incoming>) -> Result<HashMap<String, String>, Answer> {
    let body = read(request, MOST_FORM).await?;
    let mut form = HashMap::new();
    for (name, value) in parse(&body) {
        if form.insert(name.into_owned(), value.into_owned()).is_some() {
            return Err(refuse("invalid_request"));
        }
    }
    Ok(form)
}

fn build(status: StatusCode, kind: &'static str, body: impl Into<Bytes>) -> Answer {
    let mut answer = Response::new(Full::new(body.into()));
    *answer.status_mut() = status;
    let headers = answer.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    let policy = HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'");
    headers.insert(CONTENT_SECURITY_POLICY, policy);
    answer
}

fn plain(status: StatusCode, words: &'static str) -> Answer {
    build(status, "text/plain; charset=utf-8", words)
}

fn object(status: StatusCode, value: &Value) -> Answer {
    build(status, "application/json", value.to_string())
}

fn reply(reply: Reply) -> Answer {
    object(StatusCode::from_u16(reply.status).unwrap_or(StatusCode::OK), &reply.body)
}

/// Says no in the way of OAuth.
fn refuse(why: &str) -> Answer {
    object(StatusCode::BAD_REQUEST, &json!({ "error": why }))
}

fn page(status: StatusCode, page: String) -> Answer {
    let mut answer = build(status, "text/html; charset=utf-8", page);
    let policy = HeaderValue::from_static(&sign_in::POLICY);
    answer.headers_mut().insert(CONTENT_SECURITY_POLICY, policy);
    answer
}
