# LaneLog

A free, open source swim log and coach for Android and for your computer.
No account, no subscription, no internet: the Android app does not even ask for internet permission.

LaneLog reads swims from any device that makes FIT files, and can copy your own swims from
FORM swim goggles over Bluetooth.

> LaneLog is an independent project. It is not made, endorsed or supported by FORM Athletica Inc.
> "FORM" is used only to say which goggles it works with.

## Install on Android
Android 10 or newer. Download `lanelog-….apk` from the
[latest release](https://github.com/TomasUribe/lanelog/releases/latest), open it, and allow your browser
or file manager to install it. Then add your swims: `.fit` files, or the `.zip` the FORM app exports.

## What it does
- **Coach.** Suggests today's session from your recent training and rest, reviews every swim against
  your own usual, and picks one thing to work on, with drills
- **Workouts.** Library, editor, and multi-week plans for speed, distance, technique or a mix
- **Poolside mode.** Runs a workout step by step with a big button, rest countdown, sound, vibration and voice
- **Goggles screens.** Design your own list of screens for FORM goggles: names, and what shows while swimming, turning and resting
- **Analysis.** Distance, pace, stroke rate, SWOLF, rest, heart rate and zones, open water routes
- **Progress.** Records from 50 m to 2000 m, race time estimates, threshold pace, training load, weekly goal
- Counts a swim once when goggles and a watch both recorded it
- Keeps your original files. Exports FIT, GPX, CSV and a full backup to move between phone and computer

## Compared with FORM Premium
LaneLog covers much of the same ground, but it is **not** a full replacement.

| | LaneLog |
|---|---|
| Swim history, analysis, progress | Yes |
| Coaching after a swim, focus and drills | Yes, with LaneLog's own simple rules |
| Workout library, builder, training plans | Yes, LaneLog's own |
| Guided workout on the phone at the poolside | Yes |
| Copy swims from the goggles | Experimental, see below |
| Workouts on the goggles display | Not without FORM Premium: LaneLog can send one, but the goggles ask to upgrade. Untested with Premium |
| Your own screens on the goggles | Yes, up to 5 for each kind of swim, with your names and the numbers the goggles know |
| Live coaching, head position and straight-line guidance in the goggles | No. That runs inside the goggles |
| FORM's own workouts, plans, scores and videos | No. Those belong to FORM |
| Sync with Strava, Apple Health and others | No. You can share the FIT file instead |

FORM sells workouts on the goggles as part of its subscription. LaneLog does not unlock, imitate or
get around that check.

## FORM goggles: what has been tested
| With real goggles (firmware 3.12) | |
|---|---|
| Pairing and connecting from a Linux computer | Works |
| Receiving a file sent in several pieces, the way swims are sent | Works |
| Asking for new swims | Works, but none was waiting |
| Copying an actual swim | Not yet confirmed, only against simulated goggles |
| Sending a workout | The goggles accept the file, but without FORM Premium their saved workouts screen asks to upgrade |
| Sending your own screens | Works: a new screen showed up on the display |
| Bluetooth from the Android app | Not yet confirmed |

**Copying swims**
1. **Key.** The goggles ask for a short key that belongs to you. Record your own Android phone
   syncing (Developer options, Bluetooth HCI snoop log), take a bug report, and choose that zip on
   the Goggles page. LaneLog keeps only the key. Turn the recording off afterwards.
   A backup from a LaneLog that already has the key works too.
2. **Pair.** A phone that already works with the FORM app needs nothing new: just force-stop the FORM app
   first. On a computer, turn off Bluetooth on your phone, pair on the Goggles page, and check that both
   show the same code. The goggles may then forget your phone; pair it again in the FORM app.
3. **Copy swims.** By default LaneLog does not tell the goggles that the swims arrived, so they
   should stay there for the FORM app too.

**Goggles screens** replace the ones already there, for every kind of swim at once. A later sync with the FORM app
may put FORM's back. The goggles draw everything themselves, so pictures, new menus or longer texts are not possible.
FORM's own scores and coaching numbers are left out on purpose. If you use a partner brand's swim spa, its separate
list is sent along but cannot be edited yet.

**Sending a workout** is off until you turn it on in Settings.

Your key, recordings and backups are private: do not post them in bug reports.

## Run on a computer
Install [Rust](https://rustup.rs). On Linux also install `libdbus-1-dev`, `pkg-config` and `bluez`.

    cargo run --release

It opens at http://localhost:7878 and can only be reached from your own computer.
Use `--data FOLDER` to choose where swims are kept. `lanelog --help` lists the other commands.

## Build the Android app
On Linux, with Rust and JDK 17:

    rustup target add wasm32-unknown-unknown
    android/build.sh

The script downloads openly licensed tools and checks their hashes. It does not need the Android SDK.
The core is one Rust library for both versions; on Android it runs as WebAssembly inside a small Java
app that provides files and Bluetooth.

How the goggles talk: [docs/PROTOCOL.md](docs/PROTOCOL.md). How this was made: [docs/ORIGIN.md](docs/ORIGIN.md).

Training suggestions are general and automatic, not medical advice.

## Licence
MIT or Apache-2.0, whichever you prefer.
