//! Pure host-testable slot math, DST guards, blackout subtraction, and capacity filtering (`#147`).

use super::Interval;

pub fn overlaps(a: Interval, b: Interval, gap_seconds: i64) -> bool {
    a.start < b.end + gap_seconds && b.start < a.end + gap_seconds
}

pub fn slot_at<E>(
    wall_start: i64,
    duration: i64,
    offset: i64,
    now: i64,
    wall: impl Fn(i64) -> Result<i64, E>,
) -> Result<Option<Interval>, E> {
    let start = wall_start - offset;
    let end = start + duration;
    // A wall-clock label can identify no instant or two instants; round-trip both endpoints.
    Ok(
        (start > now && wall(start)? == wall_start && wall(end)? == wall_start + duration)
            .then_some(Interval { start, end }),
    )
}

/// Filter out any candidate slot overlapping an existing booking claim or external busy block.
pub fn subtract_intervals(
    slots: &mut Vec<Interval>,
    busy: &[Interval],
    buffer_seconds: i64,
) {
    slots.retain(|slot| busy.iter().all(|b| !overlaps(*slot, *b, buffer_seconds)));
}

/// Filter out any candidate slot overlapping a blackout window (no extra buffer applied).
pub fn subtract_blackouts(slots: &mut Vec<Interval>, blackouts: &[Interval]) {
    slots.retain(|slot| blackouts.iter().all(|b| !overlaps(*slot, *b, 0)));
}

/// Check whether a resource's capacity accommodates the requested party size.
pub fn capacity_allows(capacity: Option<u16>, party_size: u16) -> bool {
    match capacity {
        Some(cap) => party_size >= 1 && party_size <= cap,
        None => party_size == 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn america_new_york_spring_forward_and_fall_back() {
        // Spring forward: 2026-03-08 02:00 EST jumps to 03:00 EDT (07:00Z).
        let spring = |utc| {
            Ok::<_, ()>(
                utc + if utc >= 7 * 3600 {
                    -4 * 3600
                } else {
                    -5 * 3600
                },
            )
        };
        // Fall back: 2026-11-01 02:00 EDT drops back to 01:00 EST (06:00Z).
        let autumn = |utc| {
            Ok::<_, ()>(
                utc + if utc >= 6 * 3600 {
                    -5 * 3600
                } else {
                    -4 * 3600
                },
            )
        };
        for offset in [-4 * 3600, -5 * 3600] {
            assert_eq!(slot_at(2 * 3600, 900, offset, 0, spring), Ok(None));
            assert_eq!(
                slot_at(3600, 900, offset, 0, autumn),
                Ok(Some(Interval {
                    start: 3600 - offset,
                    end: 4500 - offset,
                }))
            );
        }
        assert_eq!(slot_at(6_300, 900, -5 * 3600, 0, spring), Ok(None));
    }

    #[test]
    fn blackout_and_buffer_subtraction() {
        let mut slots = vec![
            Interval { start: 0, end: 1800 },
            Interval { start: 1800, end: 3600 },
            Interval { start: 3600, end: 5400 },
            Interval { start: 7200, end: 9000 },
        ];
        subtract_blackouts(&mut slots, &[Interval { start: 1800, end: 3600 }]);
        assert_eq!(slots.len(), 3);
        subtract_intervals(&mut slots, &[Interval { start: 3600, end: 5400 }], 900);
        assert_eq!(slots, vec![Interval { start: 0, end: 1800 }, Interval { start: 7200, end: 9000 }]);
    }

    #[test]
    fn capacity_checks() {
        assert!(capacity_allows(Some(4), 1));
        assert!(capacity_allows(Some(4), 4));
        assert!(!capacity_allows(Some(4), 5));
        assert!(!capacity_allows(Some(4), 0));
        assert!(capacity_allows(None, 1));
        assert!(!capacity_allows(None, 2));
    }
}
