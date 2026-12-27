# Block lists

These lists decide what Hedgewren blocks and hides. They are the ones that [uBlock Origin](https://github.com/gorhill/uBlock) uses. They are data, not part of Hedgewren's own code, and they keep their own licence. The build script (`build.rs`) sorts them by kind and packs them into the program.

| Folder | Lists | Licence |
|---|---|---|
| `easylist` | [EasyList](https://easylist.to) blocks ads, and EasyPrivacy blocks trackers. The others count only with the preset "Strict": social networks, cookie banners, annoyances, chat, newsletters and notifications. | [GNU GPL 3 or later, or Creative Commons Attribution-ShareAlike 3.0 or later](https://easylist.to/pages/licence.html). Hedgewren uses them under the second one. |
| `ublock` | [uBlock filters](https://github.com/uBlockOrigin/uAssets): ads, privacy, harmful websites, miners, quick fixes and repairs. The two lists about annoyances count only with "Strict". | GNU GPL 3, in `ublock/LICENSE` |
| `hedgewren.txt` | Our own list. It says which trackers belong to social networks, mine coins or recognise computers. | The one of Hedgewren |

**Credit:** the EasyList authors (<https://easylist.to/>), and Raymond Hill and the other authors of uAssets. The files are unchanged.

**Version:** the copies in [uBlockOrigin/uAssets at `4bf189b54f5c`](https://github.com/uBlockOrigin/uAssets/tree/4bf189b54f5ceb9a78986c4bb5feec9f5a873685), fetched on 26 December 2026.

**Left out:**

- Peter Lowe's list, because its licence forbids commercial use.
- [The URLhaus list](https://gitlab.com/malware-filter/urlhaus-filter) of websites that spread harmful programs right now (CC0). Most of them were broken into and are repaired within days, so an old copy would warn about websites that are fine again. The browser gets it with the fresh lists, and forgets it if they are older than 14 days.
- The list against AI suggestions and the ones for phones.

To update them, replace the files with the copies from a newer commit, change the version above and the time in `MADE` (seconds since 1970), and run `cargo test -p hedgewren-blocker`. Browsers get newer copies every day without that ([LISTS.md](../../../docs/LISTS.md)); the ones here are what a new browser starts with.

## What the build script does

- `!#if` picks the parts for Chromium, because Hedgewren can't change a page before it arrives either.
- `$denyallow=a` becomes `$to=~a`, which means the same.
- A rule with `$badfilter` cancels rules in all lists.
- What a rule hides on every website goes into one style sheet. Rules that only a script can find are left out there, and count only on the websites that they name.
- A rule can't load a file or write words into a page ([why](../../../docs/LISTS.md#what-it-cant-protect-against)). Today, that leaves out five warnings on websites that pretend to belong to uBlock Origin.

- Rules with `$urlskip` go on a shelf of their own. They say where a link that goes through a counter has the address of the real page, and the browser opens that one right away. Only the lists of uBlock Origin and ours may have such rules.
- Rules with `$csp` go on a shelf, too. The page gets them as a further Content Security Policy.

Our library ([adblock-rust](https://github.com/brave/adblock-rust)) leaves out rules with options that it doesn't know, such as `$replace` and `$header`.
