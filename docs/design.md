# Desktop design

The desktop app follows the Wii U Menu's light system interface: white rounded channels, cyan selection
outlines, a pale dotted workspace and a bottom navigation bar. The Download Management screen guides the
beveled control faces, white inset highlights, gray lower edges, cyan title strip and dimmed dialog
backdrop. Labels, icons and page content belong to the utility, and each workspace keeps its own data
layout inside this shell. It is a recreation, not a copy: the app ships no Nintendo artwork, fonts or
sounds, and its timings are not measured from the console.

The visual references are the Wii U Menu and system screens shown in Nintendo's
[operations manual](https://www.nintendo.com/eu/media/downloads/support_1/wii_u_3/WiiU_OperationsManual_EN.pdf).
Channel icons are drawn in code for the utility's own functions.

The code is in `crates/toolkit/src`: `theme.rs` (colors, fonts), `widgets.rs` (buttons, segments,
panels, tooltips, fields, empty states) and `scrollbar.rs`.

## Palette and type

| Role | Light | Dark |
|---|---|---|
| Workspace | `#f7fafb` to `#eaf1f3` | `#1d262a` to `#12181b` |
| Panels and controls | `#ffffff` | `#232d32` |
| Hover surface | `#e4f6fb` | `#1e3e48` |
| Primary text | `#34434a` | `#cbd7db` |
| Secondary text | `#586a71` | `#9cafb6` |
| Selection outline | `#35b6d1` | `#3fc0db` |
| Active text | `#0089aa` | `#4fcbe6` |
| Primary action fill | `#1e9dbb` to `#0a7896` | `#1e9dbb` to `#0a7896` |
| Connected | `#2fa866` | `#4cc283` |
| Errors | `#a92f38` | `#ec6f77` |

The dark theme keeps the same layout and cyan accents on charcoal surfaces. Settings offers Light,
Dark and System, which follows the desktop's appearance and switches when it changes.

The cyan roles (selection, active text, hover, header strip and primary action) take the accent chosen
in Settings: cyan, blue, indigo, purple, pink, red, orange or green. Each accent turns the cyan shades
above to its own hue and keeps their lightness, so contrast stays the same.

Geist is the interface font and Geist Mono the fixed-width font for memory, logs and registers, using
its 0.6 em advance for aligned columns. Both are bundled in `crates/toolkit/assets/fonts/` under the SIL
Open Font License 1.1, in Regular, Medium and Bold. If they fail to load, the app uses system fonts and
prints a diagnostic on stderr. A user-supplied `CafeStd.ttf` can replace the interface font
([toolkit.md](toolkit.md#settings)); it does not change the data font or the console crash
screen's Spleen font.

Body text is 15 px and secondary text 13 px at the default Large text size. Settings' Text size moves
both 1 px down (Standard) or up (Larger). Titles, dialogs, the dock and the fixed-width data font keep
their sizes, since lists of data rows have fixed heights.

## Navigation and motion

Home uses a three-column grid for Dashboard, Launch, Terminal, Inspect, Files and History. The same six
areas stay visible in a labeled dock. Launch groups New run and Run results; Inspect groups Memory and
Monitor; History groups Crash report, Crashes, Sessions and Console archive. The selected subview is
remembered while switching areas. Escape returns to the grid, Ctrl+1 through Ctrl+6 select an area,
Ctrl+Tab cycles its subviews, and Ctrl+, opens Settings. The header's connection button opens a menu with
recent consoles, Change console, Disconnect and Open dashboard. Change console opens the console picker
with a Back button, which Escape also triggers, that returns to the console it left.

Confirmations use a rounded white dialog above a dimmed backdrop. Pointer input and workspace shortcuts
below it are blocked while it is open. Escape or Enter cancels; only the dialog's explicit action button
confirms. The dialog fades and moves in over 180 ms while its backdrop fades in.

Workspace transitions fade and move 12 px over 180 ms with cubic easing. Panels that open, the console
menu, notices and the compact switch between a list and its detail fade and move 6 px over the same time.
An Off/On switch's thumb slides to its new side over the same time.
Turning Animations off in Settings skips them all and replaces the connection ring with a static
indicator. There is no continuous decorative animation.

## Controls

Each view has at most one primary action, drawn with a filled cyan face and white text, such as Connect,
Launch a program, Run and wait, Read, Browse SD card, Open crash log or Jump to latest. Other actions keep
the white beveled face. A control's raised edge is a hard 2 px lower edge, not a blurred shadow, and a
dimmed control loses it and sits flat. Hover and press change colour without changing the edge.

Choices between pages or subviews use a segmented control: a sunken track whose selected item is a
raised white segment. It is used for the Launch and Inspect subviews, History pages, Files storage
locations, Monitor graph metrics, performance pages and frame budgets, Crash's parsed and raw
views, Run results' artifacts and the Terminal's time column. Off/On settings use a switch with the same
track, whose raised thumb slides to the chosen side. Filter chips stay chips.

A button that opens a panel or switches a mode on, such as Filters, Run options or Compare, is drawn
pressed in while it is on. The selected row of a list keeps an accent outline, so it stays distinct from
the row under the pointer. Panels and cards share one surface (`widgets::Card`): a rounded white face with
an edge and a low shadow. Text fields match the 32-pixel button height.

The header's connection button shows a status dot (green connected, amber connecting or reconnecting,
red crashed, gray disconnected), the state, then the address. Every workspace starts at the same left
edge, and keeps 4 px below its content so the shadows of controls along the bottom edge are not clipped.

Dashboard shows its Console, Console controls, Agent details and Capture activity panels in two columns,
which stack when a column would be narrower than 360 pixels. Run results and History switch from
side-by-side lists and details to a list first, with a back button in the detail view, at compact
widths. Launch keeps its actions outside the scrolling form, and at widths of 1000 pixels or less its
status panel stacks below the form. Home and the dock fit an 800 by 600 window. Settings spans the window like the other
workspaces. Opened from the console picker, it is the same page, with Back in place of Home and no dock in the
bottom bar.

Notices have a Dismiss action. Controls that need a connection, captured bytes or a saved snapshot are
dimmed until they can act, and a dimmed button does not react to the pointer. Files has write controls only on the SD card, the one location the agent writes to.

The empty state of a view is one sentence over the middle of the whole tab, so it sits in the same place
on every tab, and the controls under it keep working. GPUI has no scrollbar, so `scrollbar.rs` draws one
over the right edge of every scrollable area whose content is taller than it: a thumb at low opacity,
wider on hover, that can be dragged, with a click in the track moving it there.

Log rows show the time, the origin tag, the subsystem (as wide as its text) and the message, in the
console's ANSI colors. A row that does not fit ends in an ellipsis, and the full text shows on hover.
Warnings use the value tint and errors the error color.

## Self-review checklist

Check every change to the desktop app against this list before opening a pull request, in both themes
and at a compact window size. Fix what fails, or say in the pull request why it stays.

1. **Surface and depth.** Borders, shadows, bevels, gloss and corner radii match across every
   interactive element: buttons, toggles, segmented controls, chips and panels. Use the shared widgets in
   `widgets.rs` instead of styling a control by hand, and do not mix flat controls with beveled ones.
2. **Layout rhythm.** Sibling panels and sections share alignment, padding and column structure, such as
   labels and descriptions on the left and controls on the right. Workspaces start at the same left edge.
3. **State clarity.** Active, selected, hover and disabled states are obvious without reading the
   label: toggles show a clear thumb and accent fill, selected segments and tabs carry clear visual
   weight, and controls that cannot act are dimmed.
4. **Navigation.** Back, close and primary actions sit where users expect them: back and close at the
   top of the view, one primary action per view, and Escape doing the same as Back.
5. **Motion.** State changes use the app's eased transitions ([Navigation and motion](#navigation-and-motion))
   instead of abrupt snaps or linear fades, and turning Animations off in Settings skips them.
6. **Text.** Labels, messages and descriptions follow [Writing](#writing).

## Writing

Interface text states what happened or what to do, in plain sentences.

- The app does not talk about itself in the third person. Write "Waiting for the IOSU agent", not "The
  toolkit is waiting for the IOSU agent".
- One sentence per idea. Split two clauses joined by a semicolon into two sentences.
- Contrast a value with what it is not ("elapsed time, not CPU use") only when a reader would otherwise
  take it for that. Do not add reassurance or explain why the app works the way it does.
- Keep the subject of a sentence. "Reconnecting once the agent is running again" reads better than
  "Reconnects once the agent is running again", and a short sentence beats a stack of nouns.

## Rendering

GPUI does not hint glyphs on Linux, so the app raises its grayscale text contrast from 1.0 to 2.5, which
sharpens small dark text on light surfaces. Setting `ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST` overrides it.

The dotted backdrop is rasterized into a cache rounded up to 256 physical pixels in each dimension.
Small resizes reuse the same image without stretching the pattern; growing past the cache or changing the
display scale rebuilds it. Icon line geometry is cached once per icon. Files, Terminal and Memory render
only the visible fixed-height rows of their lists.

## Sound

The app plays short cues through one native audio output that opens at startup and stays open until the
app closes. Hovering a channel or dock tool plays a navigation cue; opening a workspace, going back,
opening a dialog, connecting and starting the app have their own cues, and a waiting loop plays while
the app connects. Cues mix, so a new one does not cut off an earlier one, and a bounded worker queue keeps
playback off the UI thread. Turning Interface sounds off stops playback and drops queued cues.

The app ships no console sounds. With the user's own WAV files ([toolkit.md](toolkit.md#settings))
it plays those; missing short cues use quiet generated tones, and the waiting loop stays silent.

| Action | Menu sound file |
|---|---|
| Navigate | `SE_CMN_SELECT_DPD.wav` |
| Confirm | `SE_CMN_DECIDE_2.wav` |
| Back | `SE_CMN_CANCEL_2.wav` |
| Startup | `SE_MEN_CUBE_APPEAR.wav` |
| Open dialog | `SE_MEN_DIALOG_PRESENT.wav` |
| Connected | `SE_CMN_FINISH_2.wav` |
| Waiting for connection | `SE_CMN_WAITING.wav` |

The theme is not pixel-exact or sound-exact, because matching the original font metrics, artwork,
recordings and timings would need the original assets and a direct comparison against captures.

## Console crash screen

The crash screen that the agent draws on the TV and GamePad (`console/agent/render.c`) follows the console's
own error screens rather than the toolkit: white text on black in the console's font, with grey for what
matters less. The kind of crash is at the top, with the cause and the place in one line below it. Under them
the stack trace, or the log, stands beside the registers, with a thin line between them. The special registers, `pc` first, are above `r0` to `r31`. The first program
frame sits on a grey band. The line at the bottom has the program's facts on the left and what POWER and
EJECT do on the right. The IOSU fault screen has the same frame.

The font is `CafeStd.ttf`, read from where Cafe OS keeps it in memory for every program, so the toolkit does
not contain it. Without it the screen uses Spleen 8x16, which the agent has built in, with doubled pixels on a 1080 line display.
`scripts/preview-crash-screen.sh` renders the screen on the PC at 1080, 720 and 480 lines
([building.md](building.md#previewing-the-crash-screen)).
