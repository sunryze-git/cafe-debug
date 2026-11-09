# Design

How the toolkit looks and reads. The crash screen (`agent/render.c`) set the style; the desktop app
follows it, so the console and the PC feel like one tool. Cute, calm and readable: a friendly face on
serious data.

## Colours

The crash screen's colours, used by name everywhere; no other colours except the origin tints below.

| Name | Value | Use |
|---|---|---|
| background top | `#332552` | window background, top of a vertical gradient |
| background bottom | `#1a132e` | window background, bottom |
| panel | `#3d2f63` | panels, fields, rows on hover (lighter or darker steps of it for depth) |
| ink | `#2b1f45` | lines and the cat's features; text on light surfaces |
| cat | `#ffdcb0` | the cat; the program's own things |
| nose | `#ff8fab` | errors, the crashed state, destructive buttons |
| title | `#fff3f7` | titles |
| text | `#f1eaff` | body text and data |
| muted | `#b6a6d8` | labels, secondary data, system frames |
| heading | `#ff9eb8` | panel headings, the selected tab |
| value | `#ffd86e` | what matters most on a view: the crash's address, the highlighted frame, warnings |

## The cat

The crash screen's cat is the app's face, shown in the top bar and in empty states, with the state
of the console on it:

| State | Cat |
|---|---|
| connected | content: closed curved eyes, a small smile |
| connecting | curious: round eyes, ears up |
| disconnected | asleep: closed eyes, a small "z" |
| the console crashed | sad, as on the crash screen |

Empty views show the cat with one plain sentence ("No crash since the agent started").

## Type

- Interface text in a rounded sans serif; data (addresses, hex, logs, registers) in Spleen, the crash
  screen's font, so numbers line up and look the same on both screens.
- Three sizes: title, body, small. Hierarchy comes from size and colour, not from boxes.

## Shapes and layout

- Panels with rounded corners (the crash screen's radius scaled to the app), no borders, separated by
  space. Fields and buttons are rounded too.
- One thing per view, its most important fact at the top, as the crash screen puts the title and the
  address first.
- Lists never cut content silently: long lines end in "..." with the full text on hover, long lists
  say how many more there are.
- Motion only where it informs: a state change in the top bar, a new log line.

## Words

Plain and direct, as the crash screen's text: "Invalid memory access", "Crash #286", "Address
0x000003a4 (null + 0x3a4)". No exclamation marks, no filler, nothing that explains itself twice.
Buttons say what they do ("Restart", "Read"). Numbers are lowercase hexadecimal with `0x`.

## Log origins

Each log line is marked by where it came from, with a small tag in a tint that stays in the palette:

| Origin | Tag | Tint |
|---|---|---|
| PowerPC (Cafe OS, its uptime written `00;00;57;992`) | `PPC` | muted |
| IOSU (its uptime written `00:00:58:350`) | `IOSU` | heading |
| an Aroma module (`[(M) name]`) | the module's name | `#b8e6c8` mint |
| the program's own log (UDP) | `program` | cat |
| the toolkit | `toolkit` | value |

Warnings use `value`, errors `nose`.
