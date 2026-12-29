# How to make a release

GitHub Actions builds the setup program, writes `update.json` (with the version, file size, and SHA-256), and publishes it directly to GitHub Releases over HTTPS.

## Every time

1. Raise `version` in `Cargo.toml`, write what is new into [`news.rs`](../crates/shell/src/news.rs), and merge that. The updater only installs a version that is newer, and a test fails if the version has no news. [DESIGN.md](DESIGN.md) says how to write them.
2. On GitHub, open **Actions**, **Release**, **Run workflow**. It runs from clean files without a cache, builds `hedgewren-setup.exe`, `update.json`, and `hedgewren-parts.cdx.json`, and publishes the release automatically. The tests run beside the build on another computer, and nothing is published unless all of them pass.

For Hedgewren Dev, choose the branch `dev` in step 2 (no version bump in `Cargo.toml` is needed — the workflow appends `-dev.<run_number>`). Its newest build is published directly to the [hedgewren-dev](https://github.com/hedgewren/hedgewren/releases/tag/hedgewren-dev) prerelease, which GitHub never marks as "latest", so regular Hedgewren users don't get it by accident.

Installed copies check GitHub Releases over HTTPS a second after every start and once a day, and verify the downloaded setup program's exact byte length and SHA-256 hash against `update.json`. If there is no connection yet, they try again after 10 seconds, then 20, and so on.

They load it in parts over eight connections at once ([`load.rs`](../crates/updater/src/load.rs)). On some routes to GitHub's file servers, a single connection falls to about 1 MB/s within seconds, however fast the line is. A connection that breaks goes on where it stopped.

Then they run the setup program with `/AHEAD`, while the browser stays open. That unpacks the new version into the folder `next` beside the program, which takes some seconds. The browser then starts the new program once with `--version`, because Windows and its virus scanner check a new program as a whole before its first start. On the Windows computers of GitHub that took between 0.4 and 1.3 seconds. This way it is over before someone opens the new version. When the last window closes, the browser puts it in place with a few renames ([`place.rs`](../crates/updater/src/place.rs)). If the computer was turned off before that, the next start does it. Versions before this rule start the setup program when they close and wait for it.

## When a fix is urgent

The aims are in [SECURITY.md](../SECURITY.md). Mozilla publishes holes in the JavaScript engine [about every two weeks](https://www.mozilla.org/security/advisories/). [Engine patch 1](ENGINE_PATCHES.md) says how to take a newer engine.

## When a package changes

Hedgewren is built from packages by other people. Every pull request checks all of them:

- `cargo deny check` looks for known security holes, licences that don't fit, and packages from unknown places.
- `cargo vet` tracks audits and exemptions in `supply-chain/config.toml`.

The relay for hidden windows, in the folder `relay`, is a program with packages of its own, because one of them doesn't get along with Servo. Of its about 500 packages, nobody whose lists we use has read 421. Both checks run there too: `cargo deny --manifest-path relay/Cargo.toml check` and `cargo vet --manifest-path relay/Cargo.toml`. The Tor Project publishes a new Arti about once a month, often with fixes for security holes. Take it within days, because an old one can put people at risk.

For a new version, `cargo vet` prints the command that shows what changed. If you have read that, write it down with `cargo vet certify`. If you haven't, `cargo vet add-exemption` says so honestly.

## Not solved yet

- Windows warns about the setup program, because no Authenticode certificate says who made it. With Smart App Control turned on, Windows can refuse it altogether. Even with a certificate, the warning [goes away only after weeks and many installs](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation).
- Updates trust GitHub Releases over HTTPS rather than an offline signing key. If someone gained write access to the GitHub repository, they could publish a modified release.
