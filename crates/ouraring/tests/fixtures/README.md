# Test fixtures

Response bodies used by `tests/fixtures.rs` and `tests/endpoints.rs`. They
contain only fake data.

## `sandbox/`: recorded from the Oura sandbox (2026-12-05)

Recorded with:

```sh
curl -A "ouraring-dev/0.1" -H "Authorization: Bearer sandbox" \
  "https://api.ouraring.com/v2/sandbox/usercollection/<path>"
```

Date collections were requested with `start_date=2026-11-01&end_date=2026-11-04`,
datetime series with `start_datetime=2026-11-01T00:00:00Z&end_datetime=2026-11-30T00:00:00Z`,
and `ring_configuration` without parameters. Every response is recorded
verbatim and has `"next_token": null` (the sandbox never paginates). Get-by-ID
answers HTTP 500 for every ID tried, so no document is recorded from the
sandbox (see `daily_sleep_document.json`). The sandbox has no `personal_info`.

| File | Request | Notes |
|---|---|---|
| `daily_activity_list.json` | `daily_activity?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `daily_cardiovascular_age_list.json` | `daily_cardiovascular_age?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. Every `day` is `2021-01-01` despite the requested range. |
| `daily_readiness_list.json` | `daily_readiness?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `daily_resilience_list.json` | `daily_resilience?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `daily_sleep_list.json` | `daily_sleep?start_date=2026-11-01&end_date=2026-11-03` | 2 rows: the sandbox treated `end_date` as exclusive here. (Recorded earlier with this range; the 2026-11-04 range returns 3 rows of the same shape.) |
| `daily_sleep_document.json` | `daily_sleep/daily_sleep-1-2026-11-1` | **Hand-made.** The sandbox answered HTTP 500 for every document ID tried (`daily_sleep` and `daily_activity`, IDs taken from list responses). This file is the first row of `daily_sleep_list.json`, which is the same schema (`PublicDailySleep`). |
| `daily_spo2_list.json` | `daily_spo2?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `daily_stress_list.json` | `daily_stress?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `enhanced_tag_list.json` | `enhanced_tag?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `heartrate_list.json` | `heartrate?start_datetime=2026-11-01T00:00:00Z&end_datetime=2026-11-30T00:00:00Z` | One row per day. The rows deviate from spec 1.43: `timestamp_unix` (required in the spec) is missing, and `producer_timestamp` (not in the spec, always `null`) is present. |
| `rest_mode_period_list.json` | `rest_mode_period?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `ring_battery_level_list.json` | `ring_battery_level?start_datetime=2026-11-01T00:00:00Z&end_datetime=2026-11-30T00:00:00Z` | One row per day. Same deviation as `heartrate`: `timestamp_unix` missing, `producer_timestamp` (always `null`) added. |
| `ring_configuration_list.json` | `ring_configuration` | 1 row. Matches spec 1.43. Its `id` (`ring_configuration-0-2026-12-4`) and `set_up_at` are dated the day before recording, so a re-recording will likely differ. |
| `session_list.json` | `session?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `sleep_list.json` | `sleep?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43; `readiness.contributors` omits the optional `sleep_regularity`. |
| `sleep_time_list.json` | `sleep_time?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `tag_list.json` | `tag?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |
| `vO2_max_list.json` | `vO2_max?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. Every `day` is `2021-01-01` despite the requested range. |
| `workout_list.json` | `workout?start_date=2026-11-01&end_date=2026-11-04` | 3 rows. Matches spec 1.43. |

## Hand-written from the spec

| File | Schema |
|---|---|
| `heartrate_spec.json` | `PublicHeartRateRow` exactly as spec 1.43 describes it, including `timestamp_unix`, one row per `PublicHeartRateSource` value. |
| `personal_info_spec.json` | `PersonalInfoResponse` with every property set (fake values); the sandbox has no `personal_info`. |
