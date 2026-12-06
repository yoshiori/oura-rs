# ouraring-cli

Command-line client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs),
installed as the `ouraring` binary and built on the
[`ouraring`](https://crates.io/crates/ouraring) library. It prints your Oura
data as JSON and keeps a local copy of it as JSON Lines files for other tools
to read.

This is an unofficial project and is not affiliated with Oura Health Oy.

## Install

```sh
cargo install ouraring-cli
```

This installs the `ouraring` binary into `~/.cargo/bin`. It needs Rust 1.89
or later. Try it on Oura's sandbox, which serves fake data and needs no
account:

```sh
ouraring --sandbox list daily_sleep --since 2026-11-01 --until 2026-11-03
```

```text
{"contributors":{"deep_sleep":90,"efficiency":70,...},"day":"2026-11-01","id":"daily_sleep-1-2026-11-1","score":73,"timestamp":"2026-11-01T00:00:00.000+00:00"}
{"contributors":{"deep_sleep":70,"efficiency":80,...},"day":"2026-11-02","id":"daily_sleep-0-2026-11-2","score":80,"timestamp":"2026-11-02T00:00:00.000+00:00"}
{"contributors":{"deep_sleep":90,"efficiency":70,...},"day":"2026-11-03","id":"daily_sleep-1-2026-11-3","score":73,"timestamp":"2026-11-03T00:00:00.000+00:00"}
```

## Setup for your own data

Oura's API is reached through an OAuth application that you register
yourself; `ouraring` then logs you in with it.

1. **Register an application** at <https://cloud.ouraring.com/oauth/applications>.
   - Redirect URI: `http://localhost:8765/callback`. You may choose another
     `http://localhost:<port>/<path>` (or `http://127.0.0.1:...`) URI; it must
     then be set as `OURA_REDIRECT_URI` below and match character for
     character.
   - Oura's form also requires a Privacy Policy URL and a Terms of Service
     URL, even for an application only you use. Give pages you control.
   - Note the client ID and client secret the application gets.
2. **Write the credentials** to `~/.config/ouraring/client.env` (or
   `$XDG_CONFIG_HOME/ouraring/client.env`) and make it readable only by you:

   ```sh
   OURA_CLIENT_ID=your-client-id
   OURA_CLIENT_SECRET=your-client-secret
   # Only if you registered a different redirect URI:
   OURA_REDIRECT_URI=http://localhost:8765/callback
   ```

   ```sh
   chmod 600 ~/.config/ouraring/client.env
   ```

   The file holds `KEY=value` lines, `#` comments and optionally quoted
   values. Environment variables of the same names take precedence. If the
   file can be read by other users, commands that read it print a warning.
3. **Log in** once with `ouraring login` (see below). The tokens are stored
   in `tokens.json` next to `client.env` and refreshed automatically.

## Commands

```text
ouraring [--sandbox] <command>
```

`--sandbox` uses Oura's sandbox, which serves fake data and needs no
application or login. It is refused by `login`, `logout` and
`list personal_info` (the sandbox has no `personal_info`); `sync --sandbox`
works. `get` does not work in the sandbox, which answers HTTP 500 for the
IDs it lists.

`ouraring --help` and `ouraring <command> --help` describe every option.

### `login`

```sh
ouraring login                      # opens the browser, waits on 127.0.0.1:8765
ouraring login --manual             # paste the redirect instead
ouraring login --scopes daily,heartrate
```

Opens Oura's authorization page (PKCE, random `state`) and receives the
redirect on `127.0.0.1` at the redirect URI's port and path. The tokens go to
`tokens.json` beside `client.env` (mode 0600) and are
refreshed by the other commands when they expire. Without `--scopes`, every
scope the CLI knows is requested (`ouraring login --help` lists them),
including `stress` and `ring_configuration`, which Oura's spec does not list
but production needs for `daily_resilience`, `ring_configuration` and
`ring_battery_level`. A scope name the CLI does not know is requested as it
is, with a warning. `--port` listens on another port than the redirect URI's
(for port forwarding); `--timeout` (default 300 seconds) bounds the wait.

The port must be free: if another program already listens on it (8765 with
the default redirect URI), `login` fails before opening the browser. Stop
that program, or use `--manual`.

**`--manual`** is for containers, remote shells and a busy port: open the
printed URL in any browser, approve, and paste the address the browser was
sent to (the page itself may fail to load; only its address matters). A
copy that lost the start of the address, up to and including `code=`
(`<code>&state=...`), is accepted too. It needs no local port.

If a command later says a scope is missing, run `ouraring login` again and
grant it.

### `logout`

```sh
ouraring logout
```

Revokes the login at Oura and deletes `tokens.json` (and its `.lock` file).
The files are deleted even if Oura cannot be reached; `logout` then says so
and exits with status 1.

### `list`

```sh
ouraring list daily_sleep                                       # the last 7 days
ouraring list daily_readiness --since 2026-11-01 --until 2026-11-30
ouraring list heartrate --since 2026-11-01 --until 2026-11-02
ouraring list ring_configuration
ouraring list personal_info
```

Prints the documents of one endpoint as JSON Lines. `--since` and `--until`
are days (`YYYY-MM-DD`), both included. `--until` defaults to today and
`--since` to 6 days before `--until`, so the default is the last 7 days,
today included.

- Daily collections (`daily_sleep`, `daily_activity`, `sleep`, `workout`,
  `vO2_max` or `vo2_max`, ...) print the documents whose day is in the range.
  Oura's `start_date` / `end_date` do not mean the same on every endpoint
  (some leave out the first or the last day), so the request asks for one
  more day on each side and the documents of other days are left out.
- Time series (`heartrate`, `ring_battery_level`) cover whole days in the
  local time zone: from the start of `--since` to the end of `--until`,
  requested in windows of at most 30 days (Oura's limit). A sample on a
  window boundary is printed once.
- `ring_configuration` is listed without a range; `personal_info` prints its
  one object.

`ouraring list --help` lists every endpoint.

### `get`

```sh
ouraring get daily_sleep 8f9a5221-639e-4a85-81cb-4065ef23f979
```

Prints one document of a daily collection or `ring_configuration` by its
`id` (take it from a listed document).

### `raw`

```sh
ouraring raw /v2/usercollection/daily_sleep start_date=2026-11-01 end_date=2026-11-07
ouraring --sandbox raw /v2/sandbox/usercollection/daily_readiness start_date=2026-11-01
```

Sends `GET` to any path under `/v2/` with the given `key=value` query
parameters and prints the response as it is, `next_token` included. The path
is used as given, also with `--sandbox`, and dates are not adjusted.

### `sync`

```sh
ouraring sync --out ~/oura --since 2026-01-01      # first run: from --since
ouraring sync --out ~/oura                         # later runs: what is new
ouraring sync --out ~/oura --quiet                 # silent unless something fails
ouraring sync --out ~/oura --endpoints daily_readiness,heartrate
ouraring sync --out ~/oura --since 2025-01-01      # backfill earlier days
ouraring sync --out ~/oura --full --since 2026-11-01  # refetch from --since
```

Keeps a local copy of your Oura data for other tools to read. Nothing is
printed on stdout; stderr gets one line per endpoint and a summary:

```text
ouraring: daily_sleep: 10 fetched, 10 new, 0 updated, 10 total
ouraring: heartrate: 9 fetched, 9 new, 0 updated, 0 removed, 9 day files written
ouraring: synced 2 endpoints into /home/me/oura
```

**Files** (directories mode 0700, files 0600):

| Endpoint | File | One line per | Sorted by |
| --- | --- | --- | --- |
| daily collections | `<out>/<name>.jsonl` | `id` | `day`, then `id` |
| `enhanced_tag`, `rest_mode_period` | `<out>/<name>.jsonl` | `id` | `start_day`, then `id` |
| `ring_configuration` | `<out>/ring_configuration.jsonl` | `id` | `id` |
| `heartrate` | `<out>/heartrate/YYYY-MM-DD.jsonl` | `timestamp` + `source` | `timestamp`, then `source` |
| `ring_battery_level` | `<out>/ring_battery_level/YYYY-MM-DD.jsonl` | `timestamp` | `timestamp` |

Each line is a document as Oura sent it, every field and value, unknown
fields included, written as compact JSON with sorted keys. Numbers keep
Oura's spelling exactly (`1.10` stays `1.10`, `1e3` stays `1e3`). File names use
Oura's spelling (`vO2_max.jsonl`). Series files are split by the UTC date of `timestamp`.
Documents without a string day field sort first. Heart-rate samples are told
apart by `source` as well, because two measurements (say `workout` and
`awake`) can report the same instant.

**What readers can rely on** (the layout is kept stable across versions):

- The files and directories in the table above, with those names.
- One JSON document per line, newline-terminated, holding every field Oura
  sent for it, unknown fields included; at most one line per "One line per"
  key, sorted as "Sorted by" says.
- Every value is kept exactly: strings and booleans as Oura sent them, and
  numbers with Oura's spelling, digit for digit (`1.10`, `1e3`, `-0.0` and
  integers beyond 64 bits are written as received, never rounded or
  reformatted). Only the layout of a line is normalized: object keys are
  sorted and there is no whitespace between tokens. Readers should still
  parse lines as JSON rather than rely on key order or string escapes.
- Each file is replaced atomically (see "Safety" below): a reader sees the
  whole old file or the whole new one, never a partial write.
- New endpoints add new `<name>.jsonl` files or `<name>/` directories, so
  ignore names you do not know.
- Names that start with a dot (`.ouraring-sync.lock`, temporary
  `.<name>.<pid>.tmp` files, and possibly state files in future versions)
  belong to `ouraring`. Readers must ignore them and must not create, edit
  or delete them.

**Never written:** `personal_info` (age, weight, height, sex, email). It
identifies you, and the directory is meant to be read by other tools; naming
it in `--endpoints` is an error. Use `ouraring list personal_info` to see it.

**What each run fetches:**

- First run of an endpoint (no file, or no series directory): from `--since`,
  which is then required, through today.
- Later runs: from 7 days before the newest stored day (series: 2 UTC days
  before the newest day file), because Oura revises recent days, through
  today. An endpoint that was synced but had no data refetches the last 7
  (series: 2) days.
- `--since` on a later run only moves the start earlier (backfill).
- `--full` ignores what is stored and refetches from `--since`.
- `ring_configuration` is fetched whole every run.
- Today is always included: requests end tomorrow (series: at the start of
  tomorrow, UTC). Daily collections also start a day before the first wanted
  day, since some endpoints leave out the `start_date` day; what comes back
  is stored whatever its day.
- Series are requested in windows of at most 30 days, each written before the
  next is fetched; an interrupted backfill resumes where it stopped.

**Merging:** a fetched document replaces the stored one with the same `id`;
stored documents that were not fetched stay, so nothing is lost outside the
fetched range, even with `--full`. A series day that the response covers is
replaced by what Oura now has for that time; samples of the same day outside
the requested time stay, and days the response says nothing about are not
touched. A run against unchanged data rewrites no file.

**Upgrading from 0.3:** `ouraring` 0.3 wrote numbers as its JSON library
spells them, which can differ from Oura's (`1.10` as `1.1`, `1e3` as
`1000.0`, and rarely the last digit of a long float). Existing files stay
valid and lines that are not refetched stay as they are. A refetched
document whose stored spelling differs from Oura's is replaced by Oura's
(once; it counts as updated), and a document whose spelling already agrees
causes no rewrite. To correct older lines too, run once with
`--full --since <your first day>`.

**Safety:**

- Every file is written to a temporary file in the same directory, flushed to
  disk and renamed over the old one. Readers always see a complete file, old
  or new; a reader that has the old file open keeps reading the old file.
  Temporary files (`.<name>.<pid>.tmp`) left by a crash are deleted by the
  next run and never read as data.
- A run holds an exclusive lock on `<out>/.ouraring-sync.lock`. A second run
  started meanwhile fails at once (exit 1) instead of waiting.
- An endpoint that fails (a missing scope, an endpoint the account lacks, a
  stored line that does not parse) is reported, its files are left as they
  were, and the others still sync; the exit status is then 1. A corrupt line
  is reported by file and line number and never dropped: fix or delete it.
- Oura's rate limit, or a missing or rejected login, stops the run, since the
  other endpoints would fail the same way.

**Running it daily** with a systemd user timer:

```ini
# ~/.config/systemd/user/oura-sync.service
[Service]
Type=oneshot
ExecStart=%h/.cargo/bin/ouraring sync --out %h/oura --quiet

# ~/.config/systemd/user/oura-sync.timer
[Timer]
OnCalendar=*-*-* 06:30
Persistent=true

[Install]
WantedBy=timers.target
```

`systemctl --user enable --now oura-sync.timer`. Or from cron:
`30 6 * * * $HOME/.cargo/bin/ouraring sync --out $HOME/oura --quiet`.

**Reading the files:** open a file and read it to the end; files are replaced,
never appended to or edited in place, so what you read is always one complete
version, even while a sync runs. Do not write into the directory. For
example, one day's readiness and that day's lowest resting heart rate:

```sh
jq -c 'select(.day == "2026-12-05") | {day, score}' ~/oura/daily_readiness.jsonl
jq -s 'map(select(.source == "rest") | .bpm) | min' ~/oura/heartrate/2026-12-05.jsonl
```

## Files

| File | Written by | Mode |
| --- | --- | --- |
| `~/.config/ouraring/client.env` | you | 0600 (a warning otherwise) |
| `~/.config/ouraring/tokens.json` | `login`, token refresh | 0600 |
| `~/.config/ouraring/tokens.json.lock` | token refresh | empty; a lock, so processes refresh one at a time |
| `<out>/...` | `sync` | files 0600, directories 0700 |

`$XDG_CONFIG_HOME/ouraring/` replaces `~/.config/ouraring/` when
`XDG_CONFIG_HOME` is set. A configuration directory that `ouraring` creates
gets mode 0700. `logout` deletes `tokens.json` and its lock. Oura's refresh tokens are single-use, so a new
token is saved before it is used; do not copy `tokens.json` between
machines that both run `ouraring`.

## Output

- `list` prints **JSON Lines** on stdout: each document as one line of compact
  JSON, with every field Oura sent (including ones this version does not know).
  Closing the pipe early (`| head`) is not an error.
- `get` and `raw` print one JSON document, pretty-printed when stdout is a
  terminal and compact otherwise.
- Every command writes values exactly as Oura sent them, numbers with
  Oura's spelling (`1.10` stays `1.10`); object keys are sorted.
- `sync` prints nothing on stdout.
- Everything else (prompts, progress, warnings, errors) goes to stderr as
  `ouraring: <message>`. Errors say what happened and what to do.
- Tokens, the client secret and the PKCE verifier are never printed.

```sh
ouraring list daily_sleep --since 2026-11-01 | jq -r '[.day, .score] | @tsv'
```

**Exit status:** 0 on success; 1 on a failure (a request, the network, a
missing login or scope, a file, or a `sync` in which any endpoint failed); 2
on invalid arguments (an unknown option or endpoint, a malformed date, a
command `--sandbox` cannot serve).

## Testing overrides

These environment variables point `ouraring` at a mock server. They exist for
this project's tests and are not meant for normal use:
`OURARING_API_BASE_URL` (API origin), `OURARING_AUTHORIZE_URL`,
`OURARING_TOKEN_URL`, `OURARING_REVOKE_URL` (OAuth endpoints),
`OURARING_NO_BROWSER=1` (do not start a browser on `login`), and
`OURARING_NOW` (an RFC 3339 instant used as the current time). They are read
from the environment only, never from `client.env`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
