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

## Files it reads

The format is detected from the content, so the file name does not matter.

| Source | Export to | What you get |
|---|---|---|
| Phone apps, GPS watches, most loggers | **GPX** | laps, sectors, top speed, map |
| RaceBox, Racelogic VBOX, RaceChrono, Harry's LapTimer | **VBO** | laps, sectors, top speed, map |
| RaceChrono, AiM Race Studio, RaceBox, other loggers | **CSV** with latitude/longitude columns | laps (the device's own laps when the file has a lap column or AiM beacon markers), sectors, top speed, map |
| Raw GPS loggers | **NMEA** (`$GPRMC`/`$GNRMC` lines) | laps, sectors, top speed, map |
| Transponder results (MYLAPS Speedhive and others), lap timers without GPS, hand-written lists | **lap list**: a CSV, or a table copied from a results page and pasted | lap times (plus sectors and speed when the table has them). No map. |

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
