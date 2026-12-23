# How to make a release

GitHub builds the program, and a person signs it. So nobody who breaks into the GitHub account can send an update to people who have Hedgewren already. They could still replace the file that new people download, until Windows itself checks a certificate of ours.

## Without a key: a test version

As long as `installer/update-key.txt` doesn't exist, **Actions**, **Release**, **Run workflow** makes a draft of a test version. It installs like any other, but it never updates itself, and its start page and the release say so. Try the setup program from the draft, then publish it. Everyone who installs a test version has to install the first real one by hand, so make the key before many people use Hedgewren.

## Once: make the key

Do this on your own computer, not on GitHub and not in a cloud session.

1. Install the signing tool: `cargo install --locked rsign2@0.7.0`
2. Make the key: `rsign generate -p hedgewren.pub -s hedgewren.key`. It asks for a passphrase. Use a long one that you use nowhere else. The key is of a kind (SLH-DSA) that even a quantum computer isn't expected to break.
3. Keep `hedgewren.key` off GitHub. Put a copy of it and the passphrase in a safe place that isn't this computer. **If you lose either, no installed copy can ever be updated again.** If someone steals both, they can send updates.
4. Copy the second line of `hedgewren.pub` into `installer/update-key.txt` and open a pull request with it. That half is meant to be public.

## Every time

1. Raise `version` in `Cargo.toml` and merge that. The updater never installs a version that isn't newer.
2. On GitHub, open **Actions**, **Release**, **Run workflow**. It takes about half an hour, runs from clean files without a cache, and makes a draft with the setup program, a list of all parts (`hedgewren-parts.cdx.json`) and `update.json`.
3. Download `hedgewren-setup.exe` and `update.json` from the draft. Install it and use it for a while.
4. Check that both belong together and come from this repository:

   ```powershell
   (Get-FileHash hedgewren-setup.exe).Hash.ToLower()   # has to be the sha256 in update.json
   gh attestation verify hedgewren-setup.exe --repo adi2322222222/cadence-browser
   ```

5. Sign the note: `rsign sign -s hedgewren.key update.json`. This makes `update.json.minisig2`.
6. Add `update.json.minisig2` to the draft, and publish it as the latest release. Installed copies find it within a day.

A release that is marked as a preview isn't "the latest" for GitHub, so nobody gets it by itself. Use that to try something out.

## When a fix is urgent

The aims are in [SECURITY.md](../SECURITY.md). Mozilla publishes holes in the JavaScript engine [about every two weeks](https://www.mozilla.org/security/advisories/). [Engine patch 1](ENGINE_PATCHES.md) says how to take a newer engine.

## When a package changes

Hedgewren is built from about 930 packages by other people. Every pull request checks all of them:

- `cargo deny check` looks for known security holes, licences that don't fit, and packages from unknown places.
- `cargo vet` wants to know for every version who has read it. 172 were read by Mozilla, Google and others whose lists we use. The other 755 were already here when we began to count, and stand in `supply-chain/config.toml` as not read.

For a new version, `cargo vet` prints the command that shows what changed. If you have read that, write it down with `cargo vet certify`. If you haven't, `cargo vet add-exemption` says so honestly.

## Not solved yet

- Windows warns about the setup program, because no certificate says who made it. With Smart App Control turned on, Windows can refuse it altogether. Even with a certificate, the warning [goes away only after weeks and many installs](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation). [SignPath](https://signpath.org/terms) signs open source programs for free, but only once they are released and have some reputation.
- The person who signs trusts the build server. To check it, two builds of the same code would have to give the same file, and they don't yet.
- One person holds the key. If they are away, a fix waits.
