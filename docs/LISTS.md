# Fresh block lists

Ads and trackers move to new addresses all the time. So the browser gets the lists of uBlock Origin and EasyList fresh every day, without a new version of Hedgewren. The lists that come with it are what it starts with.

## Where they come from

1. Every day, [a job on GitHub](../.github/workflows/lists.yml) takes the lists from [uAssets](https://github.com/uBlockOrigin/uAssets), where the makers of uBlock Origin keep them.
2. It checks them: every list is there and not far off its old size, the rules load, the known trackers in [`unwanted.txt`](../crates/blocker/tests/unwanted.txt) are still blocked (8 of 10 at least), and nothing in [`wanted.txt`](../crates/blocker/tests/wanted.txt) is.
3. It puts them into the release [`lists`](https://github.com/adi2322222222/cadence-browser/releases/tag/lists): `lists.json.gz` with the lists and `lists.json` with their time, size and SHA-256. That release is never "the latest", so no browser takes it for a new version.

GitHub runs a daily job only from the main branch, and stops it after 60 days without any change to the repository. A change to the lists or to the checks also publishes right away.

## What the browser does

At every start, and once a day, it reads the note. If the lists are newer than its own, it downloads them, checks the size and SHA-256, makes its rules from them and checks them the same way as the job. Only then it uses them, and keeps them in its folder for the next start. Pages that are open keep what they got. If anything is wrong, it keeps the lists it had.

It asks only while new versions are allowed (Settings, Updates), never through a proxy, and only if it was built for a release and installed by the setup program. The request says nothing about the person or the computer.

## What it can't protect against

New versions of Hedgewren are signed with a key that is on the maker's computer, not on GitHub ([RELEASING.md](RELEASING.md)). The lists can't be, because nobody is there every day to sign them. Whoever controls the repository on GitHub could hand out lists that block what you need, hide parts of pages or change what a page does with the [scripts built into the blocker](../crates/blocker/src/scripts.js). Lists can't bring code of their own, and can't get out of the page they are used on.
