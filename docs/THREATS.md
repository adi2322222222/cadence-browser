# Who attacks, and what holds

This page is for people who change Hedgewren or check it. It says what we protect, from whom, where the borders are, and what is missing at each of them. What it means for someone who only uses Hedgewren is in [What Hedgewren can't do](LIMITS.md).

A change that adds a border, or something that crosses one, has to change this page too.

## What we protect

In this order, if two of them get in each other's way:

1. The computer: files, programs and other accounts of the person.
2. What the person is signed in to: cookies, stored data, and what a page of another website shows.
3. Which websites the person visits, and that these visits belong together.
4. Bookmarks, history and settings on the disk.
5. That the window tells the truth: the address, whose question it is, what a file is.

## Who attacks

| Who | What they have | What must hold |
|---|---|---|
| **A website or an ad** | Scripts, and everything that the web allows | It learns nothing of other websites, and as little as possible about the computer. It can't imitate the window. |
| **A hacked page process** | Any machine code in the process of its website, and any message to the browser | It stays in the sandbox and gets only what belongs to its own website. |
| **A tracker on many websites** | A part in many pages, and names that hide it | It isn't asked. If no list knows it, it can't connect the visits by cookies, storage, cache or connections, also if it sends the person through its own page for a moment. |
| **The owner of the network** | Everything on the way: Wi-Fi, internet provider, a false service for names | They can't read or change anything. They see which computers we connect to, and mostly the name of the website. |
| **Anyone on the internet, while remote agents are on** | The address of the front desk, and any bytes | They get no page and no key, and can't reach the browser. |
| **The owner of a proxy or relay** | Every connection that goes through it | The same, and nothing goes around it. |
| **Whoever gets into our GitHub** | New lists for ads, and the files of a new version | Lists can only block and hide. For a new version, nothing holds: see below. |
| **A page that speaks to an AI agent** | Text that the agent reads | The agent can't leave its tab, and the person sees and stops it. |
| **Someone who gets the disk** | The files, without the Windows account | They can't read them. |

## Who we can't stop

- **A harmful program that runs in the same Windows account.** It can do whatever the person can.
- **Somebody who buys unknown holes** in the drawing or the fonts and aims at one person. The browser process has no sandbox yet.
- **Whoever gets into our GitHub.** New versions aren't signed, so they could give a program of their own to every copy that updates itself.
- **A website that you give something to.** It can pass it on by itself.
- **Someone who recognises you by looking alike to nobody.** Few people use this browser. See [You are not anonymous](LIMITS.md#you-are-not-anonymous).

## The borders

### From a page to the browser

The most important one. A page process has no files, no network and no window. It can only send messages, and each one is checked in [`crates/gate`](../crates/gate/src/gate.rs) before the engine acts on it, with what the browser knows about the process and never with what the message says about itself.

- **Holds:** [the sandbox](../crates/sandbox/src/windows.rs), one process for each website in a tab, handles that go over a counter, fonts that are cleaned again. A page has no way to the loudspeakers: it hands over sound waves for one tab ([patch 34](ENGINE_PATCHES.md#34-films-and-sound)), and the browser limits how many of them wait. While a page process starts, and before it has anything of a page, it reads the list of switches for new features of Windows with a borrowed right, because Windows' decoder for films is too slow without that list. Then it gives the right back.
- **Tests:** [16 attacks from inside](../crates/sandbox/src/break_in.rs), [a hacked page next to a bank](../crates/engine/tests/hacked_page.rs), [the counter](../crates/sandbox/tests/cloakroom.rs), [the borrowed right](../crates/sandbox/tests/switches.rs).
- **Missing:** drawing, fonts and network are on the browser's side of the border and have all rights of the person. They need processes of their own, drawing first.

### From one website to another

- **Holds:** the rules of the web in the engine, cookies and stored data for each website in the tab ([patches 2, 3 and 10](ENGINE_PATCHES.md)), no cookies for embedded websites. Pages and data of other websites don't even reach the process of a page ([patch 23](ENGINE_PATCHES.md#23-a-page-doesnt-get-what-it-may-not-read)). A page knows of no tabs except those that it opened or that opened it, and a website can refuse even that ([patch 24](ENGINE_PATCHES.md#24-a-page-can-refuse-to-be-known)).
- **Tests:** [`across_sites.rs`](../crates/shell/tests/across_sites.rs), and the tests that all browsers share, see [below](#the-rules-of-the-web).
- **Missing:** see the list below. If a page process is hacked, it can load pictures and scripts that other websites send to everyone, but not with the person's cookies.

### From the internet to the browser

Everything that arrives is made by someone else: answers about names, headers, certificates, pictures, fonts, lists, updates.

- **Holds:** only encrypted websites, certificates that Windows trusts and that are [in public logs](ENGINE_PATCHES.md#20-certificates-have-to-be-public), Rust for nearly all code that reads these things, numbers that stop the program if they get too big. Films and sound are read and unpacked in the process of their page and never in the browser, which gets finished pictures and sound waves ([`crates/media`](../crates/media/src/lib.rs)). The programs `film`, `pieces` and `decoder` in [`fuzz`](../fuzz/README.md) send broken ones.
- **Missing:** the name of the website at the start of a connection is hidden only if the website offers that, and only if the person chose a service for names (ECH).

### From the browser to the internet

- **Holds:** the blocker, one way out for a proxy, and a hidden window that knows no other way ([patch 13](ENGINE_PATCHES.md)).
- **Tests:** [`route.rs`](../crates/engine/tests/route.rs), [`hidden.rs`](../crates/shell/tests/hidden.rs).
- **Missing:** a recording of what really leaves a Windows computer.

### From our GitHub to the computer

- **Holds:** a new version comes only over HTTPS from the place that the browser was built with, must be newer and fit its note, and is checked again right before it starts. Lists can't bring code ([how](LISTS.md)). Every package that we use is checked for known holes on every change.
- **Missing:** a signature from a key that isn't on GitHub, because the note comes from the same place as the program. A certificate for Windows, and an end date, so that nobody can keep someone on an old version by saying nothing.

### From other programs to the window

- **Holds:** a door for AI agents with a place that nobody can guess, which only this Windows account can open and no page process can.
- **Missing:** nothing can hold against a harmful program in the same account.

### From an agent somewhere else to the window

Only while the person has [remote agents](AGENTS.md#from-your-phone-or-any-other-place) on. They are off at first, and end by themselves after eight hours.

- **Holds:** [the front desk](../crates/frontdesk/src/lib.rs), which speaks with the internet in a process of its own. It has the same sandbox as a page, so no files, no network and no window. The browser opens a port that only this computer can reach, and passes bytes on. It gets single lines back, and only for programs that the person paired. A program needs a code of eight numbers from the window, which works for five minutes, once, and for five tries, and then the person has to press Allow. Only addresses of Claude can get the key. A key works for an hour, and its renewal once: if someone uses an old one, that program is out. The disk has only fingerprints of keys. Remote agents get clean pages and nothing of the person: no file and no home network, ever, and tabs only if the person chose [real tabs](AGENTS.md#real-tabs-from-afar) for them, which are off at first. In a real tab, the person says yes to each website before the agent opens it or hears anything of it, also if a link leads there. All of that is checked in the browser and not at the front desk. The person can use the clean pages too. A menu, a window for files or the whole screen comes only if they were the last one to click or type there, or if the agent does nothing, so an agent can't open one under their hands.
- **Tests:** [`visitors.rs`](../crates/frontdesk/tests/visitors.rs) comes as Claude and as an attacker, [`remote.rs`](../crates/shell/tests/remote.rs) does it with a whole window, [`real_tabs.rs`](../crates/shell/tests/real_tabs.rs) does the same in real tabs and answers the questions with a mouse, and `visitor` in [`fuzz`](../fuzz/README.md) sends broken questions.
- **Missing:** the address isn't secret, because its certificate is in public logs. Anyone who knows it can take up all connections, or use up the tries of a code, so that the person has to make a new one. Whoever gets into the person's Claude account can use the clean pages too, as long as remote agents are on, and with real tabs every website for which the person pressed Always, as them. A website that the person allowed can try to talk the agent into something there. A frame of another website inside an allowed page is in sight in a screenshot, without a question of its own. A stranger could talk the person into typing the code for the stranger's Claude, and only the words on the page and the card warn of that. On a computer with several accounts, another one could take the port while Hedgewren is closed. It would get what Claude sends then, but no page. What the person types into a clean page is there for the agent, also a sign-in, and a website learns the size of the window from a page that they looked at. Whoever breaks into the front desk can do what a paired program can do. On Linux it has no sandbox yet.

### From the window to the person

- **Holds:** the address is always in letters that can be told apart, a question appears only a moment before it can be answered, and a frame can't ask in the name of the page.

## The rules of the web

Most of these are in the engine. "Ours" means that a test in this repository fails if it stops working, and "shared" means the [web platform tests](https://web-platform-tests.org), which all browsers have in common. Those about cookies and stored data are compared [one by one](../tests/web-platform/expected.txt). Of the others, 23,799 of 30,793 passed on 28 December 2026, and [this list](../tests/web-platform/security.txt) has the numbers for each folder. Most of what fails is for something that Hedgewren doesn't have, such as service workers, worklets, WebAssembly and stored answers (`caches`), or for something that it blocks although the standard allows it. The last column names what is missing among the rules themselves. Anyone can repeat both with `tests/web-platform/run.sh`.

| Rule | State | Tests | What is missing |
|---|---|---|---|
| Same origin, CORS | there | ours, shared | |
| Content Security Policy | there | ours (`web_rules.rs`), shared | rules for worklets and WebAssembly, which Hedgewren doesn't have. A page can't ask a frame to follow its rules (`csp` attribute). A policy in a `<meta>` element comes too late for what the engine asks for before its turn. |
| Subresource Integrity | there | shared | signatures and `Integrity-Policy` |
| Trusted Types | there | shared | |
| Clickjacking | there: `X-Frame-Options`, `frame-ancestors`, no question of the window can be answered at once | ours, shared | a hacked page process could ignore the first two for its own frames |
| Cross-site scripting | there: the four rules above, `nosniff` | shared | the Sanitizer API is new and only half there |
| Forged requests (CSRF) | there: no cookies for other websites, `SameSite`, `Sec-Fetch-*` | ours, shared | |
| Mixed content | there, and everything goes over HTTPS anyway | shared | |
| Cookies: `SameSite`, `Secure`, `HttpOnly`, name prefixes | there | ours, shared | |
| Stored data apart for each website | there | ours, shared | |
| Permissions | what would need one is off | ours | a question for each website, once there is something to ask for |
| Limits for frames (`sandbox`) | there | ours (`web_rules.rs`), shared | |
| Windows that open each other (`Cross-Origin-Opener-Policy`) | there | ours (`windows.rs`), shared | reports to the website |
| `Cross-Origin-Embedder-Policy`, `Permissions-Policy` | missing | shared, most of them fail | all of it. Shared memory and exact clocks, which the first one protects, are off. |

## The rest of the list

| What | State | What is missing |
|---|---|---|
| TLS 1.3 | there, and 1.2 for older websites. Nothing weaker exists in the program. | |
| The name of the website at the start of a connection (ECH) | hidden if the website has a key for it, and if a service with DNS over HTTPS finds the names | most websites have no key |
| Certificates | Windows and its list of authorities check them, and they have to be in public logs (Certificate Transparency). There is no way to go on in spite of an error. | |
| HTTPS only, HSTS | there, for every website | |
| Names over HTTPS | there, off at first | |
| Memory safety | Rust. `unsafe` is forbidden except in five crates of ours. | the script engine and the drawing library are C++, and so are Windows' decoders for H.264 and AAC, which run in the locked process of the page |
| ASLR, DEP, Control Flow Guard, shadow stack | there, and checked in the finished program | |
| Fuzzing | ten programs send broken input to our own code, on every change ([`fuzz`](../fuzz/README.md)) | the parts of Servo, such as its scripts and layout |
| Static analysis | clippy, on every change | |
| Known holes in packages | checked on every change | most packages were never read by anyone we trust |
| Updates | over HTTPS, newer, and checked twice against their note | a signature, an end date |
| Code signing for Windows | missing | needs a certificate that the owner has to buy |
