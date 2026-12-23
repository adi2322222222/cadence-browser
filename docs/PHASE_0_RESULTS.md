# Phase 0 results: Servo works as the base

Measured on 22 December 2026 on GitHub's Windows Server 2022 build server, which has 4 processor cores and no graphics card. Your own PC will give other numbers.

**Verdict: go on.** Page processes are stable on Windows, and two small patches were enough. One check is still open: the same locked files have to build on a clean PC too.

## Pass conditions

| Condition | Result |
|---|---|
| The build server makes a working program from the locked files | Yes |
| A clean PC does the same | Not tried yet |
| 20 chosen sites open three times, and no more than one site crashes | 60 of 60 page loads, no crash |

The sites are in [`tests/sites.txt`](../tests/sites.txt). "Loaded" means that Servo finished loading the page. It doesn't mean that the page looks right. Stack Overflow, for one, answered with its "Just a moment..." check for robots.

## Numbers

| What | Result |
|---|---|
| Build from nothing | 15 to 25 minutes |
| Size of the program | 108 MB |
| Time until the window appears | about 0.1 seconds |
| Memory with one page open (rust-lang.org) | 146 MB: 125 MB for the browser, 20 MB for the page process |
| Time to close | less than 0.05 seconds |
| Page load | half of the 60 loads took about 0.5 seconds or less, the slowest took 4.8 seconds (The Guardian) |

## How far a page process can lock itself down

Every lock below holds while the 20 sites load, and nothing broke. They only work together with the JIT turned off, because a JIT has to create machine code.

- It can't start programs.
- It can't create or change machine code.
- It loads only libraries signed by Microsoft, and none from network shares.
- It has no Windows privileges, and other programs can't hook into its input.
- It can't pass untrusted fonts to the Windows kernel.
- It ends at once if it uses a wrong handle.

**A hacked page process can still** write files, open network connections and open the browser process. `crates/sandbox/tests/escape.rs` tries all of this on every change. Phase 4 has to close these three holes, and until then the browser isn't safe enough for banking. (Phase 4 has closed them since.)

## Faults we found

- **SpiderMonkey was behind on security fixes.** Patch 1 moves it from 153.8 to 153.9.
- **The browser crashed when it closed at the wrong moment on Windows.** Patch 6 fixes this.
- **A page process can wait forever if its tab closes while it is sending a picture of the page.** The browser then doesn't end either. Patch 6 fixes this on Linux and part of it on Windows. On Windows, `hedgewren --check` still froze in our test after it had opened its 20 sites and reported them. The rest comes with the sandbox in phase 4, because the cause is how pipes are passed on. The window closed normally in every test.

The patches are explained in [ENGINE_PATCHES.md](ENGINE_PATCHES.md).
