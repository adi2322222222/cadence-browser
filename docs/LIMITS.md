# What Hedgewren can't do

A browser that hides its weak spots gives you a false sense of safety. These are the ones we know of in the current version. What it does well is in the [README](../README.md#what-works-today).

## Nobody outside has checked it

The sandbox and the code that decides what a page may do have tests, but no independent expert has reviewed them. Servo, the engine underneath, is young, and its makers don't promise that it is safe to browse with. There is no release yet, so a copy that you built yourself gets no security fixes by itself.

Don't use Hedgewren for banking or important accounts for now.

## You are not anonymous

- **Internet address:** every website sees it. Use [Tor Browser](https://www.torproject.org) if your safety depends on being anonymous, or a VPN if you only want to hide the address from websites.
- **Names of websites:** Windows looks them up, usually without encryption. Your internet provider or the owner of the network can see which websites you visit, but not what you read there.
- **Your device looks special:** a website can ask for the time zone, the language, the number of processor cores, the scaling of the screen, the installed fonts, the size of the page, and how a drawing comes out. Together they can point to you. Strict only rounds the size of the page. Hedgewren also tells websites that it runs on Servo, and few people use that.
- **Shared connections:** two websites that load something from the same company can use one connection to it. The company could tell that both visits are yours. Cookies, stored data and cached files are separate for every website, so they don't give this away.
- **Forms:** a new cookie without a `SameSite` rule goes along for two minutes when another website sends you to its owner with a form. The web standard allows that, and some sign-ins need it.
- **Updates:** an installed copy asks GitHub for a newer version at every start and once a day, so GitHub sees your internet address and that you use Hedgewren. You can turn that off, but then security holes stay open until you update by hand.
- **Trackers that no list knows:** Hedgewren blocks what is on EasyList and EasyPrivacy. A website can also pass on by itself what you do there.

## What a hacked page can still do

A page that has taken over its own process is locked in, but it can:

- crash the whole browser,
- send requests to any website, without your cookies there,
- see and change everything on its own website, and in tabs of it that it opened or that opened it,
- swap a single picture or font in another tab,
- if it is an advertisement inside another page: change the title and the icon of that tab, and read what you paste there within five seconds.

The browser process draws the pages and reads the fonts they bring along. A mistake there could let a hacked page out of the sandbox. Bigger browsers do this work in one more locked-down process.

There is no sandbox on Linux. We only use Linux for testing.

**Faster scripts:** a website that you use on three different days gets the JIT and WebAssembly, the parts that attackers use most. If someone breaks into such a website, they have more to work with. The sandbox stays on. The lightning bolt next to the address turns them on or off for a website at once, and Strict keeps them off everywhere. A page that is already open keeps its setting until it loads again.

## Devices at home and at work

If a name led to the internet and later leads to a device in your network, for example because you joined the network of your office, it doesn't open until you restart Hedgewren. Without this rule, a website could lead its own name to one of your devices and send something there.

## AI agents

An [AI agent that you allow](AGENTS.md) works in your window, and websites know it as you. **It can see and do whatever you can where you are signed in**, for example read your e-mails. A website can try to talk it into something. Hedgewren marks what comes from a website and leaves out most of what a person wouldn't see, but no AI resists every trick. What protects you is that it asks before it starts, that you see every step and can stop it, and that it can't reach your other tabs, bookmarks, history, clipboard or home network. What it knows from elsewhere, such as your files, it could still give away: opening an address is enough for that.

## What Hedgewren deletes

- **Files that you saved** stay where you put them, whatever you choose. Hedgewren forgets the list of them when you close it.
- **What you copied** stays in the clipboard of the computer until you copy something else.
- **Short memory** deletes the list of pages that you visited, but websites that you used can still have cookies here. Someone who can open Hedgewren on your computer sees where you are signed in.
- **Deleted files** can sometimes be found on a disk with special tools. The ones of Hedgewren are encrypted. In Clean slate, the key is deleted too, but the same tools might find it, and then only your Windows account or your passphrase protects the rest.
- **Two windows at once:** if you start Hedgewren twice and use the same website in both, what the last one saved counts.
- **Windows and others** keep notes of their own, for example about which names of websites it looked up, and your internet provider can too.
- **Sign-ins that end with the browser** end with it in every choice, as in other browsers. The website decides that.

## Your own computer

A harmful program that you run can read your bookmarks, settings, history and sign-ins, because Windows opens the encrypted files for every program of yours. A passphrase helps only while Hedgewren is closed. Such a program can also change Hedgewren itself, because it is installed in your own folder. Files that you download stay on the disk, and Hedgewren doesn't scan them for viruses.

## What doesn't work yet

- **Screen readers** can read the buttons and menus of Hedgewren, but not the pages. If you need one, you can't use Hedgewren yet.
- **Video and sound**, 3D graphics (WebGL), video calls, and web apps that work offline.
- **Encryption by websites themselves** (`crypto.subtle`). Some sign-ins, password managers and messengers need it.
- **Printing**, showing PDF files, dragging files into a page, and the sign-in window that some company websites and routers use.
- **Copying more than text**: the copy buttons of websites copy plain text, without bold words or pictures. You can copy a picture with a right click.
- **Saving a page** saves its text and what it is made of in one file, but not its pictures.
- **A download that breaks off** starts from the beginning when you try again.
- **Going back** more than three pages loads the page again, so text that you typed there is gone. Keeping more pages would need a process for each website.
- **Find in page** doesn't search frames of other websites. A page can notice which match is selected, so it can guess what you look for.
- **A page process that is killed** leaves its page frozen until you reload it.

If a page doesn't work, "Open in system browser" in the menu at the end of the toolbar opens it in your usual browser. The protections of Hedgewren don't apply there.

## Found another one?

Please [report a security hole in private](../SECURITY.md). Anything else is welcome as an [issue](https://github.com/adi2322222222/cadence-browser/issues).
