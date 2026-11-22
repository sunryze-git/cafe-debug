# Desktop design

The desktop follows the Wii U Menu's light system interface: white rounded channels, cyan selection
outlines, a pale dotted workspace and a bottom navigation bar. The supplied Download Management
reference guides the beveled control faces, white inset highlights, gray lower edges, cyan title
strip and dimmed dialog backdrop. Labels, iconography and page content belong to the utility. Utility workspaces keep their data
layouts inside this shell. This is a recreation, not an exact copy: the local research files contain
no bundled original menu artwork or sound bank, and no measured console animation timings.
The per-user setup now has a separately acquired CafeStd.ttf loaded as `nintendo_NTLG-DB_002`.

The visual references are the Wii U Menu and system interfaces shown in Nintendo's
[operations manual](https://www.nintendo.com/eu/media/downloads/support_1/wii_u_3/WiiU_OperationsManual_EN.pdf).
Channel icons are drawn in code for the utility's own functions.

## Palette and type

| Role | Color |
|---|---|
| Workspace | `#f7fafb` to `#eaf1f3` |
| Panels and controls | `#ffffff` |
| Hover surface | `#e4f6fb` |
| Primary text | `#34434a` |
| Secondary text | `#697b82` |
| Selection outline | `#35b6d1` |
| Active text | `#0089aa` |
| Primary action fill | `#1e9dbb` to `#0a7896` |
| Connected | `#2fa866` |
| Errors | `#a92f38` |

Geist is the bundled interface fallback. Geist Mono remains the fixed-width font for memory, logs
and registers, using its 0.6 em advance for aligned columns. Both are bundled under SIL OFL 1.1.
A local system font can replace the interface fallback; it does not change the data font or the
console crash screen's Spleen fonts.

## Navigation and motion

Home uses a three-column grid for Dashboard, Launch, Terminal, Inspect, Files and History. The same
six areas stay visible in a labeled dock. Launch groups New run and Run results; Inspect groups
Memory and Monitor; History groups Crash report, Crashes, Sessions and Console archive. The selected
subview is remembered while switching areas. Escape or Home
returns to the grid. Ctrl+1 through Ctrl+6 select an area, Ctrl+Tab cycles its subviews, and Ctrl+,
opens Settings. Sound, motion, system assets and folder preferences live in Settings. The header's
connection summary links to Console's connection editor.

The restart confirmation uses a rounded white dialog above a dimmed backdrop. Underlying pointer
input and workspace shortcuts are blocked while it is open. Escape or Enter cancels; the explicit
Restart console button sends the restart request. Its appearance fades and moves over 160 ms.

Workspace transitions fade and move 12 px over 180 ms with cubic easing. These timings are a
recreation. Motion: off bypasses the animation. There is no continuous decorative animation.
Sound and motion preferences persist with the existing desktop settings.

## Local system assets and sound

Import system assets opens a folder picker for the supported files below. The importer checks file
sizes and SFNT/RIFF structure before copying into the asset directory. It skips identical files and
refuses to overwrite different existing files. A disk error can leave a partial import; its message
identifies the failed file and earlier completed copies. Format checks do not establish Nintendo
asset provenance. Imported sounds apply to subsequent cues; imported fonts apply after relaunch.
Original assets were not supplied during the reference pass. The desktop now discovers locally
extracted menu sounds in `build/system-sounds/wiiu-menu/named/` when running from this checkout.

Set `WIIU_UI_ASSETS` to a directory containing a locally extracted `CafeStd.ttf` and WAV cues named
`navigate.wav`, `confirm.wav`, `back.wav` and `startup.wav`, or the named menu sounds listed below.
The app also checks `system-ui` in its application data directory, normally `~/.local/share/wiiu-debug/system-ui`.
Restart the desktop after adding a font. A uniquely registered font family is selected automatically;
`WIIU_UI_FONT_FAMILY` can select a family when the font registers several. Invalid or ambiguous
fonts leave the bundled interface font active. The UI reports whether a local font was selected.

Supplied WAVs are decoded locally and mixed through one persistent native audio output. The
output opens at app startup and stays active through idle periods, console selection and mute until
the app closes. Missing short cues use quiet generated tones, not Nintendo recordings. Hovering a channel or dock tool
plays a navigation cue; opening a workspace, returning to the grid and starting the app have
separate cues. The Sound tooltip reports which short cues are available. Sound: off stops active
playback and discards queued cues while keeping the output open. A bounded worker queue keeps
playback off the UI thread. Cues and the waiting loop share the same output; the waiting loop
runs during connection attempts.
Generated WAVs are cached separately under `ui-audio-cache` in the application data directory.

| Action | Local menu sound |
|---|---|
| Navigate | `SE_CMN_SELECT_DPD.wav` |
| Confirm | `SE_CMN_DECIDE_2.wav` |
| Back | `SE_CMN_CANCEL_2.wav` |
| Startup | `SE_MEN_CUBE_APPEAR.wav` |
| Open dialog | `SE_MEN_DIALOG_PRESENT.wav` |
| Connected | `SE_CMN_FINISH_2.wav` |
| Waiting for connection | `SE_CMN_WAITING.wav` |

The importer accepts these seven named WAVs. Missing short cues use generated tones;
the waiting loop stays silent when its file is missing. Original recordings are not bundled.

The current theme cannot be called pixel-exact or sound-exact. Matching original font metrics,
artwork, recordings and timings requires original assets and a direct comparison against captures.

## UI cleanup, 2026-11-14

Console contains connection diagnostics, status refresh, capture activity and console controls.
Logs displays system and program logs. Settings contains appearance, sound, motion and folders.
Notices have a Dismiss action.

Files presents named storage locations with read-only browsing and downloads. The modification checkbox
is disabled because upload, rename and delete are not implemented. Memory separates reading and paging
from inspection actions, and dims actions that need a connection, captured bytes or a saved snapshot.
Hardware labels LED preview actions and their duration, and shows available metrics without an empty
temperature card. Launch labels identify the settings used by Run and wait.

The cleanup was checked with a loopback mock at 1380×860 and 1000×720, including navigation and saved
screenshots. Evidence is under `build/ui-cleanup/gui/`. These are host UI checks, not console validation.

Console groups Reset console, Power off and Update agent in a Console controls panel. Confirmations
name the connected console and explain the action. Start Wii Mode needs its launcher and an idle toolkit, otherwise it stays disabled.
Update status distinguishes a different build, installation awaiting reset and an active matching
build. An unconfirmed installer blocks power controls until the user has checked the console.

The dotted backdrop is rasterized into a cache rounded up to 256 physical pixels in each dimension.
Small resizes reuse the same image without stretching the pattern. Growth beyond the cache or a
display-scale change rebuilds it; drawing clips the image to the viewport. Icon line geometry is
cached once per icon instead of allocating point vectors during every paint. Dialog and workspace
animation durations, easing and reduced-motion behavior are unchanged. This avoids rebuilding thousands of dot quads on each animation frame.

Files renders only the visible fixed-height rows, matching the virtual lists used by Terminal and
Memory. Loading more entries preserves the scroll position; opening another folder returns to its
first row. Wheel distance is unchanged.

The navigation refresh keeps Launch actions outside the scrolling form. At widths of 1000 pixels
or less, its status panel stacks below the form; idle status uses less space than an active run.
Home and the labeled dock fit the checked 800×600 layout. Navigation, grouped tabs, workspace
restoration, settings and normal close were checked with a loopback agent. Screenshots and the
resize workload are under `build/navigation-refresh/`. The resize workload uses a software-rendered
Xvfb session and does not establish native GPU frame rates.

## Controls refresh, 2026-11-15

Each view has at most one primary action, drawn with a filled cyan face and white text: Connect,
Launch a program, Run and wait, Read, Browse SD card, Open crash log and Jump to latest. Other
actions keep the white beveled face.

Choices between pages or subviews use a segmented control: a sunken track whose selected item is a
raised white segment. It replaces action-styled buttons for the Launch and Inspect subviews, History
pages, Files storage locations, Hardware graph metrics and Performance pages and frame budgets.
Filter chips are unchanged.

The header's connection button shows a status dot (green connected, amber connecting or
reconnecting, red crashed, gray disconnected), the state, then the address. Logs, Memory, Crash
report and History no longer add their own inner padding, so every workspace starts at the same
left edge. Console shows capture activity as tiles and keeps its panels clear of the scrollbar.

Checked with the loopback mock at 1380×860, 1000×720 and 800×600. These are host UI checks, not
console validation.

## Areas and monitor, 2026-11-15

Console is now Dashboard and always shows its Console, Console controls, Agent details and Capture
activity panels in two columns, which stack when a column would be narrower than 360 pixels. Logs is now Terminal, since it
holds the system log and the command field. Crash report moved from Inspect into History beside the
recorded crashes, sessions and console archive, which are one row of subviews instead of a nested
page bar.

Hardware and Performance are one Inspect subview, Monitor. It samples CPU, clock, fan and LED state
only while it is on screen, and listens for an instrumented application's frames at the same time.
A loaded or live frame capture takes over the page until Close capture.
The Notification LED panel draws the current and new values as lit lamps in a white bezel.

The header's connection button opens a menu with recent consoles, Change console, Disconnect and
Open dashboard. The workspace keeps 4 px below its content so the drop shadows of controls along
the bottom edge are not clipped.

## Console crash screen, 2026-11-21

The crash screen that the IOSU agent draws on the TV and GamePad (`agent/render.c`) uses the same
light theme. It has the dotted pale workspace and a cyan title strip with rounded lower corners that
holds the crash title. The address, crash site and program facts sit below it. White panels with a
border, a soft shadow and bold cyan headings hold the stack trace, registers or log. The first
program frame sits on a pale cyan band. The sad cat is gone. Spleen remains the only font. Headings, and
the title below 1080 lines, are drawn twice one pixel apart to look bold. Previews from `scripts/preview-crash-screen.sh` at 1080,
720 and 480 lines are host renders, not console captures.
