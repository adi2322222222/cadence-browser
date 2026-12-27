# How to make a release

GitHub builds the program, and a person signs it. So nobody who breaks into the GitHub account can send an update to people who have Hedgewren already. They could still replace the file that new people download, until Windows itself checks a certificate of ours.

## Two builds

- **Hedgewren** is for everyone. It is built from the main branch, which gets only work that was tried out.
- **Hedgewren Dev** has the newest work. It is built from the branch `dev`: merge a pull request into it to try that out, and merge the main branch into it after every release. It has its own name, icon, data and updates, so it can be installed next to Hedgewren and can't harm its bookmarks. Its versions have a name such as 0.0.3-dev.12.

[`edition.rs`](../crates/core/src/edition.rs) has the names. The same key signs both. The signed note says which one it is about, so neither can turn into the other.

## Without a key: a test version

As long as `installer/update-key.txt` doesn't exist, **Actions**, **Release**, **Run workflow** makes a draft of a test version. It installs like any other, but it never updates itself, and its start page and the release say so. Try the setup program from the draft, then publish it. Everyone who installs a test version has to install the first real one by hand, so make the key before many people use Hedgewren.

## Once: make the key

Do this on your own computer, not on GitHub and not in a cloud session.

1. In the folder of this repository, run `installer/make-key.ps1`. The key is of a kind (SLH-DSA) that even a quantum computer isn't expected to break. The script makes a random passphrase for it, and only your Windows account on this computer can open that.
2. Run `installer/copy-key.ps1 -To E:\` with the letter of a USB stick, and keep the stick where nobody else gets it. **If your computer breaks and there is no copy, no installed Hedgewren can ever be updated again.** Whoever has the stick, or gets a harmful program onto your computer, can sign updates. To use the copy on another computer, make a new `passphrase.locked` there with `Save-Passphrase` from `installer/signer.ps1`.
3. Open a pull request with `installer/update-key.txt`, which the script wrote. That half is meant to be public.

## Every time

1. Raise `version` in `Cargo.toml`, write what is new into [`news.rs`](../crates/shell/src/news.rs), and merge that. The updater never installs a version that isn't newer, and a test fails if the version has no news. [DESIGN.md](DESIGN.md) says how to write them.
2. On GitHub, open **Actions**, **Release**, **Run workflow**. It takes about half an hour, runs from clean files without a cache, and makes a draft with the setup program, a list of all parts (`hedgewren-parts.cdx.json`) and `update.json`.
3. Download `hedgewren-setup.exe` from the draft, install it and use it for a while.
4. Run `installer/publish.ps1`. It checks that the files belong together and that the release workflow of this repository made them. Then it signs the note and publishes the draft. Installed copies find it at their next start, or within a day.

For Hedgewren Dev, there is no step 1. Choose the branch `dev` in step 2, and run `installer/publish.ps1 -Dev` in step 4. Its newest version is always in the release [hedgewren-dev](https://github.com/adi2322222222/cadence-browser/releases/tag/hedgewren-dev), which GitHub never calls "the latest", so nobody gets it by accident.

## When a fix is urgent

The aims are in [SECURITY.md](../SECURITY.md). Mozilla publishes holes in the JavaScript engine [about every two weeks](https://www.mozilla.org/security/advisories/). [Engine patch 1](ENGINE_PATCHES.md) says how to take a newer engine.

## When a package changes

Hedgewren is built from about 930 packages by other people. Every pull request checks all of them:

- `cargo deny check` looks for known security holes, licences that don't fit, and packages from unknown places.
- `cargo vet` wants to know for every version who has read it. 172 were read by Mozilla, Google and others whose lists we use. The other 755 were already here when we began to count, and stand in `supply-chain/config.toml` as not read.

The relay for hidden windows, in the folder `relay`, is a program with packages of its own, because one of them doesn't get along with Servo. Of its about 500 packages, nobody whose lists we use has read 421. Both checks run there too: `cargo deny --manifest-path relay/Cargo.toml check` and `cargo vet --manifest-path relay/Cargo.toml`. The Tor Project publishes a new Arti about once a month, often with fixes for security holes. Take it within days, because an old one can put people at risk.

For a new version, `cargo vet` prints the command that shows what changed. If you have read that, write it down with `cargo vet certify`. If you haven't, `cargo vet add-exemption` says so honestly.

## Not solved yet

- Windows warns about the setup program, because no certificate says who made it. With Smart App Control turned on, Windows can refuse it altogether. Even with a certificate, the warning [goes away only after weeks and many installs](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation). [SignPath](https://signpath.org/terms) signs open source programs for free, but only once they are released and have some reputation.
- The person who signs trusts the build server. To check it, two builds of the same code would have to give the same file, and they don't yet.
- One person holds the key. If they are away, a fix waits.
