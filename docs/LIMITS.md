# What Hedgewren can't do

A browser that hides its weak spots gives you a false sense of safety. These are the ones we know of in the current version. What it does well is in the [README](../README.md#what-works-today).

## Nobody outside has checked it

The sandbox and the code that decides what a page may do have tests, but no independent expert has reviewed them. Servo, the engine underneath, is young, and its makers don't promise that it is safe to browse with. There is no release yet, so a copy that you built yourself gets no security fixes by itself.

Don't use Hedgewren for banking or important accounts for now.

## You are not anonymous

- **Internet address:** every website sees it. Use [Tor Browser](https://www.torproject.org) if your safety depends on being anonymous, or a VPN or a proxy if you only want to hide the address from websites. A [hidden window](#a-hidden-window) also hides only your address: websites can still tell that it is the same browser.
- **Names of websites:** Windows looks them up, usually without encryption, unless you choose a service under Connection in the settings. Then websites that offer it also hide their name at the start of a connection, for example many that are behind Cloudflare. For all others, your internet provider or the owner of the network still sees that name, and always the addresses of the computers that you connect to. They don't see what you read there.
- **Your device looks special:** a website can ask for the time zone, the language, the scaling of the screen, the size of the page, and whether you chose day or night. Together they can point to you. The size of the page is the real size of your window, also with Strict. Only a hidden window rounds it. Hedgewren also tells websites that it runs on Servo, and few people use that.
- **Fonts:** websites find only the ones that every Windows has, and your own fonts don't show up on pages. A few characters of rare languages can still be missing or look different, which tells a website what kind of Windows you have.
- **The number of processor cores** that pages see comes from a script that runs before the ones of the page. An empty frame that has just been made or a background worker still tells the truth, and a page that looks closely may find out that there is something.
- **Forms:** a new cookie without a `SameSite` rule goes along for two minutes when another website sends you to its owner with a form. The web standard allows that, and some sign-ins need it.
- **Updates:** an installed copy asks GitHub for a newer version and newer block lists at every start and once a day, so GitHub sees your internet address and that you use Hedgewren. You can turn that off, but then security holes stay open until you update by hand, and the lists stay as they are.
- **New versions aren't signed.** Hedgewren takes them only from its own GitHub page over HTTPS, and only if their size and SHA-256 fit the note next to them. That doesn't help if someone gets into Hedgewren's GitHub, because they could change both, and every copy that updates itself would install their program.
- **Trackers that no list knows:** Hedgewren blocks what is on [its lists](../crates/blocker/lists/README.md), and they are a day old at best, and as old as your version of Hedgewren if it doesn't ask for new ones. A website can also pass on by itself what you do there.

## Ads that can still show up

Fresh lists come every day, and nobody signs them. With a changed list, someone could block websites you need, hide or move parts of pages, or stop them from working. They couldn't run a program or a script of their own, write something on a page, or learn what is on it ([LISTS.md](LISTS.md)). New rules that need more than that work only from the next version of Hedgewren on.

Hedgewren has the lists of uBlock Origin, but not everything that uBlock Origin does with them:

- **Ads that come with the page itself**, for example inside the film of a video website or in the same file as the text, can't be cut out.
- **Rules that hide something because of what is inside it** work only where a list names the website.
- **After a redirect** from one name of a website to another one, such as from `example.com` to `www.example.com`, rules that are only for the second name are missing on that page.
- **An empty frame** can stay where an ad was.

If a page doesn't work, turn the shield off for it: click the shield next to the address. Then its ads and trackers load too, but websites are still kept apart.

## A proxy and a service for names

- **You trust someone else instead.** The service that finds names knows every website that you visit, and so does the owner of a proxy. Nobody on the way to an HTTP or SOCKS5 proxy is kept from reading your password for it.
- **Devices at home** never go through the proxy, and your computer finds them itself.
- **Behind a proxy, Hedgewren can't check where a name leads**, because the proxy finds it. A website could use that to reach a device in the network of the proxy, but not in yours.
- **Updates wait** while a proxy is on, because the question about them would go around it. Turn it off now and then, or security holes stay open.
- **What is open stays open:** after a change, a connection that a page keeps open goes on until the page loads again.
- **Revoked certificates:** if a website lost its certificate to a thief, its owner can revoke it. Behind a proxy, Hedgewren doesn't notice that. Windows could find out, but it would ask around the proxy.

## A hidden window

A hidden window connects through the [Tor network](https://www.torproject.org) with [Arti](https://arti.torproject.org), the library that the Tor Project writes in Rust. It is an experiment. Hedgewren isn't made or endorsed by the Tor Project, and "Tor" is a trademark of The Tor Project.

- **It doesn't make you anonymous.** Tor Browser hides you among many people whose browsers all look the same. Few people use Hedgewren, so a website can recognise it again, also in a new hidden window. If your safety depends on not being recognised, use [Tor Browser](https://www.torproject.org).
- **Your internet provider can see that you use Tor**, but not which websites you open. There is no way around a network that blocks Tor yet.
- **The last relay on the way can read what isn't encrypted.** So every website still has to encrypt its connection, apart from `.onion` addresses, which Tor encrypts itself.
- **Which relays it uses stays on your disk**, in the folder `relay`, whatever you chose under Privacy. That is safer than new ones every time, but it shows that somebody used a hidden window. The websites are not in there.
- **A widget of another website inside of an `.onion` page** can find out the name of that page.
- **Files that you save stay.** If another program opens them, that one goes to the internet directly. So a hidden window only shows where they are.
- **The program that connects isn't locked in like a page is.** It is written in Rust and knows no pages, and nobody can use it without a password that is new every time.
- **Only a stand-in was tested so far.** [A test](../crates/shell/tests/hidden.rs) puts itself in the place of the Tor network and checks that nothing goes around it. Nobody has recorded yet what leaves a real PC.

## How fast is Strict

Strict is faster because it loads less. On our test page like the one of a newspaper, with 22 scripts of others that take 80 ms to arrive and 25 ms to run, a page takes 0.67 seconds without the shield, 0.26 on Standard and 0.10 on Strict (Linux build computer, 26 December 2026). A page with nothing to block takes about 6 ms longer on Strict, and each page process needs about 10 MB more, because the rules are longer.

## What a hacked page can still do

A page that has taken over its own process is locked in, but it can:

- crash the whole browser,
- send requests to any website, without your cookies there,
- see and change everything on its own website, and in tabs of it that it opened or that opened it,
- if it is an advertisement inside another page: read what you paste there within five seconds.

The browser process draws the pages with the fonts that they bring along. It cleans each font first, but a mistake in that or in the drawing could let a hacked page out of the sandbox. Bigger browsers do this work in one more locked-down process.

The [break-in test](../crates/sandbox/src/break_in.rs) in the settings, under Thornwall, tries 16 attacks from inside of a page process. That none of them works doesn't show that no other one can.

There is no sandbox on Linux. We only use Linux for testing.

**Faster scripts:** a website that you come back to gets the JIT and WebAssembly, the parts that attackers use most. Coming back means that you clicked or typed something there, and half an hour later or more you open it again from Hedgewren or click there again. If a link on another website brings you back, the first page still runs without them. If someone breaks into such a website, they have more to work with. The sandbox stays on. The lightning bolt next to the address turns them on or off for a website at once, and under Protection in the settings you can keep them off until you do that. A page that is already open keeps its setting until it loads again.

There is one exception. When a website asks hCaptcha whether you are a person, as Claude does when you sign in, the small page of hCaptcha gets WebAssembly, on websites that you never visited before too. Without it, the check takes so long that the website gives up. So whoever breaks into hCaptcha has more to work with on every website that uses it. Its page still has a process of its own in the sandbox, and it gets no JIT. If you turn faster scripts off for the website, or under Protection for all, hCaptcha loses this too.

## Devices at home and at work

If a name led to the internet and later leads to a device in your network, for example because you joined the network of your office, it doesn't open until you restart Hedgewren. Without this rule, a website could lead its own name to one of your devices and send something there.

## AI agents

An [AI agent that you allow](AGENTS.md) works in your window, and websites know it as you. **It can see and do whatever you can where you are signed in**, for example read your e-mails. A website can try to talk it into something. Hedgewren marks what comes from a website and leaves out most of what a person wouldn't see, but no AI resists every trick. What protects you is that it asks before it starts, that you see every step and can stop it, and that it can't reach your other tabs, bookmarks, history, clipboard or home network. What it knows from elsewhere, such as your files, it could still give away: opening an address is enough for that. It can also run scripts in a page, in your tabs only after you saw them and said yes. A script can read what is in the page, also a password that is filled in, but it can't send anything to a website that the page didn't use before.

**From your phone:** you can let [Claude use Hedgewren from somewhere else](AGENTS.md#from-your-phone-or-any-other-place). This is off until you turn it on. Your computer then has an address on the internet that anyone can find. Nobody gets in there without a code from your window and your Allow. The websites that such an agent opens see the internet address of your home, and what it reads there goes to the company behind the AI. Whoever has your Claude account can use it too, until you turn it off.

## What Hedgewren deletes

- **Files that you saved** stay where you put them, whatever you choose. Hedgewren forgets the list of them when you close it.
- **What you copied** stays in the clipboard of the computer until you copy something else.
- **Short memory** deletes the list of pages that you visited, but websites that you used can still have cookies here. Someone who can open Hedgewren on your computer sees where you are signed in.
- **Websites where you only read** lose their cookies and stored data ten minutes after their last tab closes. They count as used, and keep them, once you click or press a key there. A tracker can still recognise you within these ten minutes, and if it gets you to click on its page.
- **Deleted files** can sometimes be found on a disk with special tools. The ones of Hedgewren are encrypted. In Clean slate, the key is deleted too, but the same tools might find it, and then only your Windows account or your passphrase protects the rest.
- **Two windows at once:** if you start Hedgewren twice and use the same website in both, what the last one saved counts.
- **Windows and others** keep notes of their own, for example about which names of websites it looked up, and your internet provider can too.
- **Sign-ins that end with the browser** end with it in every choice, as in other browsers. The website decides that.

## Your own computer

A harmful program that you run can read your bookmarks, settings, history and sign-ins, because Windows opens the encrypted files for every program of yours. A passphrase helps only while Hedgewren is closed. Such a program can also change Hedgewren itself, because it is installed in your own folder. Files that you download stay on the disk, and Hedgewren doesn't scan them for viruses.

## Tabs that sleep

After 5 minutes out of sight, a tab gives back its memory. When you come back, its page loads again and scrolls to where you were. You can turn that off under Look in the settings.

- **What a page only had in its own memory is lost**, for example a game that doesn't save. Pages in which you typed or changed something stay awake.
- **A chat or a mailbox can't tell you about something new** while its tab sleeps. It shows it when you come back.
- **Without internet**, the page can't load again until you are back online.

## What doesn't work yet

- **Icons and drawings** that are part of a page look right, also at night, with a few gaps. Style sheets don't reach the parts that an icon takes from another drawing with `<use>`, only their own attributes count there. The parts of a drawing don't move or turn if only a style sheet or an `<animate>` says so. A shape that comes from a `<mask>` in the page isn't cut out, so you see everything. An icon file that doesn't say how big it is can be too small or too big. Borders cut to a picture (`mask-border`) don't work. An icon that `<use>` takes from another file (`icons.svg#name`) is missing. So is one with a width in percent in a row that is only as wide as what is in it. A drawing inside of it can't be another SVG file, or a picture of more than a million points. Of the page's own boxes inside of a drawing (`<foreignObject>`), you only see empty ones with a colour or a gradient, so labels in some charts are missing.
- **Some looks** are missing: lines between columns, vertical writing, numbers that a style sheet counts (`counter()`), and lists that snap into place while you scroll.
- **AVIF pictures** stay empty. Styles that ask how the box around them looks (`@container style(...)`) have no effect. Those that ask for its size work.
- **Screen readers** can read the buttons and menus of Hedgewren, but not the pages. If you need one, you can't use Hedgewren yet.
- **Films with copy protection**, as on Netflix or Spotify. They need a closed program from Google, Microsoft or Apple.
- **Some films**: those in HEVC (H.265), as many phones record them, and very old formats such as AVI and FLV. MP4 and WebM files with H.264, VP8, VP9 or AV1 play, and so do MP3, AAC, Opus, Vorbis, FLAC and WAV. For now, H.264 and AAC only play if you build Hedgewren yourself. The versions that you can download leave them out because of patents, until they use the decoders of Windows. Many websites have their films in no other form. Live programs (HLS) play only where the website brings its own player.
- **Large films need a fast processor**, because the graphics card doesn't help yet. If it can't keep up, pictures are left out and the sound goes on. Colours in HDR look flat, and there is only stereo.
- **3D graphics (WebGL)**, video calls, and web apps that work offline.
- **Printing**, showing PDF files, dragging files into a page, and the sign-in window that some company websites and routers use.
- **Copying more than text**: the copy buttons of websites copy plain text, without bold words or pictures. You can copy a picture with a right click.
- **Saving a page** saves its text and what it is made of in one file, but not its pictures.
- **A download that breaks off** starts from the beginning when you try again.
- **Going back** more than three pages loads the page again, so text that you typed there is gone. Keeping more pages would need a process for each website.
- **Find in page** doesn't search frames of other websites. A page can notice which match is selected, so it can guess what you look for.
- **A page process that is killed** leaves its page frozen until you reload it.

If a page doesn't work, "Open in system browser" in the menu at the end of the toolbar opens it in your usual browser. The protections of Hedgewren don't apply there.

## Found another one?

Please [report a security hole in private](../SECURITY.md). Anything else is welcome as an [issue](https://github.com/hedgewren/hedgewren/issues).
