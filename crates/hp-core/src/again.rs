//! What is done again and again for as long as the program runs.

use std::sync::Arc;
use std::time::Duration;

use hp_domain::Clock;

/// How often somebody looks at the clock on the wall.
const GLANCE: Duration = Duration::from_hours(1);

/// Whether it is time once more. A clock that has gone back must not stop it for ever.
pub(crate) fn is_due(last_ms: i64, every: Duration, now_ms: i64) -> bool {
    let gone_by = now_ms - last_ms;
    gone_by < 0 || u128::from(gone_by.unsigned_abs()) >= every.as_millis()
}

/// Does the `work` as soon as `first` has gone by and then `every` so often, by the clock on the
/// wall: the other one stands still while a Mac is asleep. `false`: it has come to nothing, and is
/// tried again sooner.
pub(crate) async fn again<F: Future<Output = bool>>(
    clock: Arc<dyn Clock>,
    first: Duration,
    every: Duration,
    mut work: impl FnMut() -> F,
) {
    let mut last = None;
    let mut pause = first;
    loop {
        tokio::time::sleep(pause).await;
        pause = GLANCE;
        let now = clock.now_ms();
        if last.is_none_or(|last| is_due(last, every, now)) && work().await {
            last = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

    use super::*;

    const DAY: Duration = Duration::from_hours(24);

    #[derive(Default)]
    struct Wall(AtomicI64);

    impl Wall {
        fn goes_on(&self, time: Duration) {
            let time = i64::try_from(time.as_millis()).unwrap();
            self.0.fetch_add(time, Ordering::Relaxed);
        }
    }

    impl Clock for Wall {
        fn now_ms(&self) -> i64 {
            self.0.load(Ordering::Relaxed)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_time_a_computer_sleeps_counts_and_a_failure_is_not_the_end_of_the_day() {
        let wall = Arc::new(Wall::default());
        let (done, works) = (
            Arc::<AtomicUsize>::default(),
            Arc::new(AtomicBool::new(true)),
        );
        let (counted, asked) = (Arc::clone(&done), Arc::clone(&works));
        let first = Duration::from_mins(2);
        tokio::spawn(again(wall.clone(), first, DAY, move || {
            counted.fetch_add(1, Ordering::Relaxed);
            std::future::ready(asked.load(Ordering::Relaxed))
        }));
        let awake = async |time: Duration| {
            wall.goes_on(time);
            tokio::time::sleep(time).await;
            done.load(Ordering::Relaxed)
        };
        assert_eq!(awake(Duration::from_mins(3)).await, 1);
        assert_eq!(awake(Duration::from_hours(8)).await, 1);
        wall.goes_on(Duration::from_hours(16));
        assert_eq!(awake(GLANCE).await, 2);

        works.store(false, Ordering::Relaxed);
        wall.goes_on(DAY);
        assert_eq!(awake(GLANCE).await, 3);
        assert_eq!(awake(GLANCE).await, 4);
        works.store(true, Ordering::Relaxed);
        assert_eq!(awake(GLANCE).await, 5);
        assert_eq!(awake(GLANCE).await, 5);
    }

    #[test]
    fn a_clock_that_was_set_back_stops_nothing() {
        assert!(!is_due(1000, Duration::from_millis(10), 1009));
        assert!(is_due(1000, Duration::from_millis(10), 1010));
        assert!(is_due(1000, Duration::from_millis(10), 999));
    }
}
