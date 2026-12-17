# My track day (amateur riders)

Kneedown has two uses. One is following MotoGP the way a race engineer
does. The other is giving amateur riders the same kind of tool for their own
track days. This page covers the second: you bring a file from your lap
timer, GPS logger or phone, and you get your laps, four sectors, your ideal
lap, top speeds, and a replay on a circuit map drawn from your own GPS trace.

![My track day, synthetic GPX](screens/trackday-en.png)
*Screenshot taken with a synthetic file (`examples/trackday-synthetic.gpx`), not a real ride.*

## Private by design

The file is read **in your browser** (the analysis is Rust compiled to
WebAssembly). Nothing is uploaded. Sessions are kept in the browser's local
storage on your device. **Export** saves them to a `.json` file, which you can
drop back in later or on another device. There are no accounts.

To delete a session, use the **×** on its card in the session list, then the
**✓** that replaces it (or **Delete** under the session's laps); **Delete all**
empties the list, also in two clicks. Deleting cannot be undone: export your
logbook first to keep a copy.

### Logbook: tyres, setup and feeling

Each session has a **Logbook**, saved with it on the device (and so in backups,
pit sharing and the PDF report):

- **Tyres**: name of the set ("SC1 #2"), front and rear pressures cold and hot
  in bar, tyre warmers and their temperature, and the set's planned life in
  sessions. Sessions with the same set name (case and punctuation ignored)
  count as the same set: the logbook shows "session 3 on this set" and warns
  past the planned life.
- **Setup**: fork and shock preload, compression and rebound (clicks counted
  out from fully closed), fork height and final drive.
- **Feeling** from 1 to 5, and free notes.

**Weather.** The logbook also shows the weather of the session: air
temperature (mean, low and high), wind and its direction, strongest gust, rain
and the sky, from [Open-Meteo](https://open-meteo.com/) (data under CC BY 4.0).
It covers the hours you were out when the file has a clock time (GPX, NMEA,
GPS CSV with Unix timestamps, live timing), else the day from 8:00 to 18:00 UTC. It needs a GPS session (for
the position) and its date, and works for any day from 2022 onwards.

It is fetched **by the browser**, once per session, as soon as the session is
opened; *My profile* has a box to turn that off, and the logbook keeps a button
to fetch it by hand. Only the circuit's position, rounded to about 1 km, and the
date are sent. Open-Meteo's free API is for non-commercial use: a commercial
deployment of Kneedown needs an Open-Meteo subscription or a self-hosted
Open-Meteo. The code is `motogp_core::weather`.

**Copy last time** fills the logbook from the latest earlier session that has
one, on the same circuit first; hot pressures, feeling and notes are left
empty, since they belong to the new session. The code is
`motogp_core::logbook`.

### Records and medals per circuit

Each session shows **Records on this circuit**, over every session kept on
the device: the lap record and when it was set, the ideal lap (best sectors of
all sessions), how far this session's best is from the record, and the medals
won. In the lap table, a gold, silver or bronze medal marks a lap or a sector
among the three fastest ever ridden there (equal times: the earlier session
keeps the better medal). Slow, pit and cancelled laps do not count. In the
session list, the session holding the lap record has a gold mark.

Sessions are on the same circuit when both have GPS and their finish lines are
within 150 m with laps within 3 % of each other; otherwise by name, ignoring
case, accents, spaces and punctuation ("Circuit d'Alès" = "circuit dales").
The code is `motogp_core::bests`.

### Progress on this circuit

Open a session. When you have 2 or more sessions on the same circuit, the **Progress on this circuit** card shows 2 small charts:

- **Best lap**: your best lap of each session.
- **Regularity**: the standard deviation of your laps within 7 % of the best lap of that session. Slow laps (traffic, flags) do not count. A session needs 3 such laps.

```mermaid
flowchart LR
    A[Sessions on this device] --> B{Same circuit?}
    B -->|no| X[Ignored]
    B -->|yes| C[Best lap + spread per session]
    C --> D[Sort by date]
    D --> E[2 charts + table]
```

- Lower is better on both charts. The ringed point is the session you opened.
- **Show the values** opens the same data as a table.
- The charts use 2 scales, so they are 2 charts, not one chart with 2 axes.
- "Same circuit" uses the same rule as the records (finish line and lap length, else the name).

### Send a session to a friend

Open a session, then use the **Send to a friend** card.

- **File**: downloads `kneedown-share-<circuit>-<date>.json`. Send it by any messaging app. Your friend drops it on *My track day*.
- **Link and QR code**: the Kneedown server keeps the session for 7 days and gives a short link (`/?share=<id>`). Your friend scans the QR code or opens the link, then presses **Keep it on this device**.

```mermaid
sequenceDiagram
    participant A as Your phone
    participant S as Kneedown server
    participant B as Friend's phone
    A->>A: sign session JSON (device key)
    alt link
        A->>S: POST /api/share
        S-->>A: id
        A-->>B: QR code or link /?share=id
        B->>S: GET /api/share/id
        S-->>B: shared session
    else file
        A-->>B: kneedown-share-....json
    end
    B->>B: check signature, keep apart
```

- The device key signs the session. The friend sees the key code, for example `FD0F-F027-B893`. The same rider always shows the same code.
- A file changed after it was sent is refused.
- Friends' sessions are kept apart (`kneedown.friends.v1`). They never count in your records, medals or progress.
- The server keeps links in memory only: a restart removes them. At most 500 links, 256 KB each. `PIT_SHARE=off` turns links off too.
- **API.** `POST /api/share` (body: the shared session) returns `{id}`. `GET /api/share/{id}` returns it.

### Against friends

When friends' sessions on the same circuit are kept on this device, each of your sessions on that circuit shows the **Against friends** card. Tick up to 3 of their sessions: 4 riders side by side, you included.

```mermaid
flowchart LR
    A[Your session] --> C{Same circuit?}
    F[Friends' sessions] --> C
    C -->|yes| D[Tick up to 3]
    D --> E[Best lap vs best lap]
    E --> S{Sectors cut at same places?}
    S -->|yes| G[S1-S4 + ideal lap]
    S -->|no| H[– for that session]
    D --> L[Lap by lap table]
```

- Each friend's column shows their time, and your gap under it: your time minus theirs. Green: you are faster. Red: they are faster.
- Sectors compare only when a session cuts the lap at the same places as yours (within 2 % of the lap). Otherwise its sectors show –.
- **Lap by lap** puts your 1st timed lap against theirs, then the 2nd, and so on.
- On a phone, the tables scroll sideways.
- Shortcut: the sessions keep lap and sector times, not the full GPS trace, so there is no distance-by-distance delta yet.

### Profile, device key and backup

*My profile* holds a nickname, a bike and a race number. They fill the rider
name of new sessions and the pit board's sign-up form. On first use the
browser also makes a **device key** (Ed25519, from Web Crypto's random
source, `motogp_core::profile`); its short fingerprint (`3F9A-07C2-B1E4`) is
shown under the profile. The key will sign sessions in later versions, so a
lap can be traced back to the same rider without an account or password.

**Export my whole logbook** saves one `kneedown-backup-<date>.json` file with
the profile, the key and every session; **Restore a backup** brings them back
on a new phone or after the browser was cleared. A restore adds the sessions
this device does not have (the device's own copies win) and replaces the
profile and key with the backup's. Keep the file to yourself: whoever holds
it can sign as you. Session exports from earlier versions are still read.

## Files it reads

The format is detected from the content, so the file name does not matter.

| Source | Export to | What you get |
|---|---|---|
| Phone apps, GPS watches, most loggers | **GPX** | laps, sectors, top speed, map |
| RaceBox, Racelogic VBOX, RaceChrono, Harry's LapTimer | **VBO** | laps, sectors, top speed, map |
| RaceChrono, AiM Race Studio, RaceBox, other loggers | **CSV** with latitude/longitude columns | laps (the device's own laps when the file has a lap column or AiM beacon markers), sectors, top speed, map |
| Raw GPS loggers | **NMEA** (`$GPRMC`/`$GNRMC` lines) | laps, sectors, top speed, map |
| Transponder results (MYLAPS Speedhive and others), lap timers without GPS, hand-written lists | **lap list**: a CSV, or a table copied from a results page and pasted | lap times (plus sectors and speed when the table has them). No map. |

One sample file per format, to try the app or compare with your own export:
[examples/import/](../examples/import/README.md).

The parsers were written from the published format descriptions and tested
on generated files. Exports from real devices can differ. If one is refused,
the error message names the problem, and a sample file is enough to add
support.

## How laps are found

- **Finish line.** If the file comes with laps (a lap column, or AiM beacon
  markers), those laps are used. Otherwise the line is found from the trace:
  the place you pass most often in the same direction, preferring a fast
  section (usually the main straight). A pass counts within 30 m of that
  point, so the pit lane can still count as a pass.
- **Laps** run between two crossings. The out lap before the first crossing
  and the in lap after the last one are dropped.
- **Sectors.** Four sectors, with lines at each quarter of your fastest lap.
  Every lap is timed through the same lines, so sector times compare between
  laps.
- **Slow laps.** A lap more than 35 % over the median is marked slow (pit
  stop, traffic, red flag). It is left out of the best and ideal laps, and the
  next lap starts a new run.
- **Map.** The circuit layout is your fastest lap's GPS trace. It works on any
  circuit, kart tracks included.

## Live timing while you ride

![Live timing, replaying a file at x30 (synthetic data)](screens/trackday-live-en.png)

**Live timing** times your laps while you ride, with the phone's own GPS. Put the phone in your jacket or on the bike, press *Start with this phone's GPS*, and ride. The screen shows the running lap time, the delta to your best lap at the same point of the track (green ahead, red behind), the sectors of the current lap, your last and best laps, speed, and your position on the circuit map (2D or ISO). Press *Stop and save* at the end: the session joins the others on this device.

- **Finish line.** If you have a saved session of the same circuit (finish line within 3 km), its finish line and sector lines are used from the first crossing. Otherwise the line is found from your trace after two or three laps, with the same analysis as for files, and the laps already ridden are timed at once. It works at any pace: a point counts as riding above half your usual speed (between 4 and 40 km/h), so a bicycle or a walk round a pond is timed too, and loops from 150 m up are kept.
- **Delta.** Your position is matched along the trace of your best lap of the session, searching forward so that a nearby part of the track never takes over. It is available from the second timed lap.
- **Accuracy.** Phones give about one position per second. Crossing times are interpolated between two positions, so lap times are good to a few tenths, which is fine to compare laps but not a timing system. A 10 to 25 Hz GPS logger is more precise: record with it and drop the file afterwards.
- **Needs.** HTTPS (or `localhost`), location permission for the site, and the page kept open. The screen is kept on with the Screen Wake Lock API where the browser supports it. Browsers stop sending positions to a page whose screen is off or which is in the background.
- **Try it at home.** *Replay a file as live* feeds a GPX, VBO, NMEA or GPS CSV file through the same live timing at ×1, ×10 or ×30.

Nothing leaves the device unless you share with the pits (below): positions go from the browser's geolocation API straight to the Rust timing code compiled to WebAssembly (`crates/core/src/trackday_live.rs`).

### Today's goal

Set a lap time to beat today, for example `1'45.000`, before you start the live timing.

```mermaid
flowchart LR
    G[Type goal on phone] --> L[Ride timed laps]
    L --> B[Bar fills on phone]
    L --> P[Bar fills on pit screen]
    B --> R{Best lap <= goal?}
    R -->|yes| D[Goal reached]
    R -->|no| L
```

- The bar starts at the best of your first 3 timed laps. It is full when your best lap beats the goal.
- The text shows the time still to find, for example `0.533 s to go`.
- Pit, slow and cancelled laps do not count.
- The phone keeps the goal for the day only (`kneedown.goal.v1`). The next day, the field is empty.
- When you share with the pits, the pit screen shows the same bar.

### Sharing with the pits

![The pits following a rider, synthetic data](screens/pit-view-en.png)

While timing live, **Share with the pits** opens a short-lived room on the Kneedown server that serves the app, and shows a link and a QR code. Friends open it on their phone or laptop and follow the rider: running lap time, delta, sectors, last and best laps, speed, the laps table and the position on the map (2D or ISO).

![The link and QR code on the rider's phone](screens/pit-share-en.png)

- **A laptop in the pits.** The usual set-up is the phone on the bike and a laptop in the garage: both just open the same Kneedown server (the hosted one, or your own container reachable over HTTPS), the phone over 4G. The laptop needs no app and no network set-up.
- **Several riders on one screen.** Paste another rider's link in **Follow another rider** (or open `/?pit=<room>,<room>`): up to 8 riders side by side, each removable.
- **Keeping the session.** When the rider taps **Stop and save**, the last update carries the whole session; the pits get **Keep it on this device**, which adds it to My track day there, with laps, sectors and the best lap trace. The room stays readable for 30 minutes after that, then it is gone.

![Two riders followed from one laptop, synthetic data](screens/pit-wall-en.png)

- **How it travels.** The rider's phone sends one small update (a few hundred bytes, the layout only once) at most every second, one request at a time. On a weak network, updates are skipped rather than queued, and the pits see "last update N s ago" while the lap timer keeps running. Viewers follow with Server-Sent Events.
- **Privacy.** Sharing is opt-in, per session. The room id and its write key are 128-bit random values; only the rider's phone has the key. Rooms live **in memory only**: nothing goes to the database or the logs. A room ends when the rider stops sharing or cancels the session, 30 minutes after a saved session, after 30 minutes without updates, or after 12 hours. Anyone with the link can follow until then.
- **Hosting.** This is the one part of My track day that needs a server: the app must be served by a Kneedown server (the container), reachable from the phones. A browser page cannot act as a server, and phone-to-phone WebRTC would still need a signalling server, plus a relay (TURN) on most mobile networks. `PIT_SHARE=off` turns it off ([DEPLOY.md](DEPLOY.md)).
- **API.** `POST /api/pit` opens a room (`{room, key}`); `POST /api/pit/{room}` with header `x-pit-key` sends an update (`PitUpdate` in `crates/core/src/pit.rs`; the last one has `ended: true` and, when saved, `session`); `DELETE` the same URL closes it; `GET /api/pit/{room}` returns the latest update and `/stream` follows it.

### A link for someone close

While you share with the pits, press **Link for someone close**. The phone opens its share sheet (or copies the link). The link is `/?follow=<room>`: the same room as the pits, on a simple read-only page.

```mermaid
stateDiagram-v2
    [*] --> Waiting
    Waiting --> OnTrack: first update
    OnTrack --> Stopped: speed < 5 km/h for 10 s
    Stopped --> OnTrack: moving again
    OnTrack --> NoNews: no update for 30 s
    Stopped --> NoNews: no update for 30 s
    NoNews --> OnTrack: update
    OnTrack --> Ended: rider saves
    Stopped --> Ended: rider saves
    Ended --> [*]
```

- The page shows one line (on track, stopped for N min, no news for N s, session over), the laps, the best lap and the position on the map.
- It reads the room every 3 seconds. It works through tunnels that block Server-Sent Events.
- **It is a help, not a safety system.** It cannot see a crash. The page says so. Crash detection needs the native app (planned later).
- Anyone with the link can follow you until you stop sharing, like the pits' link.

### A pit board for a whole group (QR sign-up)

![The pit board on the laptop, two riders joined, synthetic data](screens/board-en.png)

For a club, a track-day organiser or a riding school, the laptop in the pits opens **Pit board** and creates a board (an event name is optional). It shows a large QR code. Each rider scans it with their phone, enters their name and race number, ticks the consent box for sharing their GPS position and lap times, and taps **Join and start**: live timing starts on the phone and the rider appears on the board within a few seconds. Nobody needs an account.

![Joining from the rider's phone](screens/board-join-en.png)

- The board lists riders as `#number NAME` and shows each one's timing; past 4 riders the maps are hidden so the timing stays readable on one screen. The laptop that created the board (it keeps the board's key in `localStorage`) can remove a rider, or close the board (two clicks) to open a new one.
- **Where it runs.** Phones must reach the server over HTTPS: either a hosted server with your domain, or the pits' laptop behind an HTTPS tunnel, started with `deploy/trackside.sh`. Both are described in [PITS.md](PITS.md).
- **Today's leaderboard.** The board shows the day's leaderboard per **level group** (set when the board is opened, "Beginner, Intermediate, Advanced" by default; leave empty for one leaderboard). Riders pick their group when they join. Every session of a rider on the board counts, even after their room has ended, for as long as the board lives; sessions of one rider are matched by the device key of their profile, else by name and number. Each group also has its **most improved** riders: best of the first three timed laps of the day minus the best lap (four timed laps needed), so beginners get a podium too. **Full screen** shows it large on a TV. It is phone GPS timing: for fun, not an official result.
- The phone is the beacon. Dedicated GPS trackers on the bikes are not supported yet.
- A rider who stops leaves the board when their room ends (30 minutes after a save). A board lasts 12 hours at most and holds up to 40 riders.
- **API.** `POST /api/board` (`{name, groups}`) returns `{board, key}`; `GET /api/board/{board}` returns its name, groups and riders; `GET /api/board/{board}/day` returns the day's leaderboard (`{name, groups, rows}`, fastest first); the phone opens a pit room as above, then `POST /api/board/{board}/join` with `{room, key, name, number, group, rider_key}` (the room's own key proves the phone owns it); `DELETE /api/board/{board}/riders/{room}` with header `x-board-key` removes a rider, and `DELETE /api/board/{board}` with the same header closes the board (riders' own rooms end as usual). Like rooms, boards live in memory only and follow `PIT_SHARE`.

### Session report as a PDF

When a live session stops, the phone offers **Save as PDF**: the rider keeps a
copy of the session on the phone (Downloads or Files), with or without a pit
board. On the pits' screen, every rider tile has a **PDF** button that saves the
laps received so far, or the saved session once the rider has stopped. Saved
sessions in *My track day* have the same button.

**Auto PDF** (on by default, per rider, remembered on that computer) saves the
rider's PDF without a click as soon as the session ends, or once the rider has
sent nothing for 30 seconds (lost coverage, phone locked, app closed). If the
rider comes back and rides more laps, a newer PDF is saved at the next stop or
drop. Chrome may ask once to allow this site to download several files.

The report holds the rider, circuit, date, lap count, best lap, ideal lap (sum of
the best sectors), the circuit drawn from the best lap's GPS trace, and every lap
with its four sectors and top speed (best lap and best sectors highlighted, slow
or pit laps greyed). It is written in the browser by `motogp_core::report`
(plain PDF 1.4, standard Helvetica fonts, no dependency): nothing is sent to a
server. Text outside Latin-1 is shown as `?`.

**Reading a report back.** The PDF carries the session as an attachment
(`kneedown-session.json`, visible in the attachments panel of most PDF
readers). Drop the PDF on *My track day* and the session comes back exactly:
map, sectors, logbook and all. Reports saved before this (v0.3.0 and earlier
v0.4.0 builds) have no attachment: the app then reads the rider, circuit, date
and lap table printed on the page, without the map.

### Other live sources, checked in December 2026

| Source | Status |
|---|---|
| Phone GPS (browser geolocation) | **Supported.** About 1 Hz, every modern mobile browser. |
| Bluetooth GPS loggers (RaceBox, Dragy…) | Not yet. Web Bluetooth works in Chrome and Edge (desktop and Android) but not in Safari, Firefox or anything on iOS. RaceBox does not publish its BLE protocol on its site, so support needs its documentation first. Generic loggers that speak NMEA over Bluetooth Classic are out of reach of browsers. |
| Lap timer apps (RaceChrono…) | RaceChrono takes data *in* from devices but does not stream it out. Export the session file and drop it here. |
| Circuit transponder timing (MYLAPS Speedhive) | No public live API. Paste the result table after the session (see above). |
| Your own logger or a pit-wall laptop | Use the self-hosted container's live protocol ([LIVE.md](LIVE.md)): `motogp-ingest inject --stdin` relays NDJSON position and lap events to the live map. |

## In the self-hosted container

The same analysis is available on the command line. With `--save` it stores
the session in the database, together with its GPS layout as the circuit:

```bash
motogp-ingest trackday ride.gpx --rider Alex --circuit "Circuit de Bresse" --save
```

## Toward a public leaderboard (V2)

The V2 idea is a top-100 of amateur lap times per circuit. V1 already keeps
the data such a leaderboard would need, in every session and every export:

- `finish` and `length_m` identify the circuit. Two sessions are on the same
  circuit when their finish lines are within 150 m and their lap lengths
  within 3 % (`StoredSession::same_circuit`).
- `layout`, the GPS trace of the best lap, lets a server check a submitted
  time: the trace has to close the loop at the right length, at plausible
  speeds.

A leaderboard needs a server: accounts or at least verified submissions,
moderation, and storage for traces, which are personal data. Lap-list
sessions carry no GPS, so they could not be verified.
