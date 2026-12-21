# Scheduled automation — Dream Agent (Phase 7, System 11)

Cron schedules, implemented in Rust (`core/cron`, `dream-cron`) —
no shelling out to the system cron. Schedules are persisted in
`<data_dir>/schedules.json` and execute while `dream serve` or
`dream schedule run` is running (a 30-second tick loop), or on
demand with `run-now`.

## Commands

```
dream schedule add morning --cron "0 9 * * *" --goal "write a daily digest"
dream schedule add review --cron "0 17 * * mon-fri" --workflow workflows/code-review.json
dream schedule list
dream schedule run-now morning
dream schedule remove morning
dream schedule run        # daemon: tick every 30 s, Ctrl-C to stop
```

A schedule runs exactly one of `--workflow <file>` or
`--goal "<goal>"`. Workflows run through the Phase 6 runner
(checkpoint first, evidence per step); goals run through the
agent runtime (Demo provider unless a key is configured).
Each run updates the schedule's last-run status and next run time.

## Cron expressions

Five fields: `minute hour day-of-month month day-of-week`.

- `*` — every value; `*/15` — every 15th; `9-17` — range;
  `1,15` — list; `9-17/2` — stepped range.
- Names: months `jan`–`dec`, weekdays `sun`–`sat` (Sunday is
  also `7`).
- Day-of-month and day-of-week follow the standard cron rule:
  when both are restricted, a run happens when *either* matches.

Examples: `0 9 * * *` (09:00 daily), `*/30 * * * *` (every 30
minutes), `0 17 * * mon-fri` (17:00 on weekdays),
`0 0 1 * *` (midnight on the 1st).

Invalid expressions are rejected at `add` time with the reason —
a bad schedule is never stored. `next_after` scans minute by
minute for up to 366 days; the local timezone offset is read
once per day of scanning (so DST changes are handled) instead of
spawning a process per minute.

## API and dashboard

- `GET /v1/schedules` — list with next/last run times.
- `POST /v1/schedules` — add (`{"name","cron","kind","target"}`).
- `POST /v1/schedules/run-now` — run one now.
- The dashboard Monitor panel lists schedules with next run,
  last status and run count.

Note: schedules only run while a Dream process is alive. There is
no system-cron integration and no cloud scheduler — if nothing is
running, nothing runs. That is by design (local-first).
