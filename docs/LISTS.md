# Fresh block lists

Ads and trackers move to new addresses all the time. So the browser gets the lists of uBlock Origin and EasyList fresh every day, without a new version of Hedgewren. The lists that come with it are what it starts with.

## Where they come from

1. Every day, [a job on GitHub](../.github/workflows/lists.yml) takes the lists from [uAssets](https://github.com/uBlockOrigin/uAssets), where the makers of uBlock Origin keep them.
2. It checks them: every list is there and not far off its old size, the rules load, the known trackers in [`unwanted.txt`](../crates/blocker/tests/unwanted.txt) are still blocked (8 of 10 at least), and nothing in [`wanted.txt`](../crates/blocker/tests/wanted.txt) is.
3. It adds the websites that spread harmful programs right now, from [URLhaus](https://urlhaus.abuse.ch), if that list looks right. The browser forgets them after 14 days, because most of them are repaired by then.
4. It adds [Chrome's list of public logs](https://chromium.googlesource.com/chromium/src/+/main/components/certificate_transparency/data/log_list.json). With it, the browser [checks that certificates are public](ENGINE_PATCHES.md#20-certificates-have-to-be-public).
5. It puts them into the release [`lists`](https://github.com/hedgewren/hedgewren/releases/tag/lists): `lists.json.gz` with the lists and `lists.json` with their time, size and SHA-256. That release is never "the latest", so no browser takes it for a new version.

GitHub runs a daily job only from the main branch, and stops it after 60 days without any change to the repository. A change to the lists or to the checks also publishes right away.

## What the browser does

At every start, and once a day, it reads the note. If the lists are newer than its own, it downloads them, checks the size and SHA-256, makes its rules from them and checks them the same way as the job. Only then it uses them, and keeps them in its folder for the next start. Pages that are open keep what they got. If anything is wrong, it keeps the lists it had.

It asks only while new versions are allowed (Settings, Updates), never through a proxy, and only if it was built for a release and installed by the setup program. The request says nothing about the person or the computer.

## What it can't protect against

Nobody signs the lists, and nobody reads them before they go out. A bad rule can come from the makers of a list, or from someone who got into Hedgewren's GitHub. (They could do worse there, because [new versions aren't signed either](RELEASING.md#not-solved-yet).) Such lists could block what you need, hide or move parts of pages, or stop them from working with the [scripts built into the blocker](../crates/blocker/src/scripts.js).

A bad list of logs could let a certificate through that isn't public, or stop websites from opening.

More than that isn't possible, because the browser leaves out every rule that could do it. [Tests](../crates/blocker/src/lib.rs) give it lists with such rules:

- **No code:** some built-in scripts can put any text into a page, which is as good as code of their own. New rules for them don't count, only the ones that came with the browser. So a new rule of this kind from uBlock Origin works from the next version on.
- **Nothing gets out:** a rule for the look of a page can't load a picture or another file. With that, it could tell someone what is on the page, letter by letter. And a rule that forbids a page something with a policy can't name an address that gets a report about it.
- **No words:** a rule for the look of a page can't write something on it, such as "Your account is locked, call this number".
- **No other page:** a rule can open the address that is inside of a link instead of the link. It can't make up an address.
- **Only this page:** a list can't get out of the page it is used on, or reach files and programs.
