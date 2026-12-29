# Build the sandbox before claiming safety

*A build plan for "Cadence" (working name), a private Windows x64 browser on the Servo engine.*

**The verdict.** You can build a light, honest, tracker-blocking Windows browser on Servo, the web engine written mostly in Rust. You cannot build one that beats Chrome at everything, opens every site, or makes people anonymous. The biggest risk is safety: **Servo has no sandbox on Windows**. A sandbox is the locked box that stops a hacked web page from reaching your files. Today, one serious bug in the JavaScript engine could give an attacker everything your Windows account can do. The plan is to prove the risky parts first, ship a preview clearly marked "experimental, not sandboxed", then build the sandbox before using the word "safe". Speed will come from blocking ads and trackers and from Servo's own progress, not from out-running Chrome on heavy web apps.

*How sure is this? Nothing has been built or run yet. Facts about Servo come from reading its source code at one commit (22 December 2026) and its release posts. Sizes, thresholds and recommendations are judgement calls, not measurements.*

## Promises the browser can keep, and words to avoid

"Military grade" is not a standard. The closest real thing is the US government's CNSA 2.0 rules, which [apply only to national security systems](https://media.defense.gov/2022/Sep/07/2003071836/-1/-1/0/CSI_CNSA_2.0_FAQ_.PDF) and need algorithms that ordinary websites don't use. Loose claims carry legal risk too. The US regulator's case against Zoom included the charge that it [advertised 256-bit encryption but used 128-bit](https://www.federalregister.gov/documents/2020/11/13/2020-25130/zoom-video-communications-inc-analysis-to-aid-public-comment). Naming exactly what the browser does is safer and more convincing.

| Say this, once its test passes | Don't say this |
|---|---|
| "Blocks trackers and stops sites sharing data about you" | "Anonymous", "untraceable" |
| "Contacts nothing in the background except our update and block-list checks. Here is the test" | "We collect nothing" with no proof |
| "Uses post-quantum key exchange where the site supports it" | "Quantum-safe browsing" |
| "Bookmarks and settings are encrypted with XChaCha20-Poly1305" | "Military-grade encryption" |
| "Most of the engine is in a memory-safe language" | "Memory-safe browser", "unhackable" |
| "Light on articles, docs and ordinary sites" | "Faster than Chrome" |

**The limit to print on the front page:** sites can still recognise this browser. Hiding in a crowd needs a crowd, and [a trait only you have identifies you](https://www.w3.org/TR/fingerprinting-guidance/). The Tor Project [recommends against using Tor in any browser except Tor Browser](https://support.torproject.org/tor-browser/security/using-tor-with-other-browsers/). So point people whose safety depends on anonymity to Tor Browser.

## Nine decisions to lock in now

**1. Engine version: the monthly line, starting at exactly `servo = "=0.9.0"`.** Servo also has a long-term support (LTS) line that gets [security fixes only, on a best-effort basis](https://book.servo.org/embedding/lts-release.html). It sounds safer, but the published package list shows [no patch release for the current LTS line, 0.6, since it came out in September](https://index.crates.io/se/rv/servo). The line before it, 0.1, last got one on 2 October. It would also miss big gains: Servo's own Speedometer 3.1 score rose [55% between 0.6.0 and 0.9.0](https://servo.org/blog/2026/12/11/servo-0.9.0-release/). The price is a [breaking upgrade every month](https://servo.org/blog/2026/04/13/servo-0.1.0-release/). If two upgrades in a row slip, settle on the next LTS line. A new one starts every six months.

**2. Start fresh, with a tiny fork later.** A fork is your own changed copy of someone else's code. Heion is the best existing Servo browser to learn from, but it carries [about 40 linked engine commits](https://github.com/Goddv/Heion/blob/main/docs/SERVO.md) and runs [every page in one process with no sandbox](https://github.com/Goddv/Heion/blob/main/docs/PARITY.md). Building on it means inheriting both. Read it, and reuse single files where its MPL-2.0 licence is kept.

**3. Window and buttons: egui + winit, drawing through ANGLE.** egui is a Rust toolkit for buttons and text. ANGLE turns Servo's OpenGL graphics calls into ones Windows handles well. This is [the same stack Servo's demo browser uses](https://github.com/servo/servo/blob/main/ports/servoshell/Cargo.toml). Never draw the address bar with a web engine, because hostile pages target web engines. Slint is the backup if egui fails a screen-reader test.

**4. Video and audio: none in the first releases.** Servo's Windows setup pins [media library GStreamer 1.22.8](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/python/servo/platform/windows.py). A later version fixed [a bug that could let a malicious file run code](https://gstreamer.freedesktop.org/security/sa-2024-0005.html). Media comes back only in its own locked-down process, with a current GStreamer. *Changed on 29 December 2026: films and sound play without GStreamer, with decoders written in Rust, in the locked-down process of the page that shows them. Nothing of it runs in the browser process, which only mixes the sound.*

**5. JIT: off by default.** The JIT turns JavaScript into fast machine code while a page runs. In 2026, [37 of the 73 serious Firefox JavaScript-engine bugs](https://github.com/mozilla/foundation-security-advisories) counted in the research named the JIT or WebAssembly (compiled code that some web apps need). When Microsoft tested Edge without it in 2021, [most tests showed no change, slower pages lost about 17%, and one script benchmark fell by up to 58%](https://microsoftedge.github.io/edgevr/posts/Super-Duper-Secure-Mode/). WebAssembly stops working too. After the sandbox exists, let users turn the JIT on per site.

**6. Sites that don't work: an "Open in system browser" button.** Don't embed Microsoft's WebView2 as a fallback, because it [always sends some diagnostic data](https://github.com/MicrosoftDocs/edge-developer/blob/main/microsoft-edge/webview2/concepts/data-privacy.md). Expect to need the button. [Cloudflare's "are you human" check does not pass yet](https://servo.org/blog/2026/12/11/servo-0.9.0-release/), and [passkeys, DRM video and the streaming feature most video players rely on are missing](https://github.com/servo/servo/tree/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/script_bindings/webidls).

**7. Tor: not in version 1.** Servo's WebSockets (live connections used by chat and similar apps) [ignore the proxy setting and connect directly](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/net/websocket_loader.rs#L341), which would reveal the user's real address. Offer "Open in Tor Browser" instead. *Changed on 27 December 2026: patch 13 sends WebSockets through the proxy too, so there is a [hidden window](LIMITS.md#a-hidden-window) as an experiment. It is a process of its own, which refuses every connection that would go around the Tor network.*

**8. Licence: MPL-2.0 for the whole project.** It matches Servo and the ad-blocking library, and it means publishing changes to MPL files, which a public repository already does.

**9. Name: treat "Cadence" as a code name.** A chip-design company holds a [US registration for the plain word CADENCE covering software, dated 4 August 2026](https://www.trademarkelite.com/trademark/trademark-detail/99289738/CADENCE). Pick a different public name before the first release. Don't put "Servo" in it either, though [true statements such as "uses the Servo engine"](https://linuxfoundation.eu/policies/trademark-policy) look fine. This is not legal advice. *Decided on 23 December 2026: the browser is called Hedgewren.*

## Servo's AI rule makes AI-written engine patches yours forever

Servo's rules say contributions [must not include AI-generated content](https://book.servo.org/policy/ai-usage.html). That covers code, documentation and issue text, and the only exception is minimised test cases. The rule covers the patch itself, not the project it comes from. So **engine patches written with AI help can't go upstream**, and this plan assumes that is all of them. A patch a person writes entirely without AI could still be offered to Servo, which would shorten the list below. You may also report bugs if you check them yourself and write the report in your own words.

That has three costs. You re-apply and re-test every patch each month, against roughly [585 new commits](https://servo.org/blog/2026/12/11/servo-0.9.0-release/). No Servo expert reviews your security code. And the pile only grows unless you prune it. Falling behind is what ended Verso, an earlier Servo browser that [could not keep pace with limited people and money](https://github.com/versotile-org/verso/blob/main/README.md).

So the rules are: one commit per patch; put a small hook in Servo and the real logic in your own code; and delete a patch as soon as Servo ships its own version. The budget is ten patches up to version 1.0. The exceptions so far are in [the list of patches](ENGINE_PATCHES.md): number 11 gives memory back after tabs close, 12 hides what is left of ads, 13 is for a proxy and encrypted names, 14 tells websites less, 15 is for clean pages, 16 is for scripts of agents, 17 closes two holes, 18 draws icons in the colours of their page, 19 makes computers look alike, 20 wants certificates to be public, 21 keeps pages to their own rules, 22 hides the names of websites, and 23 keeps answers from pages that may not read them.

| # | Patch | Where | Phase |
|---|---|---|---|
| 1 | Newer JavaScript engine | `mozjs` package | 0 |
| 2 | Block third-party cookies, enforce SameSite | `net` | 2 |
| 3 | Block third-party storage | `constellation` | 2 |
| 4 | Download and load-error hooks | `net`, `constellation` | 2 |
| 5 | Hook for launching page processes | `constellation` | 4 |
| 6 | Safe handle passing | `ipc-channel` | 4 |
| 7 | Fonts from inside the sandbox | `fonts` | 4 |
| 8 | Check which site is asking | `net`, `storage` | 5 |
| 9 | JIT setting per page process | `constellation` | 5 |
| 10 | Split the cache by site | `net` | 2 (planned for 5) |

Patch 1 can't wait. SpiderMonkey, Servo's JavaScript engine, comes from Firefox and gets [security updates about every two weeks](https://github.com/mozilla/foundation-security-advisories/tree/main/announce/2026). Servo 0.9.0 came out two days after Mozilla's 8 December update but [requires exactly the version before it](https://index.crates.io/se/rv/servo-script). The newer engine was [already published on 9 December](https://index.crates.io/mo/zj/mozjs). Comparing the packages suggests the wrapper needs only a few changed lines, but that combination is untested.

## Architecture: untrusted pages on one side, secrets on the other

| Process | What runs there | Rights it should have |
|---|---|---|
| Browser | Window, network, cookies, storage, saved data, drawing | Normal user |
| Page (one per site per tab) | JavaScript, HTML, layout, films and sound | No files, no network, no new programs |
| Updater | Checks and installs updates | Only what installing needs |

Servo can already run pages in separate processes, but [the option is off by default](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/config/opts.rs). Turn it on always, and refuse to start without it. Network connections live in the browser process, so a page process never needs the internet. That makes a strict sandbox realistic.

Leave Servo's own sandbox switch off on Windows. The parent process [ignores it and starts a normal, unprotected child](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/constellation/sandboxing.rs#L161), and the child then [crashes on purpose](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/servo/servo.rs#L1643).

There is one lucky break. The child is your own program started again, and [your code runs before Servo's does](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/ports/servoshell/desktop/cli.rs). It should therefore be able to give up some of its own rights first, with no engine patch. Test that early.

**What needs no patch:** HTTPS-only mode, blocking requests, refusing permissions, a temporary profile, cleaning tracking codes out of links, and leaving out risky features. **What needs a patch:** cookies, storage, downloads, and the full sandbox. The cookie gap is serious. Servo sends third-party cookies, and its SameSite check, which stops one site acting as you on another, is [still a "TODO" in the code](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/net/cookie.rs#L384).

Split the code into small packages, called crates:

| Crate | Job |
|---|---|
| `core` | Tabs, settings, rules. No engine, so it builds and tests fast |
| `engine` | The only crate that talks to Servo |
| `shell` | Window, address bar, prompts |
| `blocker` | Wraps the [`adblock`](https://crates.io/crates/adblock/0.14.0) crate and its lists |
| `vault` | Encrypted bookmarks, settings, history and website data |
| `sandbox` | All Windows lock-down code |
| `updater` | Checks size and SHA-256, refuses old versions |

## The phases, in order, each with a pass/fail test

Finish each exit test before starting the next phase. Sizes compare the phases with each other. Site counts and limits are suggestions.

### Phase 0: prove the base (small)

1. Build unmodified Servo 0.9.0 inside your own small window on Windows.
2. Turn on separate page processes and turn the JIT off.
3. Apply patch 1 and check that the browser still runs.
4. Try the early sandbox experiment: have the page process drop its own rights, and list what breaks.
5. Record build time, memory, disk use and start-up time.

**Pass:** a clean PC and the build server both produce a working program from the same locked files, and 20 chosen sites each open three times with no more than one site crashing. **Fail:** page processes are unstable on Windows and small patches don't fix them. If so, stop and rethink the engine, because everything later depends on this.

### Phase 1: a thin private browser on stock Servo (medium)

1. Build tabs, address bar, back, forward and reload. A proper Stop button [arrived after 0.9.0](https://github.com/servo/servo/blob/main/components/servo/webview.rs), so it comes with the next upgrade.
2. Use a temporary profile by default. Servo 0.9.0 keeps cookies in memory when it has no profile folder, but it still writes some site data and uploaded files to the system's temporary folder and can leave them there. So give it a folder of our own, delete that when the browser closes, and delete leftovers at start-up. It is not encrypted while the browser runs, so tell users to turn on BitLocker.
3. Turn on HTTPS-only. Keep [WebRTC off](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/config/prefs.rs#L544) and turn gamepad and WebXR off.
4. Block ads and trackers through Servo's [request hook](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/servo/webview_delegate.rs#L1084), using EasyList and EasyPrivacy with [the credit their licence asks for](https://easylist.to/pages/licence.html).
5. Strip tracking codes from links. Add the "Open in system browser" button.

**Pass:** 30 minutes idle in a clean virtual machine shows zero network packets from the browser. A marker word typed into a page is not on disk after a normal exit, and is gone at the next start after a forced kill. Every request on a test list of trackers is blocked.

### Phase 2: fork Servo and close the cookie holes (medium)

1. Create the fork from the release tag. Add patches 2, 3 and 4.
2. Build the download list, an error page, and a certificate-error page with no "continue anyway" button.
3. Build the vault: bookmarks and settings encrypted, with the key protected by Windows' built-in DPAPI. Add an optional passphrase. DPAPI does not stop malware running as you, so say so.
4. Do one full monthly Servo upgrade as practice.

**Pass:** two test sites both embed a third "tracker" site, and that tracker cannot tell it is the same browser through cookies or storage. The standard SameSite web tests pass. A damaged vault file is rejected. All patches re-apply to the next Servo release and every test still passes.

### Phase 3: updates, then the first public preview (medium)

1. Choose the public name and the signing method.
2. Build the installer and automatic updates.
3. Add supply-chain checks to every build: `cargo-deny`, `cargo-audit` and `cargo-vet`. Publish a parts list with each release. Servo's lock file has [1,151 packages](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/Cargo.lock).
4. Write a security contact page and the "limits" page.

**Pass:** version N updates itself to N+1, refuses a tampered update, and refuses an older version. The Phase 1 idle test is run again: the only traffic is the update and block-list check to our own server, it carries no ID or browsing data, and a setting turns it off. In a real drill, a Mozilla engine fix reaches an installed copy within 72 hours of the advisory. **Then release the preview**, with a first-run warning: experimental, not checked by outsiders, don't use it for banking or important accounts.

### Phase 4: the Windows sandbox (very large)

*Built before phase 3, because a sandbox protects people from the first day and an installer can wait. The preview therefore comes with a sandbox.*

1. **Cheap locks.** Put page processes in a job object (a Windows container that can block new programs), at low integrity, with Windows' built-in exploit protections on.
2. **Safe handle passing.** Servo's message library makes each process [open the other with the right to copy its handles](https://github.com/servo/ipc-channel/blob/main/src/platform/windows/mod.rs). Microsoft warns that this right can lead to [full access to that process](https://learn.microsoft.com/en-us/windows/win32/procthread/process-security-and-access-rights). The browser process must do all the copying instead.
3. **The real wall.** Run pages in LPAC, Windows' most restricted app container. Then block win32k, a large part of the Windows kernel that attackers like. Expect system fonts and file uploads to break, and fix them here.

**Pass:** an attack program running inside a page process tries to read Documents, write a file, open a network connection, start a program and open the browser process. Every attempt fails, on every build. The 20 sites still work. If win32k blocking proves too hard, ship without it and say so publicly.

### Phase 5: harden, speed up, reach 1.0 (large)

1. Add patch 8. Today the browser process [hands over any site's cookies without checking who asks](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/net/resource_thread.rs#L575), so a sandboxed but hacked page could still steal logins.
2. Add patch 9. With the JIT off, also turn on the Windows rule that forbids creating new machine code. Sites could still be linked through [shared connections](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/net/http_loader.rs#L2214), a smaller leak outside the ten-patch budget. List it on the limits page.
3. Offer two presets only. Standard is everything above. Strict also bans per-site JIT and rounds the window size. Every extra switch makes users easier to tell apart. *Changed on 28 December 2026: Strict no longer rounds the size of the page, because the empty margins around every page were in the way. Only hidden windows still do.*
4. Add find-in-page, and test with the Narrator and NVDA screen readers.
5. Pay for an outside review of the sandbox and message code.

**Pass:** a forged request for another site's cookies is refused, the Phase 2 tracker test also passes through the cache, the speed targets below are met, and the review has no open serious findings. Without a paid review, don't say "audited".

**After 1.0:** a separate graphics process, Linux and macOS.

## Speed: win on blocking, measure everything else

No trustworthy late-2026 test compares Servo with Chrome on the same machine, and Servo's own automated tests [skip speed on Windows](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/.github/workflows/windows.yml). In December 2024, Servo showed content [faster than Chrome on two of three sites but about 2.8 times slower on Amazon](https://github.com/servo/servo/wiki/Servo-Benchmarking-Report-(December-2024)). Expect that pattern: quick on articles, slow on web apps.

Blocking helps both speed and privacy. In Brave's own test, its browser used [about 4.4 MB per page against Edge's 6.8 MB](https://brave.com/blog/brave-outperforms-other-browsers/), with less processor time and memory, though the main content barely appeared sooner. That is a company testing its own product on a Mac.

Measure on one fixed Windows PC, with recorded pages, against Edge on the same day. Test the version you ship, with protections on. Then switch off one protection at a time to learn what each costs.

| Measure | Target for 1.0 (suggested) | Block a release if (vs the last one) |
|---|---|---|
| Speedometer 3.1, same JIT setting | Within 3% of plain Servo | Drops more than 3% |
| First content, simple pages | No slower than Edge | 3% worse overall |
| First content, heavy pages | Within 3× of Edge | One site 8% worse |
| Data on ad-heavy pages | Below Edge | Goes above Edge |
| Memory, 10 tabs | Measure, then publish | 5% worse |
| Start-up | Measure, then publish | 5% worse |

The blocker is our own crate and not a part of Servo. The network asks it about the parts of a page, so they don't wait for the window. That belongs to patch 4, so it costs no patch of its own.

Try the cheap experiments first. Servo's release build is [tuned for small size, not speed](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/Cargo.toml), so test the speed setting. Leave developer tools out, which made [promise-heavy scripts 2 to 3 times faster](https://github.com/servo/servo/releases/tag/v0.9.0). Keep only 3 to 5 old pages per tab instead of [up to 20 each way](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/constellation/constellation.rs). Don't turn on incremental garbage collection to hide pauses, because Servo's code says [the safety part isn't correct yet](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/script/runtime/script_runtime.rs#L800).

## Shipping: direct download, two signatures, fast fixes

**The Microsoft Store is closed to this browser.** Its rules require [Chromium or Gecko](https://learn.microsoft.com/en-us/windows/apps/publish/store-policies) for any web browser. So offer a direct download, signed so Windows can show who made it.

| Signing option | Cost | Catch |
|---|---|---|
| [Azure Artifact Signing](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) | About $10 a month | Individuals in the USA and Canada only |
| [Certum open source](https://shop.certum.eu/open-source-code-signing-on-simplysign.html) | €49 | Shows a real person's name |
| [Standard (OV) certificate](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) | $150–300 a year | Key must sit in special hardware |
| [SignPath Foundation](https://signpath.org/terms) | Free | Needs an existing release and reputation |

Pick Azure if you qualify, otherwise Certum, and check first that you are comfortable with the name it shows. New apps still trigger a warning until they gain [hundreds of clean installs](https://github.com/MicrosoftDocs/windows-dev-docs/blob/docs/hub/apps/package-and-deploy/smartscreen-reputation.md).

The plan was to sign updates with a second key, kept away from the build server, so one stolen key isn't enough. Since 27 December 2026, updates [aren't signed](RELEASING.md#not-solved-yet). Aim to ship a fix within 24 hours if a bug is already being used in attacks, 72 hours for serious JavaScript-engine bugs, and 7 days for other serious bugs. **If you can't keep that pace, don't offer the browser to people at real risk.**

On EU law, 2026 guidance says an individual who [doesn't make money from a project](https://github.com/orcwg/cra-hub/blob/main/faq/projects/scope.md) falls outside the Cyber Resilience Act, and [a donation link is fine](https://github.com/orcwg/cra-hub/blob/main/faq/projects/monetizing.md). Charging money makes you the "manufacturer": reporting duties already apply, and the full rules start on [11 December 2027](https://digital-strategy.ec.europa.eu/en/factpages/cyber-resilience-act-implementation). Get advice before selling it or taking search-engine deals.

## Risks, and what to do when they show up

| Risk | Warning sign | Response |
|---|---|---|
| Sandbox is too hard | Phase 4 step 2 stalls | Stay "experimental", or reuse Chromium's sandbox code |
| Can't keep up with Servo | Two upgrades missed | Settle on the next LTS, drop patches |
| Late security fixes | 72-hour drill fails | Pause new features and downloads |
| Unreviewed AI-written security code | A protection has no test | No claim without a test that fails when it is removed |
| Too many broken sites | System-browser button used constantly in your own testing | Narrow the pitch to reading and docs |
| Only one person can release | You are away when a fix lands | Find a second trusted release holder |
| Name dispute | A legal letter | Rename before launch |

## The first ten tasks

1. Add an MPL-2.0 licence, a README saying "experimental, not safe yet", a security contact and the threat model (who the browser protects against, and who it doesn't).
2. Install the [Windows build tools Servo lists](https://book.servo.org/building/windows.html): Rust, Visual Studio 2022 C++ tools with ATL, the Windows SDK and LLVM. A PC with 32 GB of memory and 150 GB free is an estimate, not an official minimum.
3. Create the project with the crates above. Add `servo = "=0.9.0"` with default features off, then turn on only `aws-lc-rs`, `bundled`, `clipboard`, `harfrust` (the text shaper, without which Servo does not build), `multiprocess`, `js_jit` and `no-wgl` from [Servo's feature list](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/servo/Cargo.toml). This leaves out developer tools, WebGL and media. SubtleCrypto, a web encryption feature some sites need, came later, once its [RSA timing weakness](https://servo.org/blog/2026/07/31/june-in-servo/) was fixed in [`rsa` 0.10.0](https://rustsec.org/advisories/RUSTSEC-2023-0071.html). Keeping `js_jit` lets you compare the JIT on and off with a setting.
4. Copy Servo's [`codegen-units = 16` setting for `servo-script`](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/Cargo.toml), or debug builds may fail on Windows.
5. Get one page showing, starting from Servo's [`winit_minimal` example](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/servo/examples/winit_minimal.rs).
6. Turn on separate page processes, copying the start-up code in Servo's [multiprocess test](https://github.com/servo/servo/blob/99f833b3f33d87f8e33fe4ae5a1bdbd9d012e779/components/servo/tests/multiprocess.rs). Make the browser refuse to run without them.
7. Set up automatic builds on GitHub's [free Windows runner for public repositories](https://github.com/github/docs/blob/main/data/reusables/actions/supported-github-runners.md), with locked versions and `cargo-deny`.
8. Move to the 9 December JavaScript engine through a small patched `mozjs`, and write down each step. That is the first draft of your emergency-fix routine.
9. Pick the 20 test sites. Script the crash test and record the first numbers, with the JIT on and off.
10. Run the sandbox experiment from Phase 0 and publish what breaks.

## What nobody knows yet

No reliable published answer turned up for these, so measure them: whether page processes stay stable on Windows, how much memory they add, what turning the JIT off costs in today's Servo, how long a build takes on your PC (Heion says [about an hour](https://github.com/Goddv/Heion) the first time), how many everyday sites work, and how far a page process can lock itself down without patches. Tasks 5 to 10 give a first answer to every one of them.

The order matters more than the feature list. Several people have already built a Servo browser window. None of those checked in this research has a sandbox for web pages on Windows, and that gap is what would make this project worth using. If Phase 0 passes, keep going. If it fails, you will have found out before spending effort on the parts that look like progress.
