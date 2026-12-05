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
`personal_info`.

### `login`

```sh
ouraring login                      # opens the browser, waits on 127.0.0.1:8765
ouraring login --manual             # paste the redirect instead (containers, SSH)
ouraring login --scopes daily,heartrate
```

Opens Oura's authorization page (PKCE, random `state`) and receives the
redirect on `127.0.0.1` at the redirect URI's port and path. The tokens are
stored in `~/.config/ouraring/tokens.json` (mode 0600) and refreshed by the
other commands when they expire. Without `--scopes`, every scope is requested.
`--port` listens on another port than the redirect URI's (for port
forwarding); `--timeout` (default 300 seconds) bounds the wait.

With `--manual`, open the printed URL anywhere, approve, and paste the address
the browser was sent to (the page itself may fail to load).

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
  ...) send the days as `start_date` / `end_date`.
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
`OURARING_NO_BROWSER=1` (do not start a browser on `login`). They are read from
the environment only, never from `client.env`.

## License

MIT OR Apache-2.0. See the [repository](https://github.com/yoshiori/oura-rs).
