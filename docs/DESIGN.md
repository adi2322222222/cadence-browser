# The look of Hedgewren

Everything that Hedgewren draws itself looks like the pictures on its start page: a few inks, printed in dots. This page says how, so that new parts fit in. It covers the window, the icon and the setup program. It doesn't cover websites, which look the way their makers want.

If you add something, put it together from [`parts.rs`](../crates/shell/src/parts.rs). Then most of this is done for you. [A test](../crates/shell/tests/design.rs) fails if a colour, a letter size or a corner is made up somewhere else.

## Five rules

1. **The picture and the window share their inks.** When the picture changes, the window goes with it.
2. **Everything is made of dots that are 2 units wide.** Icons, corners, lines and the big letters all use the same dot, on every screen.
3. **The accent means "blocked".** It is the only warm colour in the window, apart from the [birds](#the-birds), so use it for nothing else, not even for a mistake or a warning.
4. **Only the picture is loud**, and the birds that sit in it. Everything else is flat and calm. There are no shadows, gradients or see-through layers.
5. **Nothing moves by itself.** That would take processor time, and it draws the eye away from the page. What moves is an answer to a person, it is made of dots, and it is over in a moment. See [Movement](#movement).

## Colours

A person chooses one of six sets, by day or by night. Each set is one row of inks from dark to light, plus one accent. [`inks.rs`](../crates/shell/src/inks.rs) mixes all other colours from these. `look.rs` hands them out by what they are for:

| Name | Use it for |
| --- | --- |
| ground | Behind everything that isn't a page. |
| shade | Buttons, icons of websites, and what is under the pointer. |
| paper | What can be written in, menus, and the one thing in front, such as the open tab. |
| ink | Text and icons. A button that is chosen is filled with it. |
| faded | Quiet text, and the lines around fields. |
| resting | Buttons that can't be used now, and the dots of the other folios: 70% of faded. |
| picked | Behind selected text, a button that is being pressed, and the front of a folio. |
| accent | Blocked requests. |

| Set | ground | shade | paper | ink | faded | picked | accent |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Moss, day | `#D9EACE` | `#C0DBB7` | `#F7FBF2` | `#142B22` | `#2C5A47` | `#A8CBA4` | `#923E25` |
| Moss, night | `#1D3C30` | `#275140` | `#142B22` | `#EBF4DE` | `#ADCEA7` | `#416F58` | `#EFA47A` |
| Sloe, day | `#DADFF5` | `#C0C7EC` | `#F8F9FE` | `#171940` | `#353E82` | `#A8B1E1` | `#994F29` |
| Sloe, night | `#222658` | `#2F3775` | `#171940` | `#EDEFFB` | `#ACB5E3` | `#485296` | `#F8BF88` |
| Rosehip, day | `#FAD4BA` | `#F5B999` | `#FEF6ED` | `#2F153B` | `#6C2F62` | `#EB9E85` | `#1D545E` |
| Rosehip, night | `#451F4A` | `#602A5B` | `#2F153B` | `#FDE8D2` | `#EDA387` | `#873F65` | `#7DBEB4` |
| Kingfisher, day | `#CCEBE0` | `#A8DCCF` | `#F5FCF8` | `#072933` | `#0E5763` | `#89CAC0` | `#A34228` |
| Kingfisher, night | `#093A44` | `#0D4E5A` | `#072933` | `#E5F6ED` | `#8ECEC2` | `#1E6C75` | `#FBB17F` |
| Barley, day | `#F5E2B4` | `#EECE8D` | `#FDF9EB` | `#332235` | `#6E4650` | `#E2B976` | `#862A2F` |
| Barley, night | `#482F40` | `#623F4B` | `#332235` | `#FAF0CE` | `#E5BD78` | `#875A54` | `#E9886C` |
| Flint, day | `#E1E5E5` | `#CCD2D4` | `#FAFAFA` | `#1C2025` | `#454C55` | `#B7BFC3` | `#822D3D` |
| Flint, night | `#2B3036` | `#3D434C` | `#1C2025` | `#F0F3F1` | `#BBC2C6` | `#59616A` | `#E58C8F` |

Text on any of the first three has a contrast of at least 5 to 1, and tests check that for all sets. Moss by day is the look of everything that can't follow the person's choice: the app icon and the setup program.

## Letters

| Use | Letters | Size |
| --- | --- | --- |
| Name or clock on the start page, title of a whole page | Redaction 35 Bold, `title(text, 2.0)` | 57 |
| Title of a panel | Redaction 35 Bold, `title(text, 1.0)` | 28.5 |
| Name of a space, in the sidebar | Redaction 35 Bold, `printed_name()` | 28.5 |
| Heading | Atkinson Hyperlegible Next, bold, `heading()` | 14.5 |
| Everything that someone reads | Atkinson Hyperlegible Next, `body()` | 14.5 |
| Rows, such as tabs | Atkinson Hyperlegible Next, `row()` | 13.5 |
| Notes on the picture, keys | Atkinson Hyperlegible Next, `small()` | 12.5 |

Redaction is printed in dots. At its two sizes, one of its dots is exactly 1 or 2 units wide, so it has no other sizes. Use it only for words that Hedgewren or the person chooses, and never for one that a website chooses. Addresses and names of websites are always in Atkinson Hyperlegible, because it shows the difference between I, l and 1, and that is how someone notices a fake address.

## Shapes and distances

- Corners have steps in place of a curve: `CONTROL` (4) for what can be pressed, `CARD` (8) for what holds something else, `LARGE` (12) for what lies on a picture. egui draws all corners this way by itself.
- Lines are one dot wide (`LINE`). They go around what can be written in or ticked, and around menus. Buttons and rows have none. Inside a menu, a thin line keeps groups apart. Everywhere else, some room does that.
- A row is 32 high, and so is a button that is only an icon. That is enough to hit with a finger.
- In a side panel, things are 10 apart. Between two subjects there are 8 more.
- Lines of text are at most 560 wide.
- Icons are drawings of dots in [`dots.rs`](../crates/shell/src/dots.rs), at most 9 dots wide and 8 high. A new one is written down as text, with `#` for a dot.

## Parts

| Part | When |
| --- | --- |
| `side_panel` | For something about the start page that should be next to it. |
| `icon_button` | For what someone does often. It always has a name that shows under the pointer. |
| a button with words | For everything else that does something. |
| `heading` | For the name of what is below it on a page of the settings. |
| `segments` | To choose one of two to four things that one word explains. |
| `option` | To choose one of several things that need a sentence. |
| `check` | To turn one thing on or off. |
| `row` | For a list of things to go to. The one in front is paper. |
| `chip`, `note` | For a button or a text that lies on the picture. |
| `field`, `secret` | For something to type, with its name in front, such as an address or a passphrase. |
| `popup` | For what a button in the toolbar explains and can change, right below it. |
| `deletes` | For a button that deletes something nobody can bring back. It asks first. |
| `keys` | For a keyboard shortcut. |
| `menu`, `menu_item` | For what someone can do with a thing after a right click, or behind the three dots. A shortcut is at the end of the row. |
| `field_menu` | Next to every field in which someone types, for copying and pasting. |
| `file_row` | For a file: what it is on the left, and what to do with it on the right. |

What just happened without a sign of its own, such as "The image is copied", lies for four seconds over the top of the page. Nobody has to press it away, so it never has a button and never says anything that someone could miss.

Everything that can be pressed gets a line in ink when it has the keyboard, and a name for screen readers. Every change shows at once, so there is no button to save settings.

## The settings

Someone who opens the settings looks for something, so the field that finds it has the keyboard right away, and Ctrl+F gets back to it. It knows the names on all pages, other words for the same things, such as "dark mode" for Light, and all shortcuts. What fits takes the place of the page. The arrows and Enter choose, and Escape empties the field. Then the page scrolls to the right place, and a wave of dots goes over it once.

Everything new on a page of the settings also gets a line in [`settings_search.rs`](../crates/shell/src/settings_search.rs), with the words that people may use for it. A test fails if one is missing. A name above a part of a page is a `heading`, because the search can only go to what it knows.

### What takes RAM and CPU

F12 opens the page Developer. Each tab is a row, and so are the pages of an agent and Hedgewren itself. The largest is on top, with a bar in faded ink that is as long as its part of the largest one. The accent isn't there, because nothing is blocked.

- **A row that is open** is paper. Below it is what the RAM is for, in everyday words such as "Pictures", then the websites in it, and at the end the buttons that change something. Only one is open at a time.
- **The numbers change every two seconds**, and nobody has to do anything for that. That is no movement: they have no dots, and they are only there while someone looks at them. While the pointer is over the rows, they keep their places, so that nobody closes the wrong tab.
- **Say what isn't known.** What no page can explain is "Everything else", and a page that is too busy to answer is said to be busy. Nothing is an estimate.

## The sidebar

A space is a place, and the sidebar shows what that means. At its top is a view of the scene that the space has on the start page. The next space has another scene and other colours, so someone knows where they are without reading. It is there on the start page too, so the sidebar is one piece from its top to its bottom, and the large picture begins next to it.

From top to bottom, and each thing is in only one of these places:

1. **The picture and the name of the space.** The picture ends in dots that get fewer, from `dots::rise`. In a low window it makes room for the rest. The name has the menu of the space.
2. **The search bar**, if someone chose to have it here, on a card of paper with the buttons for the page. It shows whose page it is. While someone types, it grows over the page as far as the text needs.
3. **The trail**: the icons of the six websites that were opened last, with dots between them. A new one comes first, and the others keep their order, because nobody finds an icon that moves.
4. **Tabs**, on the bare ground, because they come and go. A right click shows what can be done with one. A tab that can be heard has a loudspeaker at its end, also as a bookmark in its folio. A click on it makes the tab silent, and then a line goes through it for as long as the tab stays silent. Below them are the clean pages of an agent, if it has any, under its name.
5. **What someone keeps**, on sheets of paper with a folded corner: one for the bookmarks, and one for each folio. They are at the bottom and grow upwards. A closed folio shows the icons of its first four pages, and has the edges of more sheets below it if there are more pages. While a bookmark is open, its row is also the row of its tab.
6. **New tab**, the downloads, the history and the settings.

Someone who doesn't want it turns it off in Settings, under Look. Then F9 and the button at the top bring it back for as long as it is needed, and the next start is without it again.

The wren of the app icon sits on the row of the page in front, also if that is a page of an agent. The start page is no tab, so there it sits on "New tab". It is the only wren in the window, and it never moves by itself.

An icon looks the way its website drew it. If it can't be seen on the ground, such as a black one at night, it gets a tile in ink behind it. A website without an icon gets the first letter of its name.

## Thornwall

Thornwall is the name of the shield: a wall of thorns, for the hedge that the wren lives in. Say "Thornwall" when it does something, and "the shield" for the button. The code says `shield`.

The shield is next to the address, with the number of requests that it blocked on this page, in the accent. If nothing was blocked, it is faded. If someone turned it off for the website, a line goes through it and it says "Off". Where there is little room, only the number stays.

A click opens what the number is made of: one line for each kind of request, with everyday names such as "Ads" and "Cross-site trackers", and only the kinds that this page had. Then come the well-known companies that wanted something, and the other websites that did hear about the page. Below are the two presets, which count for all websites, and one button that turns the shield off or on for this one.

Its page counts everything since the beginning. A branch goes across it, and grows a thorn in the accent for so and so many requests. Where there is no thorn yet, it has leaves. Each kind and each company has a bar whose end runs out in dots. Every number there is one of requests that never left the computer: nothing is an estimate, such as time or money, and no website that someone visited is named.

A page that is known to do harm doesn't open, and a message says why. There, "Go back" comes before "Open anyway".

## An agent at work

While an AI agent uses the browser, a card lies over the page, at the bottom in the middle. It is on the ground with a line in ink, like a menu, and always in the same place:

- **Before it starts**, the card asks. The buttons wake up after a moment, so that nobody presses one by accident who was about to click in the page.
- **While it works**, the card has the name of the program, its last three steps, and "Stop". The newest step is in ink, and older ones are faded. If the agent is in another tab, "Go there" is next to "Stop", and if it has clean pages, "Watch" is there.
- **Clean pages** are small pictures below the steps, four in a row, 48 by 30 dots each, in the four inks between paper and ink. The name of the website is under each. The line around a picture is in ink while something happens in that page, and otherwise faded. A picture changes only when its page does, and a click on it shows the page itself.
- **While someone watches a clean page**, it takes the place of their own page, in its own colours, and fills the window down to its edges, with a line in ink above it. There is never an empty strip next to it, because the page gets the size of the window. They can use it like one of their own. The row above has the robot, who is there ("You and Claude are on example.com") and what the agent does, then "Stop" and "Back to my tab". The card would say the same, so it is away. The row is as high as the one with the address, so nothing jumps on the way back.
- **A line in ink goes around its page**, an arrow of dots shows where it points, and its tab has a robot in the sidebar.

The card goes away half a minute after the last step. After a command from a terminal, it goes after five seconds, because nothing else is to come. The accent isn't in it, because nothing is blocked.

## Movement

Whatever someone does, the window answers in dots: the old picture turns into the new one, dot by dot, beginning at the pointer. The dots are 2 units wide and turn over in the order that the pictures are printed in. This is the only movement there is, apart from the [birds](#the-birds). Nothing slides, grows, bounces or fades.

| What someone does | What turns over | How long |
| --- | --- | --- |
| Types a letter or deletes one | The place of that letter | 90 ms |
| Points at something, holds it down, or gets there with the keyboard | That button or row | 130 ms |
| Clicks on something, or presses it with the keyboard | A wave of ink goes over that button or row, and what is new comes behind it | 340 ms |
| Opens or closes a menu, a tip, or anything else that lies over the page | That menu | 170 ms |
| Clicks or uses a shortcut | Everything around the page that is different now | 200 ms |
| Goes to another tab, space or page of the browser, or hides the sidebar | The whole window | 280 ms |
| Changes the colours | The whole window, but not the page | 360 ms |

- **A press has to be seen where it is.** Everything around it turns over from the pointer outwards, so right at the button that is over after two pictures. The wave has the button to itself, goes at the same speed all the way, and is there even if nothing else changes. A field has none, because the caret is its answer.
- **It never makes anyone wait.** What is new works from the first moment, also while its dots still arrive. The next click doesn't wait for the last one.
- **What follows the hand has no dots.** Scrolling, dragging and changing the width of the sidebar happen at once, or they would feel slow.
- **A website is never part of it**, except when the browser shows another page in its place.
- **A press is the ink picked**, which spreads from the pointer. On a sheet of paper, where that is already what is under the pointer, it is paper.
- **It is on from the start, and can be turned off**, in Customise and in Settings, under Look. Hedgewren doesn't ask whether animations are turned off in Windows: some computers and programs for tidying up do that without asking, and then nobody would know that there are dots.

New parts don't have to do anything for this. [`motion.rs`](../crates/shell/src/motion.rs) sees after every drawing what the person did and what came or went, and the graphics card does the rest in [`dissolve.rs`](../crates/shell/src/dissolve.rs). Something that is only painted, without a widget or an area of its own, needs one line with `motion::mark`.

While the pointer stays on the same button, or where there is none, the window isn't laid out again. [`pointer.rs`](../crates/shell/src/pointer.rs) decides that from the widgets under the pointer. So nothing may look different because of the exact place of the pointer, unless someone holds a mouse button down.

Only the parts of the window that look different are drawn again, because without a graphics card the processor has to paint every pixel. [`changes.rs`](../crates/shell/src/changes.rs) compares what the window is made of before and after. So everything has to lie on a ground that nobody can see through, or what was there before would stay.

## Pictures

The pictures show famous places and fish. They are drawn in [`tools/scenes`](../tools/scenes) as 3D scenes with light, shadow and water, and then printed in the 12 inks of a set, with 640 by 400 dots. A photo can be a model for one, but is never used itself. The upper middle stays calm, because the name and the address are there. The views in the sidebar are parts of the same pictures, with fewer dots, from `strips.py`.

The app icon is a wren in a hedge, from [`tools/icon`](../tools/icon). It has the same dots and inks.

## The birds

Rusty the bluebird and Dot the blue tit live on the start page. They stand on the two ends of the address and look at the name between them. If the search bar is in the sidebar, they stand on the lower edge of the page.

They have natural colours, which are the same in every set of inks, because someone should know them again. Each family of feathers has five inks from dark to light, and a line in the darkest ink goes around the whole bird, so that it stands out on every picture. Their dots are 2 units wide, like all others.

Like everything else, they only answer someone, and then they sit still:

| What someone does | What the birds do |
| --- | --- |
| Opens the start page | They fly in from both sides and land, within a good second. |
| Types an address | They look down at it, and with each letter one of them tilts its head. |
| Points at one | It crouches with its tail up. A tip above it says its name. |
| Clicks on one | It sings, and notes rise from its beak. |
| Clicks on it again | Rusty spins around in the air, and Dot turns a somersault. |

Nobody has to wait for them, and they never cover the name or something to press. If there is no room beside the name, they stay away. Someone can keep only one of them or none, in Customise and in Settings, under Look. If nothing may move, they sit there from the beginning.

[`birds.rs`](../crates/shell/src/birds.rs) decides what they do. Their pictures come from [`tools/birds`](../tools/birds), where both are one 3D model with different feathers. A new movement is a new row of poses in `poses.rs` there.

## Words

- Say what happens, in short sentences that someone understands who has never heard of cookies.
- A button says what it does, such as "Look now" or "Set passphrase". It keeps that name everywhere.
- Only the first word gets a capital letter. No word is all capitals.
- A message about a problem says what is wrong and what to do. It doesn't say sorry.
- Say what Hedgewren can't do as clearly as what it can.
- What someone puts pages into is a folio, and never a folder. It is an old word for a folded sheet of paper, and it leaves "folder" to the files on the computer. Only the code says `folder`.

## A new version

Each version has an entry in [`news.rs`](../crates/shell/src/news.rs), which opens once after the update. It has at most five changes, each with an icon, a few words, and one to three short sentences about what someone can do now. Leave out what nobody can see.
