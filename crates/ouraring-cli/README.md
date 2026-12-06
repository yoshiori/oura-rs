# ouraring-cli

Command-line client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs),
installed as the `ouraring` binary and built on the
[`ouraring`](https://crates.io/crates/ouraring) library.

This is an unofficial project and is not affiliated with Oura Health Oy.

```sh
cargo install ouraring-cli
ouraring --sandbox list daily_sleep   # fake data, no account needed
```

## Setup

1. Register an application at <https://cloud.ouraring.com/oauth/applications>
   and add the redirect URI `http://localhost:8765/callback` (or another
   `http://localhost:<port>/<path>` URI; it must match character for
   character).
2. Put its credentials in `~/.config/ouraring/client.env` (or
   `$XDG_CONFIG_HOME/ouraring/client.env`), readable only by you
   (`chmod 600`; `ouraring` warns otherwise):

   ```sh
   OURA_CLIENT_ID=your-client-id
   OURA_CLIENT_SECRET=your-client-secret
   # Only if you registered a different redirect URI:
   OURA_REDIRECT_URI=http://localhost:8765/callback
   ```

   The file holds `KEY=value` lines, `#` comments and optionally quoted values.
   Environment variables of the same names take precedence.
3. Run `ouraring login`.

## Commands

```text
ouraring [--sandbox] <command>
```

`--sandbox` uses Oura's sandbox, which serves fake data and needs no
application or login. It does not work with `login`, `logout` or
`personal_info`; `sync --sandbox` works.

### `login`

```sh
ouraring login                      # opens the browser, waits on 127.0.0.1:8765
ouraring login --manual             # paste the redirect instead (containers, SSH)
ouraring login --scopes daily,heartrate
```

Opens Oura's authorization page (PKCE, random `state`) and receives the
redirect on `127.0.0.1` at the redirect URI's port and path. The tokens are
stored in `~/.config/ouraring/tokens.json` (mode 0600) and refreshed by the
other commands when they expire. Without `--scopes`, every scope the library
knows is requested (`ouraring login --help` lists them). A scope name the CLI
does not know is requested as it is, with a warning.
`--port` listens on another port than the redirect URI's (for port
forwarding); `--timeout` (default 300 seconds) bounds the wait.

The port must be free: if another program already listens on it (8765 with
the default redirect URI), `login` fails before opening the browser. Stop that
program, or use `--manual`.

With `--manual`, open the printed URL anywhere, approve, and paste the address
the browser was sent to (the page itself may fail to load). It needs no local
port.

### `logout`

```sh
ouraring logout
```

Revokes the login at Oura and deletes `tokens.json`. The file is deleted even
if Oura cannot be reached; `logout` then says so and exits with status 1.

### `list`

```sh
ouraring list daily_sleep                                       # the last 7 days
ouraring list daily_readiness --since 2026-11-01 --until 2026-11-30
ouraring list heartrate --since 2026-11-01 --until 2026-11-02
ouraring list ring_configuration
ouraring list personal_info
```

`--since` and `--until` are days (`YYYY-MM-DD`), both included. `--until`
defaults to today and `--since` to 7 days before `--until`.

- Daily collections (`daily_sleep`, `sleep`, `workout`, `vO2_max` or `vo2_max`,
  ...) print the documents of those days. Oura's `start_date` / `end_date`
  do not mean the same on every endpoint (production's `daily_activity` and
  `sleep` are shifted by one day), so the request asks for one more day on
  each side and the documents of other days are left out.
- Time series (`heartrate`, `ring_battery_level`) cover whole days in the local
  time zone: from the start of `--since` to the end of `--until`, requested in
  windows of at most 30 days (Oura's limit).
- `ring_configuration` is listed without a range; `personal_info` prints its one
  object.

`ouraring list --help` lists every endpoint.

### `get`

```sh
ouraring get daily_sleep 8f9a5221-639e-4a85-81cb-4065ef23f979
```

Prints one document of a daily collection or `ring_configuration` by its `id`.

### `raw`

```sh
ouraring raw /v2/usercollection/daily_sleep start_date=2026-11-01 end_date=2026-11-07
ouraring --sandbox raw /v2/sandbox/usercollection/daily_sleep start_date=2026-11-01
```

Sends `GET` to any path under `/v2/` with the given query parameters and prints
the response. The path is used as given, also with `--sandbox`.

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
printed on stdout; stderr gets one line per endpoint
(`daily_sleep: 12 fetched, 3 new, 9 updated, 245 total`) and a summary.

**Files** (directories mode 0700, files 0600):

| Endpoint | File | One line per | Sorted by |
| --- | --- | --- | --- |
| daily collections | `<out>/<name>.jsonl` | `id` | `day`, then `id` |
| `enhanced_tag`, `rest_mode_period` | `<out>/<name>.jsonl` | `id` | `start_day`, then `id` |
| `ring_configuration` | `<out>/ring_configuration.jsonl` | `id` | `id` |
| `heartrate` | `<out>/heartrate/YYYY-MM-DD.jsonl` | `timestamp` + `source` | `timestamp`, then `source` |
| `ring_battery_level` | `<out>/ring_battery_level/YYYY-MM-DD.jsonl` | `timestamp` | `timestamp` |

Each line is a document exactly as Oura sent it, as compact JSON with sorted
keys, unknown fields included. File names use Oura's spelling
(`vO2_max.jsonl`). Series files are split by the UTC date of `timestamp`.
Documents without a string day field sort first. Heart-rate samples are told
apart by `source` as well, because two measurements (say `workout` and
`awake`) can report the same instant.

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
  tomorrow, UTC), since the sandbox treats `end_date` as exclusive. Daily
  collections also start a day before the first wanted day, since
  production's `daily_activity` and `sleep` leave out the `start_date` day;
  what comes back is stored whatever its day.
- Series are requested in windows of at most 30 days, each written before the
  next is fetched; an interrupted backfill resumes where it stopped.

**Merging:** a fetched document replaces the stored one with the same `id`;
stored documents that were not fetched stay, so nothing is lost outside the
fetched range, even with `--full`. A series day that the response covers is
replaced by what Oura now has for that time; samples of the same day outside
the requested time stay, and days the response says nothing about are not
touched. A daily run against unchanged data rewrites no file.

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
example, today's readiness and the lowest resting heart rate of a day:

```sh
jq -c 'select(.day == "2026-12-05") | {day, score}' ~/oura/daily_readiness.jsonl
jq -s 'map(select(.source == "rest") | .bpm) | min' ~/oura/heartrate/2026-12-05.jsonl
```

## Output

- `list` prints **JSON Lines** on stdout: each document as one line of compact
  JSON, with every field Oura sent (including ones this version does not know).
  Closing the pipe early (`| head`) is not an error.
- `get` and `raw` print one JSON document, pretty-printed when stdout is a
  terminal and compact otherwise.
- Everything else (prompts, progress, warnings, errors) goes to stderr.
  Errors look like `ouraring: <what happened>; <what to do>`.
- Exit status: 0 on success, 1 on failure, 2 on invalid arguments.

Tokens, the client secret and the PKCE verifier are never printed.

```sh
ouraring list daily_sleep --since 2026-11-01 | jq -r '[.day, .score] | @tsv'
```

## Testing overrides

These environment variables point `ouraring` at a mock server. They exist for
this project's tests and are not meant for normal use:
`OURARING_API_BASE_URL` (API origin), `OURARING_AUTHORIZE_URL`,
`OURARING_TOKEN_URL`, `OURARING_REVOKE_URL` (OAuth endpoints), and
`OURARING_NO_BROWSER=1` (do not start a browser on `login`), and
`OURARING_NOW` (an RFC 3339 instant used as the current time). They are read
from the environment only, never from `client.env`.

## License

MIT OR Apache-2.0. See the [repository](https://github.com/yoshiori/oura-rs).
