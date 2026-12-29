# Changes we carry on top of Servo

Every entry has to be re-applied and re-tested on each Servo release, so this list stays short. The [build plan](PLAN.md) allows ten before version 1.0. Number 11 was the first exception, numbers 12 to 14 are what the shield and the choice of a proxy can't do without, number 17 closes two holes, number 18 is for icons that nobody could see, number 19 makes computers look alike, numbers 20 to 24 are for what a website and the network could still do, number 25 lets dials on websites fill, number 26 makes downloads and uploads as fast as in other browsers, number 33 is for websites that looked wrong or got stuck, and numbers 34 to 38 let films and sound play. Delete an entry as soon as Servo ships the same fix.

The numbers are the ones in the plan. Servo doesn't accept AI-written code, so never send any of these upstream.

## 1. SpiderMonkey 153.9

- **Where:** `third_party/mozjs`, switched on by `[patch.crates-io]` in `Cargo.toml`.
- **Why:** Servo 0.9.0 insists on `mozjs` 0.28.0, which contains SpiderMonkey 153.8. Mozilla's security update of 8 December is in 153.9.
- **What changed:** this is the published source of `mozjs` 0.29.1 with its version number set to 0.28.0. The benchmarks, examples and tests are left out.
- **Delete it when:** the Servo release we use requires `mozjs` 0.29.1 or newer.

### How to move to a newer engine

This is also the routine for an emergency security fix.

1. Find the newest `mozjs` on [crates.io](https://crates.io/crates/mozjs/versions) and the SpiderMonkey version it contains (its `mozjs_sys` dependency).
2. Download it: `curl -L https://static.crates.io/crates/mozjs/mozjs-VERSION.crate | tar xz`.
3. Replace `third_party/mozjs/src` with its `src` folder, and put patch 16 back into `rust.rs`.
4. In `third_party/mozjs/Cargo.toml`, set `mozjs_sys` to the version from step 1. Copy any other dependency changes. Leave `version` as the one Servo requires.
5. Run `cargo update -p mozjs_sys`, then build and run the tests.

If Servo no longer compiles against the new source, the engine's interface changed. Keep the old `src` folder and change only the `mozjs_sys` version.

## 2. Cookies stay with their website

- **Where:** `third_party/servo-net`, a copy of the published `servo-net` 0.9.0. The rules are in our own crate, `crates/gate`. Changed places are marked "Hedgewren patch 2".
- **Why:** Servo sends every website its cookies wherever it is embedded, so an advertiser recognises you on every page it is part of. Servo also ignores `SameSite`, the rule that stops one website from acting as you on another.
- **What changed:** a website inside another one neither gets nor sets cookies, and gets no saved sign-in. All other requests follow the [cookie standard](https://www.ietf.org/archive/id/draft-ietf-httpbis-rfc6265bis-20.html). WebSockets no longer add cookies on their own.
- **Cookies that stay:** Servo would write them into a file that every program can read, so it gets no folder to write to. The network tells `crates/gate` when a cookie of a website changes, and can list them and put them back. The browser keeps them in its own encrypted files. This part is `lasting`, `put_back` and `forget` in `cookie_storage.rs`, and `Jar` in `resource_thread.rs`. The last one deletes the cookies of a single website, for those that [nobody used](../crates/shell/src/keeper.rs). `localStorage` needs no change in Servo, because the gate asks the storage the same way as a page does.
- **Names that promise something:** a cookie whose name starts with `__Host-`, `__Secure-`, `__Http-` or `__Host-Http-` has to keep what [that name says](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Set-Cookie#cookie_prefixes), or the browser refuses it. Servo didn't know the last two, and let a `__Host-` cookie with an empty path through. This part is in `cookie.rs`.
- **Signing out:** a script deletes a cookie by giving it a date in the past. Servo understood that date in only one of the forms that scripts write, so the cookie stayed. Now it reads dates as the cookie standard says (`dom/document/cookie_date.rs` in `third_party/servo-script`). A cookie of more than 4096 letters is refused.
- **Tests:** `crates/engine/tests/remember.rs` starts the browser again and looks at what a website finds, also in its first request. `crates/engine/tests/web_rules.rs` signs out with a script. The web platform tests in `cookies/prefix` check the names.
- **Delete it when:** Servo has third-party cookie blocking and `SameSite`. The part about cookies that stay can go once Servo lets the browser decide where to write them.

## 3. Stored data stays with the website in the tab

- **Where:** `third_party/servo-constellation`, a copy of the published `servo-constellation` 0.9.0, and `crates/gate`. Changed places are marked "Hedgewren patch 3".
- **Why:** a widget that is part of two websites found the same `localStorage` on both, and could also send messages from one to the other.
- **What changed:** every page process reaches the network and the storage only through a gate in the browser process, which notes the website in the tab on every request. Stored data, `BroadcastChannel` and storage events are separate for every website in the tab. A widget also gets a page process of its own for each. The gate refuses orders that a page has no reason to give, such as listing all cookies.
- **Off for now:** IndexedDB, the cache for service workers and `cookieStore`. Servo switches them off itself, and the gate leads them nowhere.
- **Delete it when:** Servo separates storage by the website in the tab. The gate has to stay for patch 8.

## 4. Files go to the person, and the browser hears what happens

- **Where:** `third_party/servo-net`, one call in `third_party/servo-constellation`, and `download.rs`, `news.rs`, `asker.rs`, `home.rs` and `rules.rs` in `crates/gate`. Changed places are marked "Hedgewren patch 4".
- **Why:** Servo has no downloads. It showed a file as text or as a broken page. It also gave us no way to know that a page failed to load, except by the title of its own error page, and that page has a button to go on in spite of a wrong certificate. When one address led to another, Servo asked the browser about the first one again, so a tracker behind a redirect wasn't blocked. It also doesn't say whether the person or a page wants to open something.
- **What changed:**
  - An answer that is a file goes to a temporary folder instead of the page. The page can't read it, stop it or learn what happens to it. It is deleted unless the person saves it.
  - The browser hears why a page in a tab didn't load: a wrong certificate, a site that leads in circles, or no answer.
  - Text that Servo can't show, such as `text/markdown`, is passed on as plain text.
  - A broken connection now counts as an error. Servo took the part that had arrived for the whole file. The part of a page that is here stays in the tab, as in other browsers, and if there is none, a message says that the site didn't answer.
  - If Servo refuses to follow a redirect, for example the 21st in a row, the page hears about it. It waited forever.
  - The browser hears the address that a redirect leads to, and who asked: the person, a page, or a website that wants something from the person's own computer or network. It blocks the last kind, and it lets only the person open the page of a tracker. If an address on the internet leads to the person's own network, its owner asked and not the person.
  - Servo asks the window about every request. The window also draws, so each part of a page waited until it had time: about 12 ms on a page that moves, on the Linux build computer without a graphics card. Now the window decides only about the page in the tab and about files that the person asks for. For all else, such as pictures, scripts and data, the network asks the same rules itself (`rules.rs`), and the window hears about it afterwards. A frame still waits, because Servo also asks the window whether it may go there. Before the window allows a page, it writes down which page the tab shows, because the rules need it. If anything is missing, the request ends.
  - A device at home can have a name on the internet, as many storage boxes do. If the rules allow a request to a name that the browser has not seen before, it looks up the name and asks again if it leads home. A name that ever led to the internet leads nowhere else until the browser restarts, because its owner could lead it to a device after the check. If nobody finds the name, the request ends there. After 50,000 names, every new one counts as being on the internet, so that no page can fill the memory with names.
  - Servo asks for `/favicon.ico` if a page names no icon. The browser cancels that for the empty page in place of a blocked one, because the site would learn from it that someone wanted to go there.
  - An icon can be an SVG. Servo waits for the drawing of one, but nothing tells it when it is done, so a website such as GitHub had no icon. `image_cache.rs` now draws a picture of that size at once.
  - The gate refuses a request in the name of a tab that the page process has no part in. Otherwise a hacked page could show a file or an error in another tab.
  - The browser knows how many requests of a tab have no whole answer yet, and when the last answer was complete. An agent waits for that before it looks at the page. Servo only tells when a request begins. The window isn't woken for this, because it matters only while an agent is at work.
  - What a rule of the web forbids stays forbidden, such as something that goes against the Content Security Policy of the page. Our rules came after that and forgot about it, so the request was sent and only the answer was thrown away. A script that someone smuggled into a page could send away what is on it. The web platform tests showed this (`crates/engine/tests/web_rules.rs`).
  - Servo reads ahead in a page and asks for its pictures, scripts and style sheets before the page has a policy, so these requests knew nothing of it. The gate notes the policy when a page arrives, and adds it to them (`crates/gate/src/early.rs`). A policy that the page brings in a `<meta>` still comes too late for these.
  - The browser says which tab opened a new one. Only that new tab may get a copy of the session storage of the old one, and only once. A hacked page could copy it from any tab of its website.
  - The rules can give a blocked request something empty to stand in for it, such as a script that does nothing. The network answers with that (`request_interceptor.rs`). Otherwise many pages wait for the script or show a wall.
  - The rules can give a page or a frame a further Content Security Policy, which forbids it something (`add_policy` in `rules.rs`). The policy of the website still counts, because a page keeps to all of them. Ours can't name anyone who gets a report when a page breaks it.
- **Files that someone asks for:** "Save link", "Save image" and a link with the `download` attribute need no patch. The browser sends the request itself, in the name of the tab, and remembers its number. The gate then turns the answer into a file, also if a tab could show it. This is `errand.rs` in `crates/gate`. A script that runs before the ones of the page, `crates/engine/src/helper.js`, tells the browser about links with that attribute.
- **Not there yet:** going on after a broken connection.
- **Tests:** `crates/gate`, `crates/core/src/files.rs`, the tests about files, failures, trackers and this computer in `crates/shell/tests/pages.rs`, `crates/engine/tests/icons.rs`, `crates/engine/tests/web_rules.rs`, and `crates/engine/tests/parts.rs`, in which the window does nothing while the parts of a page load, and `crates/engine/tests/policy.rs`.
- **Delete it when:** Servo tells its host about downloads, failed pages, redirects and who asked, and uses icons that are an SVG.

## 5. Page processes start in a container

- **Where:** `third_party/servo-constellation` (`sandboxing.rs`, `process_manager.rs` and `constellation.rs`), marked "Hedgewren patch 5". The container itself is `crates/sandbox/src/windows.rs`.
- **Why:** on Windows, Servo starts page processes with all the rights of the person.
- **What changed:** Servo asks our crate to start the process. If a page process ends before it has said hello, that tab fails and not the whole browser. If one doesn't end when it should, it is ended after five seconds.
- **Pages whose script never ends:** Servo asks a page to close and waits for its answer. A script such as `for (;;);` never lets the page answer, so its process stayed for as long as the browser was open, and kept a processor busy. Now the browser ends the process if every page in it had to close and didn't for five seconds. A process that still has an open page goes on, because that page would be gone too. What the page stored is safe, because that is in the browser process.
- **Shared workers:** they live for as long as their process, and in Servo the process waited for them and all tabs waited for the process. So closing a website with such a worker stopped every tab, for five seconds on Windows and forever on Linux. Now the browser ends the process as soon as its pages are gone.
- **Not there yet:** a page whose script never ends goes on if it isn't closed but left behind, so that one can go back to it.
- **Tests:** `a_closed_page_whose_script_never_ends_goes_away` in `crates/shell/tests/agent.rs`, `a_shared_worker_holds_nobody_up` in `crates/engine/tests/web_rules.rs`, and the ones in `crates/sandbox/tests`.
- **Delete it when:** Servo lets its host start page processes, and ends the ones that don't answer.

## 6. Safe pipes

- **Where:** `third_party/ipc-channel`, switched on by `[patch.crates-io]` in `Cargo.toml`. Changed places are marked "Hedgewren patch 6".
- **Why:** the browser and its page processes talk through `ipc-channel`. Version 0.23.2 has seven faults:
  - On Windows, every process opens the others with the right to copy handles. With that right, a hacked page can [take over the browser](https://learn.microsoft.com/en-us/windows/win32/procthread/process-security-and-access-rights).
  - On Windows it believes the size that a message gives for shared memory. A hacked page could give a bigger one, and the browser then read and wrote in its own memory behind it.
  - On Windows a page can keep a copy of a receiver that it sends to the browser. What it did with that copy looked like a finished read of the browser. Windows could then write into memory that the browser had already given back.
  - On Windows it ends the whole program with an error if it closes while a message has arrived that nobody has read yet. Servo's own tests [run into this too](https://github.com/servo/servo/issues/37187).
  - A process that sends a big message, such as a drawn page, waits forever if the other side closes without reading it. The browser then waits forever for that process.
  - A message can name a channel that isn't in it, or bring a list that nobody can read. Both ended the thread that reads the messages of all page processes, and with it the browser. The machine in `fuzz` found this.
  - On Linux, channels that come along with a message and aren't used in it stay open for ever, so a hacked page could use up all that the browser may have.
- **What changed:**
  - Only the browser copies handles now. `cloakroom.rs` explains how. It also closes handles in messages that nobody can read any more, and one page process can't leave more than 16,384 at a time.
  - `from_handle` asks Windows for the real size of shared memory, and `fetch_iocp_result` accepts only reports about its own reads.
  - An `if` in `issue_async_cancel` ends the crash.
  - A message that nobody can read is left out, and one that breaks the pipe ends only its own page process's connection.
  - `write_all` on Windows checks ten times a second whether the other side still listens. On Linux, `send` closes its own copy of the receiving end, and unused channels are closed.
  - The macOS part, benchmarks and tests are left out. Our own tests are in `crates/sandbox/tests` and `src/platform/windows/tests.rs`.
- **Delete it when:** those tests pass on Windows with the published version.

## 7. Fonts from inside the container

- **Where:** `font_identifier.rs` in `third_party/servo-fonts-traits`, `font.rs`, `lib.rs` and two files in `platform/windows` in `third_party/servo-fonts` (copies of the published 0.9.0), and `crates/typeface`. Changed places are marked "Hedgewren patch 7".
- **Why:** Servo's page processes ask Windows for a font by its name. In the container, Windows answers that there are no fonts, so pages had no text. Its font library is slow there too: up to 0.7 seconds for each new font on the build server.
- **What changed:**
  - The browser looks up the file of each font, and the page process opens that file itself. It can only read the shared fonts folder. Fonts that a person installed only for themselves are left out: the container can't read them, and websites could recognise the person by them.
  - Page processes measure fonts with `skrifa`, a library written in Rust that Servo already uses. `crates/typeface` follows the rules of Windows, so pages look the same.
  - The answer with a new font waits until the painter has it. Otherwise a picture of the page could overtake the font, and that ended the whole browser. It happened in about one of a hundred short sessions on a busy computer.
  - Servo looks for the right font again for every letter. It copied the font and its description each time, and took two locks to find the glyph and its width. Now a table in each font, about 10 KB large, answers for the common letters without a lock, and only the right font is copied. On the Linux build computer, a page with 3,000 pieces of text loads in 393 instead of 479 ms, with 20% less processor time. Other pages gain less.
- **A hacked page** can put another file name in its answer. The browser then opens a different font from the shared folder and nothing else.
- **Tests:** `crates/sandbox/tests/fonts.rs`, and `crates/typeface/tests/like_windows.rs`, which compares every font that comes with Windows. `letters_come_from_the_right_font` in `crates/shell/tests/pages.rs` is about the table.
- **Delete it when:** Servo looks up fonts in the browser process on Windows, and finds the font of a letter without copies and locks.

## 8. A page process speaks only for its own pages

- **Where:** `page_orders.rs` and small changes in `third_party/servo-constellation`, one call in `third_party/servo-net/fetch/methods.rs`, the numbers of pictures and fonts in `paint.rs` and `painter.rs` of `third_party/servo-paint`, and `crates/gate`. Changed places are marked "Hedgewren patch 8".
- **Why:** Servo believes a page process when it says which page and which website a message is about. A hacked page could ask for the cookies, the stored data and the pages of your bank, and could change what another tab shows. The sandbox doesn't help against that.
- **What changed:**
  - Every page process has a channel of its own, so the browser knows who is speaking. It ignores what a process says about a page that runs in another one, and doesn't tell it which websites are open in other tabs.
  - What a page tells the window can only be about its own tab. Only the website in the tab can change its title and icon and ask the person something with a message box, because the window shows these as if they came from it. In Servo, an advertisement could ask for your password in the name of your bank. [The web standard](https://html.spec.whatwg.org/multipage/#cannot-show-simple-dialogs) forbids that too.
  - A page can't turn its tab into a `data:` page, which has no address that would show whose it is. Other browsers don't allow it either. A frame can still have one.
  - A process can say only of itself that it crashed, and can change the size only of its own frames. It can scroll only pages in its own tab, and send messages only to tabs that it has something to do with.
  - A process can draw only its own pages. All tabs share one painter, so a hacked page could draw a false page over your bank's. The biggest part of a picture is passed on by a thread of its own, because that has to wait for the painter.
  - The gate knows which websites a process belongs to: those whose pages the browser opened in it. It gives cookies, stored data and saved history entries only to them.
  - When the browser runs a script in a page, for example to find text, only that page can answer. A made-up answer ended the browser.
  - A page can send messages to another page through a channel. Only the process that opened a channel can use it, and those that got one end of it in a message. Servo numbers the channels one after the other, so a hacked page, or a part of the same page from another website, could guess the numbers and hear what your bank's pages tell each other. One rare case doesn't work any more: if a page sends a channel on while a message with another channel waits in it, that other channel is lost.
  - A message that a page sends to one website doesn't reach the process of another one. In Servo, only the page that gets it finds out that it was meant for someone else.
  - A process can load a page only once and only if the browser has announced it, with exactly that address.
  - If the answer to a request leads to another website, the page moves to a process of that website before it learns anything about the answer. Servo loaded it in the process where the visit began. The page process can't ask the network to follow by itself either.
  - Service workers are off, so the browser refuses what a page says about them. Before, a hacked page could still start one.
  - A page can read the clipboard only in the five seconds after the person pastes, and change it only after a click or a key. Servo hands it over whenever a page process asks. This part is in `crates/engine/src/clipboard.rs` and changes nothing in Servo.
  - A request that one website sends to another one inside the same tab brings no cookies, whatever its `SameSite` rule says. The answer would arrive in the process that asked.
  - When a page process is gone, the browser takes back the pictures and fonts that the process gave to the painter. Servo leaves that to the process, and one that crashed never did it. The browser also didn't notice that it couldn't reach a crashed process any more, so its pages stayed in memory for as long as the browser was open.
  - The browser notes which process each picture and font in the painter belongs to, and only that process can change or delete it. All tabs share one store for them. Servo numbers them one after the other, so a hacked page could swap the logo of your bank. Their numbers are random now.
  - Every process has a thread of its own for what its pages draw with a `canvas`. In Servo, all tabs share one, with numbers that are easy to guess. A hacked page could read what your bank draws there, change it, and end the thread for all tabs with a wrong number.
  - Page processes can't reach the memory profiler any more. It told whoever asked the address of every open page. Each process gets one of its own in its gate, which only hears where the process can be asked. So the browser can ask a page what it uses memory for, and no page can ask anything. What a page says about itself counts only up to what the system measured. This part is in `crates/gate/src/running.rs`, and `crates/engine/tests/running.rs` tests it with real pages.
- **A hacked page can still** crash the browser, keep other pages from opening channels by taking their numbers first, send requests without cookies to any website, and read what its own website stored. An advertiser that has taken over its process can also read what is pasted in the tab it is in.
- **Tests:** `crates/engine/tests/hacked_page.rs` runs a false page process next to a tab with a bank. It fails if any of the guards is taken out: for messages about pages, for the network, for whose data it is, for which websites are open, for message channels, for drawing, and for what the window shows. Pictures and fonts have two guards, the random numbers and the owner, and it fails without both. `crates/engine/tests/frames.rs` checks message boxes of frames and `data:` pages with real websites, `crates/gate` has a test for each rule, `crates/shell/tests/across_sites.rs` checks redirects, and `crates/shell/tests/agent.rs` ends page processes and measures the memory of the browser.
- **Delete it when:** Servo checks the same things.

## 9. The JIT is a setting of each page process

- **Where:** `constellation.rs`, `event_loop.rs` and `sandboxing.rs` in `third_party/servo-constellation`, marked "Hedgewren patch 9". Which sites get it is decided in `crates/gate`. (`pipeline.rs` and `constellation.rs` also keep a hidden tab's script thread unthrottled until its initial load finishes, while keeping painting throttled.)
- **Why:** Servo has one JIT setting for the whole browser. We keep the JIT off for websites that the person doesn't know, but heavy pages need it.
- **What changed:**
  - A page process gets the JIT and WebAssembly only if the person allowed them for its website or uses it often, and only if that website is the one in the tab. Another website inside the page never gets them, with one exception:
  - A page of hCaptcha inside another website gets WebAssembly, but no JIT for its scripts, no asm.js and no machine code for regular expressions. Websites such as Claude let it check whether someone is a person. It makes the computer calculate for a moment, and falls back to plain JavaScript if there is no WebAssembly. Without the JIT, that took 26 seconds on a real PC, and Claude gave up before ("Couldn't verify your browser"). It doesn't get it in clean pages of agents, on websites whose faster scripts the person turned off, or if the person turned them off everywhere. The list is `CHECKS` in `crates/gate/src/gate.rs`.
  - Only such a process may create machine code. For all others, Windows forbids it.
  - Servo uses one process for all pages of a website that belong together. Now it starts a new one if the setting has changed since. An open page keeps what it had until it loads again, so the browser loads the pages of a site again when the site loses the JIT.
  - Going back to a page that has the JIT and may no longer have it loads the page again, without sending a form for a second time. Servo would show the old page with its old process.
- **What it is worth:** on the Linux build computer, a page that only calculates went from 947 to 38 ms, one that makes many objects from 104 to 37 ms, and one that changes its own content from 9 to 6 ms. These are single runs of a small test and not a benchmark.
- **Tests:** `crates/engine/tests/fast_scripts.rs`, also for the exception, `crates/engine/tests/background_load.rs`, and `crates/sandbox/tests/escape.rs`, which checks that a process with the JIT can still do nothing else.
- **Delete it when:** Servo lets its host choose this for each website and unthrottles hidden tabs while they are still loading.

## 10. Cached files and connections are separate for every website

- **Where:** `http_cache.rs`, `disk_cache.rs`, and `Clients` in `connector.rs` in `third_party/servo-net`, marked "Hedgewren patch 10". The plan had this in phase 5, but it was one more field once patch 3 noted the website in the tab.
- **Why:** a widget could give every visitor a slightly different file, and recognise them by the copy in the cache. Servo also counts the files in memory and not their size: 40 files of 10 MB took 430 MB, and kept 412 MB of them after the tab was closed.
- **What changed:** the files may have 64 MB together. After that, the ones that nobody used for the longest time go, and files of more than 8 MB go first. A complete file also gives back the room that it doesn't need. The website in the tab is part of the key. The list of permitted cross-site requests has a place for the same note, so it is separate too. Servo's cache on disk ignores the note, so it is off. Servo switched it on by itself for browsers that keep nothing.
  The files of a website also go when no tab has shown it for ten minutes. The window decides that in `crates/shell/src/tidy.rs`.
- **Connections:** Servo has one set of open connections for everything. Two websites that load something from the same company shared one connection to it, so the company knew that both visits are yours. The tickets that let a browser greet a server faster the next time told it too. Now each website in a tab has connections and tickets of its own, for 50 websites at most. They close together with its cached files, and when someone clears their traces.
- **Tests:** `a_widget_never_sees_two_sites_on_one_connection` in `crates/shell/tests/across_sites.rs`.
- **Delete it when:** Servo keeps the cache and the connections separate, and limits the size of the cache.

## 11. The picture sheets shrink after a tab closes

- **Where:** `third_party/servo-paint`, a copy of the published `servo-paint` 0.9.0: `renew_sheets` in `lib.rs` and `painter.rs`, and its call in `paint.rs`. Changed places are marked "Hedgewren patch 11". The window decides when, in `crates/shell/src/tidy.rs`.
- **Why:** the engine keeps small pictures, letters and shadows of all tabs in big sheets. The sheets grow with every page and stay that big until the last tab closes. On Windows, the browser had 348 MB after five real websites were closed and a small page was left, and 252 MB with this patch. If a big page is left, it is only about 15 MB.
- **What changed:** Servo has no way to tell WebRender that memory is short. Now the browser can. WebRender then empties the sheets, and the page in front draws itself again at once. The browser waits until WebRender has the new picture, usually a few milliseconds and about 50 on a page full of large text. Without that, a page that moves could go blank for a moment. When the last page is gone, the graphics driver has to finish its orders. Without that, it kept 35 MB of pictures that were deleted already.
- **Tests:** `crates/engine/tests/sheets.rs` looks for a blank picture, and fails without the waiting. It also asks for a picture of the page afterwards, because Servo counts the pictures that it waits for, and this one has to count too. `picture_sheets_shrink_after_a_tab_closes` in `crates/shell/tests/agent.rs` measures the memory of the browser.
- **Delete it when:** Servo lets its host do this.

## 12. The browser dresses each page

- **Where:** `constellation.rs` and `event_loop.rs` in `third_party/servo-constellation`, marked "Hedgewren patch 12". What a page gets is decided in `crates/shell/src/rules.rs` and `crates/blocker/src/dressing.rs`.
- **Why:** Servo gives a tab one set of style sheets and scripts for all of its pages. But what has to be hidden depends on the website, and on the preset at that moment.
- **What changed:** when a page or a frame starts, the browser asks the rules for its style sheet and its script, and sends them to the page process before the page. A process keeps the last eight different ones, because most frames get the same.
- **Not there yet:** the first empty page in a new frame gets nothing. A page after a redirect gets what belongs to the address before it.
- **Tests:** `crates/shell/tests/shield.rs`.
- **Delete it when:** Servo lets its host choose style sheets and scripts for each page.

## 13. The way to the internet

- **Where:** `names.rs`, `connector.rs`, `websocket_loader.rs`, and a few lines in `resource_thread.rs`, `http_loader.rs` and `fetch/methods.rs` in `third_party/servo-net`, marked "Hedgewren patch 13". The rules are in `route.rs` and `dns.rs` of `crates/gate`, and what someone can choose is in `crates/core/src/route.rs`.
- **Why:** Servo asks the computer for names. It knows proxies only from settings that it reads once at the start, it has no SOCKS5, and WebSockets go around the proxy.
- **What changed:**
  - A service with DNS over HTTPS can find the names. Nobody else is asked if it doesn't answer. Names that only exist at home stay with the computer.
  - If a name of a website is only another name for a tracker, the rules look at the request again with that name. A service with DNS over HTTPS says so by itself. If the computer finds the names, `crates/names` asks it for the names behind each one. The computer still remembers them from finding the address, so this is no second question to the internet.
  - Every connection to the internet, also of a WebSocket, can go through a SOCKS5 or HTTP proxy. The proxy finds the name. Addresses at home never go there.
  - After a change, no connection from before is used again.
  - A hidden window has no other way than its proxy (`Route::is_hidden`). Whoever wants to connect asks for the way first. If someone forgets that, the last step before the connection refuses every place but the proxy, and nobody can look up a name. The website in the tab is the user name for the proxy, which keeps websites apart by it.
  - Names that end in `.onion` or `.alt` lead nowhere, and nobody is asked for them ([RFC 7686](https://www.rfc-editor.org/rfc/rfc7686.html)). The question would tell others which hidden website someone wants to visit.
- **Tests:** `crates/engine/tests/route.rs` has a service for names and both kinds of proxies, and `crates/gate` reads broken answers about names.
- **Delete it when:** Servo lets its host open the connections.

## 14. Websites hear less

- **Where:** one line in `fetch/methods.rs` and one in `http_loader.rs` in `third_party/servo-net`, marked "Hedgewren patch 14". The rule is `shorten_referrer` in `crates/gate/src/rules.rs`.
- **Why:** a website can make the browser tell others the whole address of the page that someone comes from. Servo also has no way to say that someone doesn't want their data sold.
- **What changed:** another website hears only the name of the one before, and nothing with the preset "Strict". Every request has the header `Sec-GPC: 1`.
- **Tests:** `crates/gate` and `crates/shell/tests/shield.rs`.
- **Delete it when:** Servo has settings for both.

## 15. Clean pages for agents

- **Where:** `constellation.rs` in `third_party/servo-constellation`, `cookie_storage.rs` and `resource_thread.rs` in `third_party/servo-net`, and `paint.rs` and `painter.rs` in `third_party/servo-paint`, marked "Hedgewren patch 15". Which page is clean, and on which side it is, is in `clean.rs` of `crates/gate`.
- **Why:** an AI agent should be able to look something up without being signed in as the person. Servo has a private side with cookies, storage and a cache of its own, but no way to open a page there. It also keeps the private side until the browser closes, and tells the browser about its cookies as if they were the person's.
- **What changed:**
  - A page that the gate calls clean starts on the private side, with everything that it opens.
  - Once the last clean page is closed, the network makes a new private side, and the storage deletes what was there. A page that is on its way out can't reach the new side any more.
  - Clean pages have names of their own for stored data, so messages between tabs of a website don't get across either.
  - Only cookies of the person's side are kept on the disk.
  - The engine tells the gate about both networks right at its start. So the browser can ask for the file of a page on the clean side without opening it, and the answer stays in memory. The same rules hold as for a page.
  - A clean page that an agent only reads loads no pictures, fonts, films and sound. The gate refuses them.
  - Every clean page draws on a place of its own, so that several can be used at once. All of them share the programs for the graphics card and the threads for letters, and have smaller picture sheets. Since December 2026 all other pages have the smaller sheets, too. On our build computer without a graphics card, one more page that is drawn takes 34 MB in the browser and not 78.
- **Tests:** `crates/engine/tests/clean.rs` tries cookies, storage, the cache and messages between tabs in both directions. It fails without the clean side, without its new start, without the names of its own, and if the browser hears about its cookies. `crates/shell/tests/clean_pages.rs` does it as an agent. `crates/engine/tests/read_file.rs` and `crates/shell/tests/read_pages.rs` do the same for files, and fail without the rules for the home network, `robots.txt` and pictures.
- **Delete it when:** Servo lets its host open pages in a side of their own and close that again.

## 16. Scripts of agents

- **Where:** `constellation.rs`, `event_loop.rs` and `sandboxing.rs` in `third_party/servo-constellation`, `rust.rs` in `third_party/mozjs`, and `fetch/methods.rs` in `third_party/servo-net`, marked "Hedgewren patch 16". The rules are in `fence.rs` of `crates/gate`, and `news.rs` there keeps the log of a page.
- **Why:** an AI agent can run a script in a page. A website could talk it into one that sends away what the page shows. And a script can go on for ever, while Servo has no way to end it without the page.
- **What changed:**
  - The browser tells the fence when a page, a frame or a page of another tab begins and ends, and in which process.
  - A script that comes from an agent has a mark that only the browser can write, because pages can't ask the browser for scripts. It names the website, and the script only runs if the page still is of that website. From then on, there is a fence around this page and all others in its process that fill a tab.
  - Behind a fence, a page can't go to a website that it didn't use before, or to a page that a script wrote, and it can't give messages to a tab of another website. The gate refuses all of its other requests to new websites.
  - Every page process has a line on which the browser can say "stop". A thread of its own listens, because the thread of the page is busy. It ends the running script the way Firefox does, with an interrupt of the script engine.
  - The network tells the browser what came of each request: the status, the size and the time. It keeps that only for tabs of an agent.
- **Tests:** `crates/gate` has a test for each rule of the fence. `crates/shell/tests/run_script.rs` runs endless scripts, and tries more than thirty ways to send something to a new website. They fail without the fence.
- **Delete it when:** Servo lets its host end a script, and decide about each address that a page goes to.

## 17. The browser checks fonts and certificates by itself

- **Where:** `check` in `page_orders.rs` in `third_party/servo-constellation`, and `connector.rs` in `third_party/servo-net`, marked "Hedgewren patch 17". Fonts are cleaned in `font.rs` of `crates/gate`.
- **Why:**
  - A website can bring its own fonts. Servo cleans them in the page process, and then the browser process gives them to Windows, which reads them with old and complicated code. A page that has taken over its process could leave out the cleaning. So it could attack that code outside of the sandbox.
  - A certificate can hold addresses where one can ask more about it. Windows goes there by itself, and it doesn't know our proxy. A website could put its own address there, and see who is behind the proxy.
- **What changed:**
  - The browser copies every font and cleans the copy. If something is wrong with it, or if it is packed, nobody gets it. An honest page never notices: 146 fonts of our build computer that were clean came out unchanged. One of 6 MB takes 17 ms, and most have less than 200 KB.
  - While a proxy is on, the browser checks certificates without Windows and without asking anyone. It trusts the authorities that Mozilla trusts, and those that this computer trusts. It doesn't notice revoked certificates then.
- **Tests:** `crates/engine/tests/hacked_page.rs` sends a broken and a packed font. `crates/engine/tests/route.rs` has websites whose certificates say where to ask. Windows does ask there without a proxy, and must not with one.
- **Delete it when:** Servo draws fonts outside of the browser process, and lets its host check certificates.

## 18. Icons that everybody can see

- **Where:** `third_party/servo-layout`, a copy of the published `servo-layout` 0.9.0, and `image_cache.rs` in `third_party/servo-net`, marked "Hedgewren patch 18". `drawing.rs`, `display_list/mask.rs` and `display_list/empty_box.rs` are new.
- **Why:** most websites draw their icons in one of two ways, and Servo can do neither. It draws an `<svg>` in a page like a file of its own, so nothing that the page says about colours arrives: icons are black, also on a black page. And it doesn't know `mask-image`, so an icon that is cut out of a coloured box stays a box.
- **What changed:**
  - The layout writes the source of a drawing itself, with what the style sheets say about each part. It does that again when something in the drawing or its style changes, for example at night, under the mouse, or when a script draws a chart, and draws the new one at once, so that it isn't gone for a moment. Servo let the script write the source, missed what changed deep inside, and drew it one layout later.
  - Elements and attributes that XML doesn't know, such as `@click` or `<sodipodi:namedview>`, are left out. Before, one of them made the whole icon disappear.
  - `<use>` also works with the older `xlink:href`, inside of what another `<use>` shows, and if the drawing with that part comes later.
  - `url(#name)`, and the `href` of a gradient or pattern, also reach a part of another drawing on the page. Many websites keep all of their gradients in one hidden drawing, and what used them wasn't drawn.
  - An `<image>` shows a picture of another file, as dials have their colours. `resvg` loads nothing by itself, so the layout loads it as it loads a background and puts it into the source. SVG files as such pictures, and pictures of more than a million points, stay empty.
  - An empty box of the page in a drawing (`<foreignObject>`) shows its colour and its gradients. SVG has no colours that go around a point, so the logo of Google takes them from such a box, and only a blue scrap of it was left. The layout draws the box as a small picture and puts that into the source. A box with words, a picture, round corners or another box in it is left out, as before.
  - Words in a drawing have the font of the page. All drawings of a page share their fonts now. Before, only the first drawing with words showed them.
  - Equal drawings share one picture, and it stays until the last one is gone. Drawings that nobody shows any more go after a second.
  - `mask-image` and what belongs to it work with pictures and gradients. All layers of an element are put together into one grey picture, and the element is cut to that.
- **Take care:** WebRender 0.70 crashes, and the whole browser with it, if the clip of a picture is on a single shape. So only a stacking context gets it, never what is inside.
- **Not there yet:** see [LIMITS.md](LIMITS.md#what-doesnt-work-yet).
- **Tests:** `crates/engine/tests/drawings.rs` compares the colours of icons and masks by day and at night, and after changes. It fails without this patch.
- **Delete it when:** Servo draws an `<svg>` with the style of its page, and knows `mask-image`.

## 19. Computers look alike

- **Where:** `same_level_everywhere` in `vello_cpu_backend.rs` in `third_party/servo-canvas`, a copy of the published `servo-canvas` 0.9.0, and `font_list.rs` in `third_party/servo-fonts`, marked "Hedgewren patch 19". The list of fonts is `everywhere.rs` in `crates/typeface`.
- **Why:** a website recognises a computer by what is special about it. The two things that tell the most are a hidden drawing that a script reads back, and which fonts are installed.
- **What changed:**
  - Vello draws with the newest instructions that the processor has, and AVX2 rounds differently: 37 of 40 test drawings came out different by up to 2 of 256 steps in a few places. Now every processor uses SSE4.2, which gives the same bits as plain code. It isn't slower: 0.77 ms for a drawing, and 0.78 ms with AVX2.
  - Pages find only the 71 families that Windows 10 and Windows 11 both have in every language. Some characters came from fonts that aren't on the list, so others from the list step in for them.
- **What it replaces:** Strict used to change a few points of each drawing. Drawings that are the same for everyone say less than drawings with noise, which a website can take out again by drawing the same thing several times.
- **Tests:** `crates/engine/tests/same_everywhere.rs` compares a drawing with a number that has to be the same on every test computer, and tries every installed font. `crates/typeface/tests/everywhere.rs` looks at the fonts of Windows itself.
- **Delete it when:** Vello draws the same with all instructions, and Servo has a list of allowed fonts.

## 20. Certificates have to be public

- **Where:** `verify_server_cert` in `connector.rs` in `third_party/servo-net`, marked "Hedgewren patch 20". The check itself is in `crates/transparency`.
- **Why:** dozens of authorities can make a certificate for any website. If one of them is broken into or forced, someone else can pretend to be your bank, and nothing looks wrong. So Chrome, Safari, Firefox and Edge want every certificate to be in public logs, where the owner of the website can find it. Servo doesn't look.
- **What changed:**
  - A certificate brings receipts of the logs. The browser checks their signatures, and wants [as many as Chrome does](https://googlechrome.github.io/CertificateTransparency/ct_policy.html): two, or three if the certificate is valid for more than 180 days, from two operators at least. Otherwise the website doesn't open.
  - That goes for the authorities that Mozilla or Microsoft trusts. Those that a company or a virus scanner added to this computer make certificates that nobody else ever sees, so they need no logs.
  - The list of the logs is the one of Chrome. It comes with the browser, and newer ones come with [the block lists](LISTS.md). When it is older than 70 days, nothing is checked, because it doesn't know the new logs then. Chrome does the same.
- **Measured:** 7,102 certificates that websites got in December 2026, taken from three logs, all pass. Checking one takes about 1 ms.
- **What it can't do:** a certificate that was made in secret *and* put into the logs opens. But then the owner of the website can find it.
- **Tests:** `crates/transparency/src/tests.rs` has logs of its own, and a real certificate. `fuzz/fuzz_targets/certificate.rs` sends broken ones.
- **Delete it when:** Servo or rustls checks this.

## 21. What a page forbids itself holds everywhere

- **Where:** `third_party/servo-script`, a copy of the published `servo-script` 0.9.0, marked "Hedgewren patch 21": `forbids_form` in `dom/security/csp.rs`, `plan_to_navigate` in `htmlformelement.rs`, `form_may_not_go_on`, `handle_navigation_redirect` and `handle_navigate_iframe` in `script_thread.rs`, `determine_creation_sandboxing_flags` and one other place in `navigation.rs`, and one place each in `windowproxy.rs` and `servoparser/mod.rs`. Also `forget_form` in `page_orders.rs` and three places in `constellation.rs` of `third_party/servo-constellation`.
- **Why:** a website can say what its own pages may do (Content Security Policy), in case someone gets to write something into them. There were seven gaps in Servo, and the web platform tests showed most of them:
  - It never looked at `form-action`. So someone who can write into a page could put a form of their own around the field for the password, and send it anywhere.
  - A page that comes from no website (`about:blank`, `blob:`, `data:`) had no rules, so a page could make one of these and do there what it may not do itself.
  - One letter outside of ASCII made the whole policy go away.
  - The message about a broken rule named the address where a frame or a form was led on to. That can say who someone is on another website.
  - If the address of a form took what someone typed and led on, and the next address led on again, the last one got it, too. That can be another website.
  - A website can limit a frame (`sandbox`), for example to show something that a stranger wrote. When the page in it walked on for a few steps and then back, Servo loaded it again without any limits. A hacked page process could also just say that its frame has none.
  - If a link in such a frame led the whole tab to another website, Servo gave some of the limits of the frame to the tab.
- **What changed:** a form goes nowhere that the page forbids, not even through an address that leads on. A message names only the address that the page itself asked for, and of a frame only its website. Pages from no website have the rules of the page that made them. Only the part with the odd letter is ignored. What a form sent goes no further than [the standard](https://fetch.spec.whatwg.org/#http-redirect-fetch) says, also when the page moves to another process (`is_without_form` in `crates/gate/src/gate.rs`) or when someone comes back to it later. The limits of a frame always come from the page around it, and those of a tab from whoever opened it.
- **Tests:** `crates/engine/tests/web_rules.rs`, and the web platform tests in `content-security-policy/form-action` and `content-security-policy/inheritance`.
- **Delete it when:** Servo does all seven. Then the copy of `servo-script` can go, too, unless another patch needs it.

## 22. The name of the website is hidden

- **Where:** `Hidden` in `connector.rs`, `key` in `names.rs`, and `websocket_loader.rs` in `third_party/servo-net`, marked "Hedgewren patch 22". The answers are read in `dns.rs` and remembered in `route.rs` of `crates/gate`.
- **Why:** nearly everything in a connection is encrypted, but it starts with the name of the website for everyone to read. Internet providers use that to see where people go, and some networks to stop them.
- **What changed:** if the person chose a service with DNS over HTTPS, the browser also asks it for the key of the website. With the key, only a name that many websites share is readable (Encrypted Client Hello, [RFC 9849](https://www.rfc-editor.org/rfc/rfc9849.html)). If the key is too old, the server shows its certificate and gives a new one, which counts for one connection. If it says that it has none any more, the name is readable as before. If anybody else interferes, the website doesn't open.
- **When it isn't used:** if the computer finds the names, because then they are readable anyway. Behind a proxy, because the proxy finds the names. If the service takes 0.3 seconds longer for the key than for the name.
- **Tests:** `crates/engine/tests/route.rs` looks at what a server sees of a website with a key, also for a WebSocket. `crates/gate` reads broken answers. Tried by hand with the server of OpenSSL 4.1.1: a right key, an old one, and a server without one.
- **Delete it when:** Servo does this.

## 23. A page doesn't get what it may not read

- **Where:** `keeps_out`, `wait_silently` and step 23 of `main_fetch` in `third_party/servo-net/fetch/methods.rs`, marked "Hedgewren patch 23". What counts as private is in `crates/gate/src/opaque.rs`.
- **Why:** every website has a process of its own, so that a hacked page finds nothing of other websites in its memory. But Servo hid many answers of other websites only from the scripts, and the process had them. That was so for everything that a page asks for as a picture, a script or a style, and for answers that the other website didn't allow it to read (CORS).
- **What changed:** the browser looks at such an answer before the page process hears of it. Pages, JSON, XML, PDF, archives and tables aren't pictures or scripts, so the page gets an empty answer instead. If a website gives a file the wrong name, its first 1024 bytes decide, so that badly set up websites still work. Of an answer that the page may not read at all, nothing arrives. Other browsers call this ORB or CORB.
- **Tests:** in `crates/engine/tests/hacked_page.rs` a hacked page asks a bank for its secret in four ways. Without either of the two guards, that test finds the secret.
- **Limit:** pictures, sound, scripts and styles of other websites still arrive in the process, because the page shows them. Hedgewren sends no cookies along with these, so they are what anybody can get.
- **Delete it when:** Servo does this in the process of the network.

## 24. A page can refuse to be known

- **Where:** `third_party/servo-constellation` (`page_orders.rs`, `constellation.rs` and `event_loop.rs`), `third_party/servo-net/fetch/methods.rs` and `dom/window` in `third_party/servo-script`, marked "Hedgewren patch 24". The rules are in `apart.rs` of `crates/gate`.
- **Why:** if a page opens another one in a new tab, the two can reach each other: they can send messages, count the frames of the other one, lead it somewhere else and see when it closes. That is how a window for signing in works. It also lets a harmful page open your bank and watch what happens there. A website can forbid that with `Cross-Origin-Opener-Policy`, and Servo ignored it. A hacked page process could even ask about tabs that it never opened.
- **What changed:**
  - The browser knows which pages belong together, and a page process hears nothing about any others.
  - If a page wants to be alone, it goes on in a new process. For everybody who knew the tab, it looks closed. The rules are those of the [standard](https://html.spec.whatwg.org/multipage/browsers.html#cross-origin-opener-policies), and an address on the way to the page counts, too.
  - The browser only knows what a page wants when the answer is there. It keeps this answer for the new process, so nobody buys the same ticket twice.
  - Servo always said that a window of another website is still open, so a page that waits for someone to sign in could wait forever. Now it hears when the window closes.
- **Tests:** `crates/engine/tests/windows.rs`, and the web platform tests in `html/cross-origin-opener-policy`.
- **Limits:**
  - `Cross-Origin-Embedder-Policy` is only looked at to tell whether two pages want the same. What it protects, shared memory and exact clocks, is off.
  - Nobody gets a report (`report-to`, `Cross-Origin-Opener-Policy-Report-Only`).
  - If someone goes back in the same tab to a page that is still in memory, whoever knew that page knows it again.
- **Delete it when:** Servo does this.

## 25. Colours that go around a point

- **Where:** `canvas.rs` in `third_party/servo-canvas-traits` and `webidls/CanvasRenderingContext2D.webidl` and `codegen/Bindings.conf` in `third_party/servo-script-bindings` (copies of the published 0.9.0), `peniko_conversions.rs` and `vello_cpu_backend.rs` in `third_party/servo-canvas`, and the files under `dom/canvas/2d` in `third_party/servo-script`, marked "Hedgewren patch 25".
- **Why:** Servo has no `createConicGradient` on a canvas. Dials and rings that fill are often drawn with it, and the page's script stopped there with an error.
- **What changed:** the method is there, for canvases on the page, off the screen and in paint worklets. The drawing library only sweeps from the right, so `stops_from_the_right` turns the colours to where the page wants them to start.
- **Tests:** `crates/engine/tests/drawings.rs`.
- **Delete it when:** Servo has `createConicGradient`.

## 26. Downloads and uploads aren't held up

- **Where:** `upload.rs`, `connector.rs` and `http_loader.rs` in `third_party/servo-net`, and `fetch/body.rs`, `xmlhttprequest.rs` and `timers.rs` in `third_party/servo-script`, marked "Hedgewren patch 26". Who may open a connection is in `doors.rs` of `crates/gate`.
- **Why:** speed tests showed far less than the line can do.
  - Servo collected everything that a page sends, sent it, and told the page about it only once the server had answered. A speed test counts what has left so far, and that was nothing.
  - Over HTTP/2, a server had to stop and wait for the browser after 2 MB. On a fast line to a server far away, half of the line stayed empty.
  - A page that downloads something heard of every single packet, thousands of times a second.
  - A page with 130 pictures from one server greeted that server 130 times at once, although one connection was enough for all of them.
- **What changed:**
  - A body with a known length goes out in parts of 128 KB while it arrives from the page, and the page hears how much is on its way. The browser never sends more than the length it announced, so a hacked page can't hide a second request behind the first.
  - A short form goes out together with its request, because some servers hang up before they read it.
  - A form that a server sends on to another address (307 or 308) arrives there with its words. Servo sent it on empty.
  - A server may send 6 MB for each file and 15 MB in all before it waits, as in Chrome.
  - A page hears about its progress every 50 milliseconds at most, as the [standard](https://xhr.spec.whatwg.org/) says, and always about the last part.
  - The first six requests to an unknown server go ahead. The others wait until one of them has a connection.
- **Measured** on a simulated line, on Linux, with Chrome beside it:

  | Line | | Before | Now | Chrome |
  |---|---|---|---|---|
  | 300/100 Mbps, 30 ms, HTTP/1.1 | down | 298 | 295 | 297 |
  | | up, as the page sees it | 0 | 120 | 125 |
  | 900/300 Mbps, 60 ms, HTTP/2 | down | 475 | 885 | 870 |
  | | up | 257 | 304 | 306 |

- **What didn't help:** a bigger send buffer on Windows. Windows finds the right size by itself, and every size that we set was slower.
- **Tests:** `crates/engine/tests/progress.rs`, and `crates/gate` for the connections.
- **Limit:** a body without a known length, such as a stream, still goes out the old way.
- **Delete it when:** Servo sends bodies while they arrive, and lets us choose the windows of HTTP/2.

## 27. Parts that go by the size of the box around them

- **Where:** `containers.rs`, `layout_impl.rs` and `formatting_contexts.rs` in `third_party/servo-layout`, `csscontainerrule.rs` and `layout_dom` in `third_party/servo-script`, `CSSContainerRule.webidl` in `third_party/servo-script-bindings`, and four files in `third_party/stylo`, a copy of the published `stylo` 0.25.0. Changed places are marked "Hedgewren patch 27". `settings.rs` in `crates/engine` switches it on.
- **Why:** many websites say "as wide as half of this card" or "in a narrow card, put the picture above the text" ([container queries](https://drafts.csswg.org/css-conditional-5/#container-queries)). Servo didn't know either. On GitHub's front page, pictures were three times too high and lay over the text.
- **What changed:**
  - `@container` with a size and an optional name works, and so do `container-type`, `container-name`, the short form `container`, and the units `cqw`, `cqh`, `cqi`, `cqb`, `cqmin` and `cqmax`.
  - Only the layout knows how large a box is, and it needs the styles first. So after each layout, the engine compares every such box with the size that the styles in it were made for. If they differ, it makes these styles again and repeats the layout, six times at most. Pages without such boxes do nothing extra.
  - Such a box is as large as if it were empty, in the directions that its styles can ask for. Otherwise the answer could change the question.
  - Styles made before the size was known count as never made, so nothing slides into its place with a `transition` when a page opens.
  - Scripts find the rule as `CSSContainerRule`.
- **Tests:** `boxes_decide_about_what_is_in_them` in `crates/engine/tests/today.rs`. Chrome gives the same answers for the same page.
- **Limits:** `@container style(...)` and `scroll-state(...)` don't work. Seven or more of these boxes in each other can need another moment until all of them fit.
- **Delete it when:** Servo switches on `layout_css_container_queries_enabled` by itself.

## 28. A file fetched ahead is asked for as its element would

- **Where:** `prefetch.rs` and `processingoptions.rs` under `dom` in `third_party/servo-script`, marked "Hedgewren patch 28".
- **Why:** while a script runs, Servo reads on and asks for files before it gets to their elements. It took `crossorigin` without a value, and a module without the attribute, for "no CORS" and sent no `Origin`. Many file hosts then leave out who may read the answer. Servo kept it in the cache and gave it to the element, which wasn't allowed to use it: the page came up without its style, or blank, often only from the second visit on. speedtest.net did.
- **What changed:** the fetch ahead uses the same rule as the element.
- **Tests:** `a_file_fetched_ahead_is_asked_for_as_its_element_would` in `crates/engine/tests/web_rules.rs`.
- **Delete it when:** Servo's prefetch does this itself.

## 29. Pages clean up when they rest

- **Where:** `messaging.rs`, `event_loop/script_thread.rs` and `dom/document/document.rs` in `third_party/servo-script`, marked "Hedgewren patch 29". When to clean up is in `rest.rs` of `crates/sandbox`.
- **Why:** the script engine collects garbage only after a page has made a lot of new garbage. It counts its own part, but not the styles and boxes that hang on each element. A page that rests makes no garbage, so what it left behind stayed for good: a page that had thrown away its content several times kept 156 MB, and 37 to 51 MB of that were in use.
- **What changed:** a page process looks at its own memory a second after it did something. If it has grown, it collects the garbage 4 seconds after a page has loaded and 5 seconds after it went out of sight, and in between when it is a quarter larger than after the last time. Then it gives the free memory back to the system. This never happens within 2 seconds after someone typed, clicked or scrolled, and takes at most 2 % of the time.
- **Tests:** in `rest.rs`.
- **Delete it when:** Servo cleans up by itself in pages that rest.

## 30. Tabs that sleep

- **Where:** `constellation.rs` in `third_party/servo-constellation` and `upload.rs` in `third_party/servo-net`, marked "Hedgewren patch 30". Which tabs sleep is in `sleep.rs` of `crates/gate`, and what the browser does is in `sleep.rs` and `sleep.js` of `crates/engine`.
- **Why:** a tab that nobody has looked at for hours takes as much memory as the one in front. Servo can only close it, and then the way back in that tab is gone.
- **What changed:** when a tab falls asleep, all of its pages end, and their process with them. The engine keeps the address of the page and those of the pages before and after it. When the tab comes back into sight, the page loads again and scrolls to where it was.
- **What stays awake:** a tab in which someone typed or changed something in a form (what the website filled in by itself doesn't count, as long as nobody clicked in the page), one that is still loading or sending something, one with a page in full screen, one that got its page with a form, and one that belongs together with another tab (see patch 24).
- **Tests:** `crates/engine/tests/sleep.rs`.
- **Delete it when:** Servo can unload a tab and load it again.

## 31. A page lets go of its pictures

- **Where:** `third_party/servo-pixels`, a copy of the published `servo-pixels` 0.9.0, above all `kept.rs`, and `image_cache.rs` in `third_party/servo-net`, marked "Hedgewren patch 31".
- **Why:** every picture was in memory twice, once in the process of the page and once in the browser, which draws it. The page hardly ever needs the pixels again, and they take about ten times as much as the file.
- **What changed:** once the browser has the pixels, the page only keeps the file. If a script wants to draw the picture on a canvas, the file is read again.
- **Measured:** the process of a page with 25 large photos takes 85 MB and not 140 (Linux).
- **Tests:** in `kept.rs`. They run with `cargo test --manifest-path third_party/servo-pixels/Cargo.toml`.
- **Delete it when:** Servo doesn't keep the pixels in both processes.

## 32. The browser only holds the pictures that it draws

- **Where:** `pictures.rs`, `paint.rs` and `painter.rs` in `third_party/servo-paint` and `image_cache.rs` in `third_party/servo-net`, marked "Hedgewren patch 32". What stays and what goes is in `pictures.rs` of `crates/gate`.
- **Why:** the browser kept the pixels of all pictures of all open pages, also of those far below the part that someone reads. That was the largest part of its memory: 96 MB for each page with 25 large photos.
- **What changed:** pictures from 128 by 128 pixels on share 32 MB. The ones that were drawn longest ago go first, because the graphics card has a copy of what is on the screen. A small version stays, with one pixel for 8 by 8. When a picture comes back into view, the small version is there at once, and the page sends the real one again within a few hundredths of a second.
- **What isn't changed:** animated pictures, canvases and drawings (SVG) stay as they are, and so do the clean pages of agents. A screenshot waits until all pictures are there.
- **Tests:** in `pictures.rs` of `crates/gate`, and `crates/engine/tests/pictures.rs`.
- **Delete it when:** Servo or WebRender limits the pictures that it holds.

## 33. Websites look and work as in Chrome

- **Where:** `third_party/servo-layout`, `third_party/stylo`, `third_party/servo-script`, `third_party/servo-script-bindings`, `third_party/servo-fonts`, `third_party/servo-constellation` and a few lines of `third_party/servo-paint` and `third_party/servo-net`. Changed places are marked "Hedgewren patch 33". New files are `cut.rs`, `columns.rs`, `taffy/subgrid.rs` and `display_list/over_frames.rs` in the layout, and `idledeadline.rs` in the scripts. The name of a window goes through `crates/gate/src/apart.rs`, and `settings.rs` in `crates/engine` switches some of it on.
- **Why:** on 28 December 2026 we opened 40 well-known websites in Hedgewren and in Chrome and compared the place and size of every box. Many differed, because the engine didn't know a rule or understood it differently. Some sign-ins got stuck on the way.
- **What changed in how pages look:**
  - **Rules that Servo didn't know:** `:has()`, `@scope`, `subgrid`, `text-wrap: balance`, `text-box`, `zoom`, `backdrop-filter`, `background-clip: text`, `-webkit-line-clamp`, the units `cap`, `lh` and `rlh`, names that begin with `-webkit-`, and style sheets made by scripts (`adoptedStyleSheets`).
  - **Text:** cut text ends in dots, and long words break where the page allows it. A line is as high as in Chrome, in whole pixels.
  - **Columns:** `columns` puts text into columns of the same height, also with `column-span: all` for what is directly in it, and `break-before`, `break-after` and `break-inside`.
  - **Buttons, fields, ticks and lists** are as large as in Chrome.
  - **Boxes:** rows are as wide as what is in them, what grows inside something that grows fills it, boxes with `aspect-ratio` grow with their content, and `100%` is exactly as wide as the box around it.
  - **Drawings** are cut to a `clip-path: path()`, as in Google's "G".
  - **Style sheets in components:** a `<style>` that came into a shadow tree later, left it or changed its `media` there, didn't count.
  - Scripts get the place of a link around a whole card.
- **What changed in how pages work:**
  - **Clicks over frames:** WebRender only told us which page is under the pointer, and a frame was always on top. So a click on anything that lay over a frame went to the frame. Google's "Sign in with Google" button is an empty layer over a frame of Google, so it did nothing on Reddit, LinkedIn and Pinterest. Now a page says where it lies over its frames, and a frame with `pointer-events: none` lets the pointer through (`crates/gate/src/through.rs`).
  - **Forms:** patch 21 gave a form the rules of its page. Then `connect-src` and `default-src` counted for it too, although they are only about what a page loads. Forms on careful websites ended in an error, such as Reddit's sign-in. Now only `form-action` counts.
  - **Sign-ins:** a page no longer hangs when another website sends the person back to the one before. A window keeps its name (`window.name`) when its page moves to another process. If no other page can reach the window by it, the name stays with the website that gave it.
  - **A second address** opened while the first one still loads replaces it. Before, nothing happened.
  - **Scripts** can move things (`element.animate()`, `getAnimations()`), wait for a quiet moment (`requestIdleCallback`), bring fonts and wait for them (`FontFace`, `document.fonts.load()`), and hear when a picture in a drawing is there. `pointer-events` knows the words for drawings. They also hear how much of a page or a frame is in sight (`visualViewport`), which menus and dialogs go by. An element can have several animations from its style sheet.
  - The list of what a page loaded says why something failed, and so does the error when a page reaches for another website.
  - **Times count from 1970** (`performance.timeOrigin`, `performance.timing`). Servo counted from when the computer started, which told every website how long it is on, and left out when the page started. A script on NPR counted from 1970 until today in tenths of a second, so the page hung.
- **Tests:** `crates/engine/tests/websites.rs` measures the pages in `crates/engine/tests/websites`, and the answers are the ones that Chrome gave. `ways.rs` has the ways there and back, `windows.rs` the names, `frames.rs` the clicks over frames, and `web_rules.rs` the forms.
- **Limits:**
  - Lines between columns (`column-rule`) aren't drawn. Tables, pictures and small boxes with a background aren't cut at the end of a column. A box that goes on in the next column tells scripts only its first part.
  - `document.fonts.load()` loads all weights of a family.
  - `getAnimations()` lists only what scripts moved. Animations can't follow the scroll bar.
  - A broken picture inside a drawing doesn't tell the page. In a drawing, `clip-path` only knows `path()`, counted from the corner of the drawing.
  - Not there yet: `counter()`, vertical writing, `scroll-snap`, `content-visibility`, `@starting-style`.
- **Delete it when:** Servo does these things itself. Many are small, so look at each one.

## 34. Films and sound

- **Where:** `pipeline.rs`, `event_loop.rs` and `sandboxing.rs` in `third_party/servo-constellation`, and `htmlmediaelement.rs`, `dom/audio/audiocontext.rs`, `dom/svg/svgsvgelement.rs`, `dom/console.rs` and `dom/bindings/error.rs` in `third_party/servo-script`, marked "Hedgewren patch 34". The player is our own: `crates/media` reads and unpacks films, `crates/sound` brings sound to the loudspeakers, and `media.rs` of `crates/engine` gives both to Servo.
- **Why:** Servo plays films only with GStreamer, which is a large program in C with a hole every few months. Our decoders are in Rust and run in the process of the page, which can't reach files or the network. That process can't reach the loudspeakers either. H.264 and AAC are the exception: who gives a decoder for them to others can need a licence for patents, so `crates/decoders` uses the ones of Windows, in the same locked process. On other systems, for development, `crates/media/src/lent.rs` has some in Rust.
- **What changed:**
  - Every page process gets a connection for its sound, next to those for the network and the storage. The gate says to which tab it belongs, and the browser mixes it.
  - The ready states of a film are those of the standard. Servo said "enough data" before there was any, forgot to take it back after a jump, and stopped for a moment each time a film started over. `seeked` comes once the picture of the new place can be drawn.
  - A film that plays goes on when the website calls `play()` once more. Servo stopped it, so films on TikTok stood still.
  - A `<source>` with an empty type is tried. Servo skipped it, so films in Shaka Player never started.
  - A film with `preload="none"` waits until the page calls `load()` or `play()`. Servo either loaded it at once or, when the film had moved in the page, never: films on Streamable didn't start.
  - Drawings know `pauseAnimations()`. Nothing moves in them here, but SoundCloud calls it before the music starts, and stopped with an error.
  - A page may print or throw something that throws again when it is read. Servo left that error behind, and the next promise that failed ended the whole page: a click on a film on TikTok did it.
  - A page can make sound with 8,000 to 96,000 samples in a second, and gets 48,000 if it doesn't say.
- **Tests:** in `crates/media`, `crates/decoders` and `crates/sound`, and `crates/engine/tests/films.rs`.
- **Delete it when:** Servo lets a program that embeds it bring its own way to the loudspeakers.

## 35. Nothing makes noise before the person did something

- **Where:** `htmlmediaelement.rs` and `dom/audio` in `third_party/servo-script`, marked "Hedgewren patch 35".
- **Why:** in Servo, every page could play loud films by itself.
- **What changed:** until someone clicks or types in a page, only films without sound start by themselves. `play()` says `NotAllowedError`, as in Chrome, and sound that a page makes itself waits. A frame of another website needs a click of its own.
- **Tests:** `crates/engine/tests/films.rs`.
- **Delete it when:** Servo has a rule for this.

## 36. Films in pieces

- **Where:** `dom/media/mediasource.rs`, `mediacapabilities.rs`, `sourcebuffer.rs`, `sourcebufferlist.rs` and `videoplaybackquality.rs`, `url.rs`, `window.rs`, `htmlmediaelement.rs` and `htmlvideoelement.rs` in `third_party/servo-script`, and the files for the same names in `third_party/servo-script-bindings`, marked "Hedgewren patch 36". The pieces are put together in `mse.rs` of `crates/media`.
- **Why:** nearly all large video websites load a film in small pieces and hand them over in a script ([Media Source Extensions](https://www.w3.org/TR/media-source-2/)). Servo has none of it.
- **What changed:** `MediaSource` and `SourceBuffer` are there, for MP4 and WebM. A page may hold 80 MB of pictures and 12 MB of sound for each film. `navigator.mediaCapabilities` says beforehand how well a film would play, which Dailymotion waits for. It calls up to 1920 by 1080 at 60 pictures a second smooth, because the processor does the work.
- **What is missing:** `MediaSource` in workers, and text tracks.
- **Tests:** in `mse.rs` and `shows.rs` of `crates/media`, and `crates/engine/tests/films.rs`.
- **Delete it when:** Servo has Media Source Extensions.

## 37. Sound that was heard goes away

- **Where:** `media_element_source_node.rs` in `third_party/servo-media-audio`, a copy of the published `servo-media-audio` 0.9.0, marked "Hedgewren patch 37".
- **Why:** if a website sends the sound of a film through its own mixer, Servo kept all of it until the page was closed: 23 MB for each minute.
- **What changed:** what was heard goes away, and at most a second waits.
- **Tests:** `crates/engine/tests/films.rs`.
- **Delete it when:** Servo does the same.

## 38. The buttons below a film

- **Where:** `resources/media-controls.js`, `resources/media-controls.css` and `dom/event/event.rs` in `third_party/servo-script`, marked "Hedgewren patch 38".
- **Why:** Servo has a bar below films without buttons of the website, but only half of it did something.
- **What changed:** the bar can jump in the film and fill the screen, and goes away while a film plays and nobody moves the mouse over it. A click on the film itself plays it or pauses it, and a double click fills the screen, unless the website does something else with them. Sliders and text fields inside a component (shadow root) hear of the mouse. Before, only the component did.
- **Tests:** `crates/engine/tests/films.rs`.
- **Delete it when:** the bar of Servo does the same.

## 39. The Opus decoder writes no notes

- **Where:** `third_party/opus-decoder`, a copy of the published `opus-decoder` 0.1.1. It isn't part of Servo.
- **Why:** its author forgot the code for finding a mistake in it. For every packet, it tried to write a note into a file. The sandbox forbids that, but it has no place in a browser.
- **What changed:** those lines are gone, and nothing else.
- **Tests:** in `films.rs` of `crates/media`.
- **Delete it when:** a newer version comes without them.

### How patches 2, 3 and 10 were tested

- `crates/gate` has a test for each rule.
- `crates/shell/tests/across_sites.rs` opens two websites that share a tracker, in the finished program.
- `crates/shell/tests/light.rs` loads more files than the cache may keep, and measures the memory of the browser.
- `crates/engine/tests/files.rs` checks that the files of one website go and those of another one stay.
- `tests/web-platform/run.sh` runs the [web platform tests](https://web-platform-tests.org) about cookies and stored data. `tests/web-platform/expected.txt` lists each one that doesn't pass, and why. With `--security` it runs the ones about what websites may do to each other, and compares the numbers with `tests/web-platform/security.txt`.

### How to move patches 2, 3, 4 and 8 to 38 to a new Servo release

1. Find the commit "Copy servo-net and servo-constellation 0.9.0 into the project". Everything changed after it in these two folders is ours: `git diff COMMIT -- third_party/servo-net third_party/servo-constellation > ours.patch`. For `servo-paint`, which patches 8, 11, 15, 32 and 33 change, the commit is "Copy servo-paint 0.9.0 into the project". For `servo-layout`, which patches 18, 27, 31 and 33 change, it is "Copy servo-layout 0.9.0 into the project". For `servo-canvas`, which patch 19 changes, it is "Copy servo-canvas 0.9.0 into the project". For `servo-script`, which patches 21, 24 to 29, 31, 33 to 36 and 38 change, it is "Copy servo-script 0.9.0 into the project". For `servo-canvas-traits` and `servo-script-bindings`, which patches 25, 27, 33 and 36 change, it is "Copy servo-canvas-traits and servo-script-bindings 0.9.0 into the project". For `servo-pixels`, which patch 31 changes, it is "Copy servo-pixels 0.9.0 into the project". For `servo-media-audio`, which patch 37 changes, it is "Copy servo-media-audio 0.9.0 into the project". For `stylo`, which patches 27 and 33 change, it is "Copy stylo 0.25.0 into the project".
2. Replace the folders with the new published source, without the tests and dev-dependencies, and commit that alone.
3. Run `git apply --3way ours.patch`, then the tests named here.

Look closely at new messages in `CoreResourceMsg`, `WebStorageThreadMsg` and `ScriptToConstellationMessage`. The gate refuses every network message that it doesn't know. `may_order` in `page_orders.rs` has to know every page, frame and website that a message names.
