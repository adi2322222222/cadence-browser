# The look of Hedgewren

Everything that Hedgewren draws itself looks like the pictures on its start page: a few inks, printed in dots. This page says how, so that new parts fit in. It covers the window, the icon and the setup program. It doesn't cover websites, which look the way their makers want.

If you add something, put it together from [`parts.rs`](../crates/shell/src/parts.rs). Then most of this is done for you. [A test](../crates/shell/tests/design.rs) fails if a colour, a letter size or a corner is made up somewhere else.

## Five rules

1. **The picture and the window share their inks.** When the picture changes, the window goes with it.
2. **Everything is made of dots that are 2 units wide.** Icons, corners, lines and the big letters all use the same dot, on every screen.
3. **The accent means "blocked".** It is the only warm colour in the window, so use it for nothing else, not even for a mistake or a warning.
4. **Only the picture is loud.** Everything else is flat and calm. There are no shadows, gradients or see-through layers.
5. **Nothing moves by itself.** That would take processor time, and it draws the eye away from the page.

## Colours

A person chooses one of six sets, by day or by night. Each set is one row of inks from dark to light, plus one accent. [`inks.rs`](../crates/shell/src/inks.rs) mixes all other colours from these. `look.rs` hands them out by what they are for:

| Name | Use it for |
| --- | --- |
| ground | Behind everything that isn't a page. |
| shade | Buttons, icons of websites, and what is under the pointer. |
| paper | What can be written in, menus, and the one thing in front, such as the open tab. |
| ink | Text and icons. A button that is chosen is filled with it. |
| faded | Quiet text, and the lines around fields. |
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
| Heading | Atkinson Hyperlegible Next, bold, `heading()` | 14.5 |
| Everything that someone reads | Atkinson Hyperlegible Next, `body()` | 14.5 |
| Rows, such as tabs | Atkinson Hyperlegible Next, `row()` | 13.5 |
| Notes on the picture, keys | Atkinson Hyperlegible Next, `small()` | 12.5 |

Redaction is printed in dots. At its two sizes, one of its dots is exactly 1 or 2 units wide, so it has no other sizes. Use it only for words that Hedgewren chooses. Addresses and names of websites are always in Atkinson Hyperlegible, because it shows the difference between I, l and 1, and that is how someone notices a fake address.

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
| `segments` | To choose one of two to four things that one word explains. |
| `option` | To choose one of several things that need a sentence. |
| `check` | To turn one thing on or off. |
| `row` | For a list of things to go to. The one in front is paper. |
| `chip`, `note` | For a button or a text that lies on the picture. |
| `secret` | For a passphrase. |
| `deletes` | For a button that deletes something nobody can bring back. It asks first. |
| `keys` | For a keyboard shortcut. |

A place where nothing is yet has a veil of a few dots in shade, from `dots::veil`.

Everything that can be pressed gets a line in ink when it has the keyboard, and a name for screen readers. Every change shows at once, so there is no button to save settings.

## The sidebar

From top to bottom, and each thing is in only one of these places:

1. **The search bar**, if someone chose to have it here. It shows whose page it is. While someone types, it grows over the page as far as the text needs.
2. **Websites that were opened last**, as six icons at most. A new one comes first, and the others keep their order, because nobody finds an icon that moves.
3. **What someone keeps in this space**: bookmarks, and then folios. While a bookmark is open, its row is also the row of its tab.
4. **Tabs**, below a line and the button for a new one. The start page is no tab, so that button stands for it.

## Pictures

The pictures show famous places and fish. They are drawn in [`tools/scenes`](../tools/scenes) as 3D scenes with light, shadow and water, and then printed in the 12 inks of a set, with 640 by 400 dots. A photo can be a model for one, but is never used itself. The upper middle stays calm, because the name and the address are there.

The app icon is a wren in a hedge, from [`tools/icon`](../tools/icon). It has the same dots and inks.

## Words

- Say what happens, in short sentences that someone understands who has never heard of cookies.
- A button says what it does, such as "Look now" or "Set passphrase". It keeps that name everywhere.
- Only the first word gets a capital letter. No word is all capitals.
- A message about a problem says what is wrong and what to do. It doesn't say sorry.
- Say what Hedgewren can't do as clearly as what it can.
- What someone puts pages into is a folio, and never a folder. It is an old word for a folded sheet of paper, and it leaves "folder" to the files on the computer. Only the code says `folder`.

## A new version

Each version has an entry in [`news.rs`](../crates/shell/src/news.rs), which opens once after the update. It has at most five changes, each with an icon, a few words, and one to three short sentences about what someone can do now. Leave out what nobody can see.
