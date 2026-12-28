# Security

## You found a security hole

Please report it with **[Report a vulnerability](https://github.com/adi2322222222/cadence-browser/security/advisories/new)**. Only the people who work on Hedgewren can read that. Don't write about it in a public issue before there is a fix.

Tell us what you did, what happened, and which version you used. It is in the settings, under "Updates". A page or a few lines of code that show the problem help most. The [break-in test](crates/sandbox/src/break_in/windows.rs) in the settings is a good place to begin: add an attack to it that works.

This is a small project without a budget, so there is no reward and nobody on call. We aim for:

| | Time |
|---|---|
| A first answer | 3 days |
| A fix for a hole that is already used in attacks | 1 day after we know about it |
| A fix for a serious hole in the JavaScript engine | 3 days |
| A fix for another serious hole | 7 days |

Only the newest version gets fixes.

## What counts

- A page that reads or changes something of another website, of your computer or of the browser.
- A way out of the sandbox, or something in it that should be locked and isn't.
- A blocked tracker that gets through, a cookie that goes where it shouldn't, or something that is still on the disk after closing.
- A page that speaks to an AI agent as if it were Hedgewren, an agent that starts without a yes although it should ask, or one that gets at another tab, the bookmarks, the history or the clipboard of the person. An AI that believes the text of a page is a known limit.
- An update that isn't ours and gets installed.

[What Hedgewren can't do](docs/LIMITS.md) lists what we know already. If you can make one of those worse than it says there, we want to hear about it.

A hole in [Servo](https://github.com/servo/servo/security) or in [Firefox's JavaScript engine](https://www.mozilla.org/security/) should go to them first, because it affects more people than ours. Please tell us too.
