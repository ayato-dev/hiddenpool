//! Locks that a fallen thread does not close for the others.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Whatever stands behind such a lock is changed at once, so it is whole even after a panic.
pub fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a thread has to fall")]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_fallen_thread_does_not_close_the_lock() {
        let value = Arc::new(Mutex::new(1));
        let held = Arc::clone(&value);
        let fallen = std::thread::spawn(move || {
            let _held = held.lock();
            panic!("on purpose");
        });
        assert!(fallen.join().is_err());
        assert_eq!(*lock(&value), 1);
    }
}
