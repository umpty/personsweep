//! One limit of memory for all threads together. What a file needs is asked for
//! before it is taken, and waits until others have given theirs back.

use std::cell::Cell;
use std::io;
use std::rc::Rc;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// All threads together.
const ALL: u64 = 256 << 20;
/// One file, with everything that is open inside it.
pub(crate) const ONE: u64 = 256 << 20;

struct State {
    used: u64,
    /// Whether one file goes on above the limit. It holds something that others
    /// wait for, so it has to come to its end.
    is_over: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    used: 0,
    is_over: false,
});
static RETURNED: Condvar = Condvar::new();

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one file has, with all that is open inside it. Copies are of the same one.
#[derive(Clone, Default)]
pub(crate) struct Share(Rc<Held>);

#[derive(Default)]
struct Held {
    size: Cell<u64>,
    is_over: Cell<bool>,
}

/// A part of the memory of a file, given back at its end.
pub(crate) struct Lease {
    share: Share,
    size: u64,
}

impl Share {
    /// Asks for memory, and waits for it. Fails when it is more than one file gets.
    pub(crate) fn take(&self, size: u64) -> io::Result<Lease> {
        let mut lease = self.nothing();
        lease.grow(size)?;
        Ok(lease)
    }

    /// A lease that can grow.
    pub(crate) fn nothing(&self) -> Lease {
        Lease {
            share: self.clone(),
            size: 0,
        }
    }
}

impl Lease {
    pub(crate) fn grow(&mut self, size: u64) -> io::Result<()> {
        let held = &self.share.0;
        if held.size.get() + size > ONE {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let mut state = state();
        while state.used + size > ALL && !held.is_over.get() {
            if held.size.get() > 0 && !state.is_over {
                state.is_over = true;
                held.is_over.set(true);
            } else {
                state = RETURNED.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
        }
        state.used += size;
        held.size.set(held.size.get() + size);
        self.size += size;
        Ok(())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let held = &self.share.0;
        held.size.set(held.size.get() - self.size);
        let mut state = state();
        state.used -= self.size;
        if held.size.get() == 0 && held.is_over.replace(false) {
            state.is_over = false;
        }
        drop(state);
        RETURNED.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn many_files_never_have_more_than_the_limit_and_all_come_to_an_end() {
        thread::scope(|scope| {
            for thread in 0..16_u64 {
                scope.spawn(move || {
                    for round in 0..200 {
                        let share = Share::default();
                        let sizes = (0..4).map(|part| ((thread * 7 + round + part) % 60) << 20);
                        let leases: Vec<Lease> =
                            sizes.map(|size| share.take(size).unwrap()).collect();
                        assert!(state().used <= ALL + ONE);
                        drop(leases);
                        assert_eq!(share.0.size.get(), 0);
                    }
                });
            }
        });
        let share = Share::default();
        let lease = share.take(ONE).unwrap();
        assert!(share.take(1).is_err());
        drop(lease);
        assert!(share.take(1).is_ok());
    }
}
