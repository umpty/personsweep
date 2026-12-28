//! Goes on with the other files when reading one of them hits a fault, of this
//! program or of a library that did not expect a damaged file.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

thread_local! {
    static IS_GUARDED: Cell<bool> = const { Cell::new(false) };
}

/// Whether a panic on this thread is caught, and told with the name of the file.
pub(crate) fn is_guarded() -> bool {
    IS_GUARDED.get()
}

/// Returns nothing when there was a fault. The caller has to tell that.
pub(crate) fn guarded<T>(read: impl FnOnce() -> T) -> Option<T> {
    let was_guarded = IS_GUARDED.replace(true);
    let result = catch_unwind(AssertUnwindSafe(read));
    IS_GUARDED.set(was_guarded);
    result.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_is_nothing_and_ends_nothing() {
        assert_eq!(guarded(|| 1), Some(1));
        let empty: [u8; 0] = [];
        let at = empty.len();
        assert_eq!(guarded(|| guarded(|| empty[at])), Some(None));
        assert!(!is_guarded());
    }
}
