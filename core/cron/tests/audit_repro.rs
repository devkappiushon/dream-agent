#[test]
fn huge_step_does_not_overflow() {
    assert!(dream_cron::CronExpr::parse("1-59/4294967295 * * * *").is_ok());
}
#[test]
fn leap_day_schedule_found_beyond_one_year() {
    // 2027-03-01 UTC; next Feb 29 is 2028-02-29 (~365d) — use 2025-03-01, next is 2028 (~3y)
    let after = 1740787200u64; // 2025-03-01T00:00Z approx
    let e = dream_cron::CronExpr::parse("0 0 29 2 *").unwrap();
    assert!(e.next_after(after).is_some());
}
