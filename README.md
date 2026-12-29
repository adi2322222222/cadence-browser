# Hedgewren

A private, lightweight web browser for Windows, written in Rust on the [Servo](https://servo.org) engine. Its working name was Cadence.

> **Status: early experiment.** You can build it and look around the web with it. Pages run in a sandbox, but nobody outside this project has checked it, so don't use it for banking or important accounts.

## Install it

You need a 64-bit PC with Windows 10 (version 1809 or newer) or Windows 11.

1. [Download Hedgewren](https://github.com/hedgewren/hedgewren/releases/latest/download/hedgewren-setup.exe) and open the file.
2. Press **Install**. The browser opens by itself.

You don't need administrator rights or anything else. To remove it, open **Settings**, **Apps**, **Installed apps** in Windows.

**Windows will probably warn you**, because Hedgewren has no paid certificate yet that says who made it:

- If the browser you download with holds the file back, choose to keep it.
- If Windows says "Windows protected your PC", choose **More info**, then **Run anyway**. Do this only if you got the file from the link above.
- If Smart App Control blocks it, there is no such button. Please don't turn that protection off just to try Hedgewren.

## Goals

- **Safe:** run every website in its own locked-down process, and ship security fixes quickly.
- **Private:** block trackers, stop sites from sharing data about you, and collect nothing.
- **Fast:** load ordinary pages quickly by leaving out ads and trackers.

These are goals. The list below is what works today, and each line has a test.

## What works today

- Ads and trackers are blocked before they load, with the [same lists as uBlock Origin](crates/blocker/lists/README.md): trackers that follow you across websites, tracking pixels, trackers of social networks, cryptominers, and scripts that recognise your computer. This also holds for a tracker behind a redirect. A page that belongs to a known tracker opens only if you ask for it, and a harmful one shows a warning first.
- The empty places of ads close, and pages that wait for a blocked script get [something empty](crates/shell/tests/shield.rs) in its place. So most of them go on, and don't notice that anything is missing.
- The shield is called **Thornwall**. Next to the address it shows what was blocked on the page, which companies were turned away, and which other websites did hear about it. One click there turns it off for a website that doesn't work. [Its page](crates/shell/src/thornwall.rs) counts everything it blocked since the beginning. The numbers stay in your encrypted file, and don't say which websites you visited.
- You choose between two settings. **Standard** blocks what follows you, and pages work as usual. **Strict** also removes social buttons, cookie banners, chats and newsletters, tells websites less, and loads faster: [our test page](docs/LIMITS.md#how-fast-is-strict) like the one of a newspaper takes 0.67 seconds without the shield, 0.26 on Standard and 0.10 on Strict.
- You can choose [who finds websites](crates/engine/tests/route.rs) for you, over an encrypted connection: Quad9, Cloudflare, AdGuard or any other service with DNS over HTTPS. Then your internet provider doesn't get the names, and websites that offer it [hide theirs](docs/ENGINE_PATCHES.md#22-the-name-of-the-website-is-hidden) at the start of a connection too. Whoever finds them, a tracker can't hide behind a name of the website that you visit.
- Everything can go through a SOCKS5 or HTTP proxy. The proxy also finds the names. If it doesn't answer, nothing opens, instead of going around it. [Windows doesn't ask the internet about certificates](crates/engine/tests/route.rs) then either.
- A [hidden window](docs/LIMITS.md#a-hidden-window) connects through the Tor network, as an experiment. Websites see the address of a relay in place of yours, and `.onion` addresses open there. It knows nothing of your other windows, forgets everything when it closes, and every website gets a way of its own. [A test](crates/shell/tests/hidden.rs) checks that nothing goes around the relay. It doesn't make you anonymous.
- Websites hear that you don't want your data sold ([Global Privacy Control](https://globalprivacycontrol.org)). Another website that you go to hears at most the name of the one that you come from. All websites see the same number of processor cores and the same graphics card for almost everyone.
- Tracking codes such as `fbclid` and `utm_source` are cut out of the links you open.
- A link that goes through a counter first [opens the real page](crates/blocker/src/skip.rs) right away, if its address is inside of the link.
- A website where you never click or type [forgets you](crates/shell/src/keeper.rs) ten minutes after you leave it, and nothing of it is saved. So a tracker that sends you through its own page for a moment finds no cookie of its own the next day.
- Every website opens over HTTPS. A site that can't do that doesn't open.
- An advertiser or widget that is part of several websites can't recognise you through cookies, stored data, cached files or [open connections](crates/shell/tests/across_sites.rs). Every website gets its own, and embedded ones get no cookies at all.
- A website whose certificate is wrong doesn't open, and there is no way around it. That includes certificates that were made in secret: every one has to be [in public logs](docs/ENGINE_PATCHES.md#20-certificates-have-to-be-public), where the owner of the website can find it.
- You can save links, images and whole pages, choose where each file goes, and see all of them on one page. A website can only offer you a file, and it is saved only if you say so. Its name can't pretend to be a different kind of file, programs come with a warning, and Windows is told that the file is from the internet.
- A website can't send anything to programs on your computer or devices in your home network. It can't open their pages either, unless you say so. Some sign-ins of programs need that.
- Every website runs in its own process, and a widget inside it in another one. On Windows, each process is in a sandbox: [a test that plays a hacked page](crates/sandbox/tests/escape.rs) can't read or write files, use the network, start a program, reach the browser process, use the clipboard or draw on the screen. You can run it yourself: it is in the settings, under Thornwall, and in a terminal with `hedgewren --break-in-test | more`. It shows all 16 attacks, first without the sandbox, where they work, and then in it.
- On every change, [ten programs](fuzz/README.md) send broken messages, fonts, pages, certificates, names and block lists to Hedgewren, thousands of times in a second. The first runs found three faults, and all are repaired. [Who attacks, and what holds](docs/THREATS.md) says what else protects you, and what is missing.
- A page process gets only the cookies, stored data and pages of its own website. [A test with a hacked page next to a bank](crates/engine/tests/hacked_page.rs) checks that it can't read the bank's data or what the bank draws, change its title, address or pictures, draw over it, or read the clipboard. An advertisement can't [ask you something in the name of the page](crates/engine/tests/frames.rs) around it.
- Scripts run without the JIT, the part of a JavaScript engine that attackers use most, and without WebAssembly. Both come on for sites that you come back to, and the lightning bolt next to the address turns them on or off for [one site](crates/engine/tests/fast_scripts.rs) at once. No other site inside its pages gets them, except that hCaptcha gets WebAssembly to check whether you are a person.
- Websites don't learn the size of your screen or where your window is. A [hidden window](docs/LIMITS.md#a-hidden-window) also rounds the size of the page.
- Websites often recognise a computer by a hidden drawing and by its fonts. In Hedgewren, [the same drawing comes out the same on every computer](crates/engine/tests/same_everywhere.rs), to the last bit. Websites find only the fonts that every Windows has, so the ones that you or Office installed don't give you away.
- Websites get [what they expect today](crates/engine/tests/today.rs): they notice what is on your screen, use fonts with every weight in one file, and can encrypt by themselves, as some sign-ins and messengers do.
- You choose how it looks: a picture for the start page, one of six sets of colours, and day or night. Websites that have a night of their own follow. Rusty the bluebird and Dot the blue tit sit on the start page and answer you, or stay away if you don't want them. [The design page](docs/DESIGN.md) says how everything fits together.
- The sidebar has the icons of the websites that you opened last, your tabs, and what you keep: bookmarks, and folios, which are folders for pages. Drag tabs into them. Work and private things stay apart in spaces, and every space has a picture and colours of its own. Icons come only from websites that you open, and the list of them goes wherever your history goes.
- The search bar is above the page or in the sidebar, as you like. In the sidebar it shows whose page you see, and the whole address when you click it. You can also turn the sidebar off.
- The settings have a search field. It finds everything there, also by other words such as "dark mode" or "adblock".
- Ctrl+F finds text in a page, also across bold words and links.
- The copy buttons of websites work, but only right after you click. A website can't read what you copied unless you paste it there, and it gets only the files that you choose for it.
- What you know from other browsers is there too: a full screen, zoom, tabs that come back after you closed them, links that open behind the page, and a menu for tabs and text fields.
- You choose what Hedgewren remembers. **Everyday** works like other browsers. **Short memory** deletes your history every time, and you stay signed in. **Clean slate** deletes everything every time, also bookmarks, sign-ins and settings. [A test](crates/shell/tests/modes.rs) opens and closes the browser in each of them, lets it crash, and looks at what is left on the disk.
- Everything that stays is in encrypted files that only your Windows account can open: spaces, bookmarks, settings, history, and what websites stored. You can add a passphrase. If the file with your bookmarks is damaged, Hedgewren says so and doesn't use it.
- Hedgewren never writes down your history or what websites store while your choice doesn't keep it. If you kept it before, it is deleted when you close the browser, or at the next start if the browser was killed.
- Films and sound play in the locked process of their page, with [decoders written in Rust](crates/media/src/lib.rs), because a broken film is what attackers like best. For H.264 and AAC, Hedgewren uses the decoders of Windows in that same process, because of patents. Nothing makes noise before you click in a page. A tab that does has a loudspeaker in the sidebar, and a click on it makes the tab silent.
- The browser sends nothing by itself, with one exception: an installed copy asks GitHub for a newer version and for newer block lists at every start and once a day, unless you use a proxy. The questions about [versions](crates/updater/src/lib.rs) and [lists](crates/lists/src/web.rs) have no ID and no version in them, and you can turn them off. There are no statistics. What the search bar suggests while you type comes from your own bookmarks and history.
- It rests when there is nothing to do: a page in a minimized window or another tab stops drawing, the window draws only the parts that changed, and only the last three pages behind the Back button stay in memory. [A test](crates/shell/tests/light.rs) opens the window, measures the processor time and counts the processes on every change.
- You can see where your RAM goes: F12 opens a list with the RAM and the processor time of every tab and of Hedgewren itself, the largest first. A click on one shows what it uses the RAM for and which websites are in it, and closes it if you want.
- AI agents such as Claude can use the browser: [connect them in the settings](docs/AGENTS.md) with one press. They ask first, work in the tab that you have open, and a card shows every step, with a button that stops them. Websites know them as you. They can't see your other tabs, bookmarks, history and clipboard, and can't open anything on your computer or home network. [Tests](crates/shell/tests/agent.rs) play an agent, and a page that tries to fool it. If you turn it on, Claude can also [use clean pages from your phone](docs/AGENTS.md#from-your-phone-or-any-other-place), and never your tabs.
- Updates get ready while you browse and go in when you close the window, without a wait. A short note then says what is new. [A test](tests/update.ps1) offers an installed copy an older version, a changed one and a genuine one, and it takes only the last. [Fresh lists of ads and trackers](docs/LISTS.md) come every day in between. They can block and hide, but can't bring code or send anything away.

## What is missing

- An independent check. The sandbox and the rules around it have only our own tests.
- Signed updates. Hedgewren takes new versions from its own GitHub page over HTTPS and checks their size and SHA-256. Someone who got into that GitHub account could send every installed copy a changed one.
- Complete protection against websites that recognise your device. They still see details such as fonts, screen scaling and time zone.
- Printing, PDF files, and screen reader support for page content. Films with copy protection, as on Netflix, don't play.

[What Hedgewren can't do](docs/LIMITS.md) has the full list, including what a hacked page could still do.

## What it won't do

It can't protect your bookmarks from a harmful program that you run on your own computer, because Windows opens the file for that program too.

It won't make you anonymous, and a hidden window doesn't either. If your safety depends on anonymity, use [Tor Browser](https://www.torproject.org).

## Plan

Read the [build plan](docs/PLAN.md) for the decisions, the phases, the test each phase must pass, and the first ten tasks. Phase 0 is done: these are [its results](docs/PHASE_0_RESULTS.md).

## Build it on Windows

1. Install the tools that [Servo lists for Windows](https://book.servo.org/building/windows.html): Visual Studio 2022 with the C++ tools and ATL, the Windows SDK, and LLVM. Install Rust with [rustup](https://rustup.rs). It picks the right version by itself.
2. Run this in PowerShell, in the folder of this project. The first build takes a while (about 20 minutes on GitHub's build server).

   ```powershell
   $env:AWS_LC_SYS_PREBUILT_NASM = "1"
   $env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
   cargo run --release -- https://www.rust-lang.org
   ```

To run the tests, use `cargo test --release --workspace`. The program in `target\release` needs `libEGL.dll` and `libGLESv2.dll` next to it if you move it, and `hedgewren-relay.exe` for hidden windows. That one is a build of its own: `cargo build --release --manifest-path relay/Cargo.toml`. The [build server's steps](.github/workflows/ci.yml) show where they are.

The setup program and the updates are described in [How to make a release](docs/RELEASING.md). A copy that you build yourself doesn't look for updates.

If you change what the window shows, read [the design page](docs/DESIGN.md) first.

## Security problems

Please [report them in private](SECURITY.md).

## License

[MPL-2.0](LICENSE)
