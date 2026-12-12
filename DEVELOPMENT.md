# Developing Millwise

## Build and run

```sh
cargo run --release -p millwise -- samples/test.dxf        # a drawing only
cargo run --release -p millwise -- samples/demo.millwise   # a project with operations
cargo run --release -p millwise -- samples/demo.millwise samples/test.dxf   # the second file is added
cargo test --workspace                                     # all tests
```

`samples/test.dxf` is made by `cargo run -p cam-io --example make_sample`,
`samples/model.stl` (a plate with a hill, for 3D work) by
`cargo run -p cam-io --example make_stl`;
`samples/demo.millwise` by the test `cargo test -p millwise project_roundtrip`.

Simulation timing (release build, prints the time of each stage):
`cargo test --release -p millwise sim_perf -- --ignored --nocapture`.
3D toolpath timing on an STL file:
`cargo run --release -p cam-ops --example time3d -- samples/model.stl`.

A test kit for a real machine (projects, STL models and G-code for 3 mm
flat and ball cutters from your tool library, on foam):
`MILLWISE_TEST_KIT=folder cargo test --release -p millwise make_test_kit -- --ignored`
(`app/src/test_kit.rs`; only built for tests).

`MILLWISE_OPEN` opens a view or a window at start, for screenshots and
manual checks: `3d`, `simend`, `simat=0.25` (simulation at a fraction of the
program), `nopaths` (simulation without toolpaths and model), `hidepaths`, `simpaths` (the „Toolpaths” view), `bottom`, `tools`, `tool=16` (tool library with tool T16), `machines`, `about`, `keys` (keyboard shortcuts), `auto` (automation window),
`op=2` (select the third operation), `silhouette` and `outline=-8` (curves from the 3D model), `rough3d`,
`finish3d`, `waterline`, `combined`, `spiral`, `cutout` (3D operations), `shape` (all closed curves selected and turned into a 3D shape), `model` (the 3D model tab) — several separated by commas.
`MILLWISE_SCREENSHOT=file.ppm` (the window then opens at 1600 × 1000, not
maximized) saves a picture of the program's own window
after a moment and closes it (convert with `convert file.ppm file.png`);
`MILLWISE_SCREENSHOT_AT=200` takes it at a later frame (e.g. after the
simulation has been computed). `CAMSIM_DEBUG=1` prints the cells the fast (height map) engine could
not build exactly.

## Project layout

| Crate | Contents |
|---|---|
| `crates/cam-i18n` | translations: `tr!` and the English dictionary `en.json` |
| `crates/cam-geom` | contours with arcs (bulge), joining pieces into contours, transforms, offset (cavalier_contours) |
| `crates/cam-io` | DXF import |
| `crates/cam-ops` | tools, operations (profile, pocket, drilling, engraving) → toolpaths |
| `crates/cam-post` | G-code for GRBL/FluidNC and LinuxCNC, machine profiles |
| `crates/cam-sim` | material removal simulation: solid engine (manifold-rust: tool sweeps as convex hulls, Boolean difference) and the fast height map engine; rapid-move collision checks |
| `crates/cam-cnc` | machine control for GRBL/FluidNC over USB: controller protocol, character-counting streaming, the separate control process (`millwise --sender`) and its client, USB port list, a simulated controller (`sim:grbl`, `sim:fluidnc`) |
| `app` | the window (egui + wgpu): toolbar, 2D and 3D views, operations, tool library, machines, projects |
| `assets` | icon (SVG, PNG, ICO) and logo |
| `packaging/linux` | AppImage build (Dockerfile, scripts), `.desktop` file, AppStream metadata, local install script |

Millwise targets Linux only for now; Windows is not built or tested.

## Machine control (work in progress)

The machine is driven by a separate process, the same binary started as
`millwise --sender [socket]`. The window starts it when needed and talks to it
over a Unix socket (`$XDG_RUNTIME_DIR/millwise-sender.sock`, one JSON message
per line, see `crates/cam-cnc/src/proto.rs`). The process holds the serial port
(opened exclusively), so a job keeps running while the window edits another
project or is closed; a reopened window attaches to it again. It exits by
itself 20 s after the last window has gone, unless a job is running. In an
AppImage it is started from the AppImage file (`$APPIMAGE`), not from the
temporary mount. Its log goes next to the socket (`millwise-sender.log`).

Only USB cable connections are supported, FluidNC included (no Wi-Fi/telnet).
Manual tool changes (`M0`, or `M6` on a machine without an automatic tool
changer) are not sent to the controller: the process waits until the machine
stands still and reports a pause, so the user can jog and probe while changing
the tool. "Stop" first holds the feed (the machine brakes and keeps its
position), then resets the controller, so there is no alarm.

The module is switched on in File › Settings… › Modules (`machine_control` in
`~/.config/millwise/settings.json`, plus `control_autoconnect`); only then the
Control tab appears. The port and its speed are stored with each machine
(`port`, `baud` in `machines.json`). While a machine is connected, the active
machine cannot be changed. Screenshots of the tab:
`MILLWISE_OPEN=control`, `MILLWISE_OPEN=connect=sim:grbl` (connected to the
simulator, nothing saved), `MILLWISE_OPEN=ports`, `MILLWISE_OPEN=settings`,
`MILLWISE_OPEN=connect=sim:grbl?unlocked=1,dialog=probe` (also `home`,
`unlock`, `goto`, `tcpos`; `dialog=iso` = 3D view, `dialog=macros` = the Macros tab; `MILLWISE_OPEN=macros` opens Machines › Macros…). Give each screenshot run its own control process
with `MILLWISE_SENDER_SOCKET=/tmp/some.sock` — otherwise a process left from
the previous run (it lives 20 s) is reused.

Continuous jogging follows the GRBL recommendation: short `$J=` segments, at
most two queued, sent while the window confirms every ~150 ms that the button
is still held; without a confirmation for 0.6 s (window closed or hung) the
process cancels the jog (`0x85`). Probing Z is a routine in the process: fast
probe, 2 mm back, slow probe, then the zero is set from the contact point the
controller reports (`G10 L2`, so the braking distance does not count), and Z
goes up 5 mm.

Running a program: the window sends a frozen copy of the G-code (from the
current project — regenerated only when the toolpaths change — or from a file)
and the process streams it. `crates/cam-cnc/src/gcode.rs` reads a program for
the preview (segments, arcs, bounds, estimated time, operations from the
`(Operacja: …)` comments) and builds the preamble for "Start from…": units,
plane, absolute mode, the coordinate system, the spindle with its delay, the
coolant, a safe move above the start point and a feed move down to its depth.
"Check program" runs the job in GRBL check mode (`$C`): rejected lines are
collected instead of holding the machine. Screenshots:
`MILLWISE_OPEN=connect=sim:grbl?unlocked=1&speed=4,dialog=run` starts the
program as soon as the machine is idle; `dialog=start`, `startfrom`, `outline`
open the dialogs.

While a program runs, the other tabs show a job strip (state, operation,
progress, Hold/Resume, Stop, "Set as next", "Control ›"); it stays after the
end of the job until OK. "Set as next" freezes the G-code of the open project;
when the job is done it becomes the program source, ready to start. The window
asks the taskbar for attention when the program waits (tool change, error,
alarm) or ends. Closing the window while a program runs asks first: close the
window and let the control process finish, or stop and close. Screenshots:
`MILLWISE_OPEN=connect=…,dialog=run,projecttab` (strip), add `closeask` for
the close question.

Connecting: the port is opened like pyserial does it (DTR and RTS on, the
input buffer emptied). The process asks for the status every second and
takes any status report or welcome line as a live controller, then sends
`$I` for the firmware; after 3 s of silence it resets the controller
(Ctrl-X), after 6 s it restarts an ESP32 with the RTS/DTR lines (as esptool
does), and gives up after 15 s. A port another process of the same user has
open is refused with that process's name (`MILLWISE_IGNORE_PORT_USERS=1`
turns the check off for tests with `socat` virtual ports).

`millwise --diagnose [port] [speed]` (and a button in the Control tab) writes
`~/millwise-diagnostyka-DATE.txt` (`crates/cam-cnc/src/diag.rs`): system,
groups, services that grab ports, the USB ports, then three 12 s sessions
with different DTR/RTS settings logging every byte with its time (only `?`,
Ctrl-X and `$I` are sent), and a full connection through the engine. To try
it without a machine: `socat pty,raw,echo=0,link=/tmp/a pty,raw,echo=0,link=/tmp/b`
and a small fake board on `/tmp/b`.

Testing without a machine: the address `sim:grbl` or `sim:fluidnc` (optionally
`?speed=20` to run faster) opens a simulated controller. The tests in
`crates/cam-cnc/tests` run whole jobs on it; `cargo run -p cam-cnc --example
sender_demo` starts a real control process and attaches to it again.

User data: `~/.config/millwise/` (`tools.json`, `machines.json`, and
`use-opengl` when the default graphics did not open the window and Millwise
switched to OpenGL — delete it or start with `--vulkan` to try again). On the first start after the rename they are
copied from the old `camsoft` folder; projects saved as `.camsoft` still open.

## Translations

The interface is written in Polish; every text shown to the user goes
through `tr!("…")` (crate `crates/cam-i18n`). The Polish text is the key, the
English dictionary is `crates/cam-i18n/en.json` (Polish → English). Values
go in with `{}` (or `{:.2}`, `{:>8}`): `tr!("Zapisano: {}", name)`. The test
`every_translated_text_has_an_english_entry` fails when a `tr!` text has no
English entry or its placeholders differ. Texts that are data (layer names,
material names in files, G-code words) are not wrapped; material names are
shown through `tr_dyn`. A new language = a new dictionary file and a
`Lang` variant.

## Linux AppImage

Releases are built by GitHub (see below). To build one on this computer, with
Docker:

```sh
packaging/linux/build-appimage-docker.sh            # the last commit (HEAD)
packaging/linux/build-appimage-docker.sh v0.1.0     # a tag or another commit
```

The program is compiled in an Ubuntu 22.04 container (`packaging/linux/Dockerfile`,
Rust pinned to the version used here) so it needs only glibc 2.35: it runs on
Debian 12 and 13 and Ubuntu 22.04 or newer. Built straight on a newer system it
would not start on older ones. The script builds from a clean copy of the commit
(`git archive`), so commit first. Crates and build results are kept in
`target/docker` for the next build; `appimagetool` is downloaded once to
`target/tools`. The result goes to `dist/Millwise-<version>-x86_64.AppImage` and is
checked with `--version`. `packaging/linux/build-appimage.sh` alone packs an
already built program.

## Debian package

`packaging/linux/build-deb.sh [program]` packs an already built program into
`dist/millwise_<version>_amd64.deb` (`dpkg-deb`): the program, the `.desktop`
file, the icons in `hicolor` (PNG and SVG), the AppStream metadata and the
copyright file. `Depends` is `libc6 (>= …)` (the newest glibc version the
program uses, read from it) and `libgcc-s1`; graphics, windows and dbus are
loaded at run time, so they are in `Recommends`. The package adds no APT
source and no key. Build it from a program compiled on Ubuntu 22.04, like the
AppImage.

Packages go to the shared APT repository https://deb.cyryllo.pl (its scripts
and rules live outside this project, in `~/Projekty/apt-selfhost`; read its
`INSTRUKCJA-DLA-PROJEKTOW.md` first). A published version cannot be replaced —
the version must always go up.

## Versions and releases

Version numbers (as in Kerfly):

- **1.0.0** will be the first stable release; until then versions are `0.x.y`;
- the **second number** goes up with every release that adds features;
- the **third number** goes up for releases that only fix bugs.

Every code release raises `version` in the workspace `Cargo.toml` and gets a
section in [CHANGELOG.md](CHANGELOG.md) (written for users: what changed for
them). Changes to the documentation alone get no new version. A release is a
tag `vX.Y.Z`.

Before a release, refresh the list of bundled libraries:
`python3 scripts/third_party.py` (writes `THIRD-PARTY.md`).

The release description (Polish first, then English) goes to
`packaging/release-notes/X.Y.Z.md`. Pushing the tag `vX.Y.Z` starts the GitHub
workflow `.github/workflows/release.yml`: in an Ubuntu 22.04 container it runs
the tests, builds the program, the AppImage and the `.deb` package, checks
`--version`, installs the package in clean Debian 12, Debian 13 and Ubuntu
22.04 containers, and publishes the release (marked as the latest) with both
files and the description, to which it adds their SHA-256. The workflow stops
when the tag and the version in `Cargo.toml` differ or the description is
missing.

When the release is published, put the package into the APT repository (on
the owner's computer — gpg asks for the key's password in a window):

```sh
~/Projekty/apt-selfhost/build-repo.sh --github cyryllo/millwise@vX.Y.Z
curl -s https://deb.cyryllo.pl/dists/stable/main/binary-amd64/Packages | grep -A1 '^Package: millwise'
```

## License

GPL-3.0-or-later. New dependencies must have a licence compatible with
GPL-3.0 (MIT, Apache-2.0, BSD, Zlib, ISC, MPL-2.0 are fine).
