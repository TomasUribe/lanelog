# How FORM goggles hand over swims (Bluetooth LE)

Facts needed for interoperability, in our own words. Sources: a recording of one owner's
phone and goggles (firmware 3.12.121), and reading how the owner's copy of the vendor's
Android app (3.27.1) names and orders the messages. No vendor code is reproduced here.
Parts marked *untested* have not yet been confirmed with real goggles.

## Finding and connecting
- The advertisement has manufacturer id `0x067D`, followed by the serial number as text.
  The advertised name starts with `FORM`.
- The vendor's app **pairs** (bonds) before anything else. Unpaired, the goggles allowed a
  connection but refused a request with ATT error 0x0E, so pairing seems to be required.
  A Linux computer can pair: both sides show a six-digit code (numeric comparison) and the
  person confirms it. The one attempt without a code check failed.
- While something is connected, the goggles stop announcing themselves, so a scan cannot find them.
- Service `00010001-8589-4d81-9803-a7a8ab3b0c06`
  - `00012001-…` phone to goggles (write)
  - `00012000-…` goggles to phone (notify)
- One write or notification is one message. The agreed MTU was 247.

## Envelope (Protocol Buffers wire format)
| Field | Type | Meaning |
|---|---|---|
| 1 | bool | true: field 2 is a command. false/absent: field 2 is data |
| 2 | bytes | the command or data message |

Command: 1 kind, 2 file index, 3 chunk size, 4 chunk id, 5 file size, 6 file name,
7 file type, 8 compressed, 9 user key.
Data: 1 kind, 2 file index, 3 chunk id, 4 crc, 5 bytes.

Command kinds used here: 1 sync start, 2 sync complete, 5 settings request, 22 file start,
23 file done, 24 ready to receive, 25 file received, 26 file failed, 27 list files,
28 send file, 34 send chunk again. 42 to 46 announce why the goggles will disconnect
(swim started, shutdown, sync timeout, update timeout, connection disabled).
Data kinds: 9 file chunk, 10 file count (field 1 of its bytes).
File types: 1 swims, 2 logs, 3 analytics, 6 sensor data, 7 diagnostics, 8 settings and
similar, 9 full sensor data.

## Copying swims
1. Write *sync start*.
2. Write *list files* with type 1, compressed = true and the user key.
   The goggles answer with a file count. A count of 0 leaves out field 1.
3. For each index from 1: write *send file* with the index. The goggles answer *file start*
   (index, chunk size, file size), then chunks numbered from 1, then *file done*. Confirmed with a list
   file of 1.4 kB in several chunks; *untested* with a swim.
4. Missing chunks are asked for one by one with *send chunk again*. *Untested.*
5. The vendor's app then writes *file received*. It is presumed, not known, that the goggles
   delete the file at that point. LaneLog does not send it unless told to.
6. Write *sync complete*.

A swim is a zlib stream holding a tar archive with a standard FIT file inside. Sensor data is not compressed and its
layout is unknown.

## Asking what is on the goggles
Commands 5 (settings), 37 (saved workouts), 38 (plan) and 39 (imported workouts) make the goggles send one
file, in the same way as a swim. The receiver answers *file received*. These only read.

## Sending a file to the goggles
Seen in the recording. Real goggles answered *file received* to a workout and an up-next file from LaneLog.
On goggles without FORM Premium the saved workouts screen then asks to upgrade. With Premium it is untested.
1. Write *file start* with chunk size 231, the file size and type 8. The goggles answer *ready to receive*.
2. Write the chunks as data kind 9. Here they are numbered from 0, and 0 is left out.
3. Write *file done*. The goggles may ask for a chunk with *send chunk again*, and end with
   *file received* or *file failed*.

The file is a message with 1 = type and 2 = content. LaneLog sends three types: 3, screens (below), 5, a workout, and 15,
which workout is next (1: {1 workout id, 2 kind of workout, 3 expected seconds}). The vendor's app also
sends full lists of the workouts that should stay on the goggles. LaneLog does not, because a list without
FORM's workouts might remove them. A workout sent alone might therefore not show up.

A workout holds a format version, id, title, sections (warm-up, main, cool-down) with rounds, and sets with
repeats, 25 m or 25 yd counts, stroke, effort and rest. The exact layout LaneLog writes is in
`src/to_goggles.rs`; it was inferred from a few recorded workouts and is certainly incomplete.

## Screens
File type 3 holds every screen list, and replaces them all. Fields: 1 pool, 2 open water, 3 open water with a GPS
watch, 4 partner swim spas, 5 other swim spas. Each is repeated, and the vendor's app allows 5 per list.

- Screen: 1 name (the vendor's app allows 10 plain letters or digits), 2 repeated part, 3 show the interval finish time
- Part: 1 moment (1 rest, 2 turn, 3 swim), 2 seconds, 3 shown, 4 numbers, 5 heart rate always on
- Numbers: 1 top, 2 bottom, each a packed list of number codes. Bottom ones take turns

The codes LaneLog uses are in `src/screens.rs`. It wrote one owner's recorded screens back byte for byte, and
goggles with firmware 3.12 accepted that list with one more screen added, and showed the new screen.

## The user key
A short text belonging to the owner's account. The phone gives it to the goggles in the user
profile and repeats it in every *list files*. LaneLog reads it from the owner's own Bluetooth
recording. It is private.

## Out of bounds
Two blocks sent by the vendor's app, for subscription and entitlement, are encrypted.
LaneLog does not decode, imitate or replace them, and does not unlock paid functions on the
goggles. Firmware update and reset messages are deliberately left out.
