# Test fixtures

Response bodies used by `tests/fixtures.rs`. They contain only fake data.

## `sandbox/`: recorded from the Oura sandbox (2026-12-05)

Recorded with:

```sh
curl -A "ouraring-dev/0.1" -H "Authorization: Bearer sandbox" \
  "https://api.ouraring.com/v2/sandbox/usercollection/<path>"
```

| File | Request | Notes |
|---|---|---|
| `daily_sleep_list.json` | `daily_sleep?start_date=2026-11-01&end_date=2026-11-03` | Recorded verbatim. Two rows: the sandbox treated `end_date` as exclusive here. |
| `daily_sleep_document.json` | `daily_sleep/daily_sleep-1-2026-11-1` | **Hand-made.** The sandbox answered HTTP 500 for every document ID tried (`daily_sleep` and `daily_activity`, IDs taken from list responses). This file is the first row of `daily_sleep_list.json`, which is the same schema (`PublicDailySleep`). |
| `heartrate_list.json` | `heartrate?start_datetime=2026-11-01T00:00:00Z&end_datetime=2026-11-30T00:00:00Z` | Recorded verbatim. One row per day. The rows deviate from spec 1.43: `timestamp_unix` (required in the spec) is missing, and `producer_timestamp` (not in the spec, always `null`) is present. |

## Hand-written from the spec

| File | Schema |
|---|---|
| `heartrate_spec.json` | `PublicHeartRateRow` exactly as spec 1.43 describes it, including `timestamp_unix`, one row per `PublicHeartRateSource` value. |
