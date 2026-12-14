// Copyright (c) 2019-present Dmitry Stepanov and Fyrox Engine contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

#[allow(dead_code)]
const READ_PANIC_MESSAGE: &str = "read timeout";

#[allow(dead_code)]
const WRITE_PANIC_MESSAGE: &str = "write timeout";

/// Trait for lockable objects that can panic if they take too long
/// to lock. Panicking is preferable over freezing.
pub trait RwLockSafeLock {
    const TIMEOUT: Duration = Duration::from_secs(10);

    type ReadOutput<'a>
    where
        Self: 'a;

    type WriteOutput<'a>
    where
        Self: 'a;

    /// Attempt to read the object, with a limit on how long locking may block for,
    /// panicking if the time limit is exceeded. It panics instead of freezing.
    fn safe_read(&self) -> Self::ReadOutput<'_>;

    /// Attempt to write the object, with a limit on how long locking may block for,
    /// panicking if the time limit is exceeded. It panics instead of freezing.
    fn safe_write(&self) -> Self::WriteOutput<'_>;
}

impl<T: ?Sized> RwLockSafeLock for RwLock<T> {
    type ReadOutput<'a>
        = RwLockReadGuard<'a, T>
    where
        T: 'a;

    type WriteOutput<'a>
        = RwLockWriteGuard<'a, T>
    where
        T: 'a;

    #[cfg(target_arch = "wasm32")]
    fn safe_read(&self) -> Self::ReadOutput<'_> {
        self.read()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn safe_read(&self) -> Self::ReadOutput<'_> {
        self.try_read_for(Self::TIMEOUT).expect(READ_PANIC_MESSAGE)
    }

    #[cfg(target_arch = "wasm32")]
    fn safe_write(&self) -> Self::WriteOutput<'_> {
        self.write()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn safe_write(&self) -> Self::WriteOutput<'_> {
        self.try_write_for(Self::TIMEOUT)
            .expect(WRITE_PANIC_MESSAGE)
    }
}

impl<T: ?Sized> RwLockSafeLock for std::sync::RwLock<T> {
    type ReadOutput<'a>
        = std::sync::LockResult<std::sync::RwLockReadGuard<'a, T>>
    where
        T: 'a;

    type WriteOutput<'a>
        = std::sync::LockResult<std::sync::RwLockWriteGuard<'a, T>>
    where
        T: 'a;

    #[cfg(target_arch = "wasm32")]
    fn safe_read(&self) -> Self::ReadOutput<'_> {
        self.read()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn safe_read(&self) -> Self::ReadOutput<'_> {
        use std::sync::TryLockError;
        let start = std::time::Instant::now();
        loop {
            match self.try_read() {
                Ok(guard) => return Ok(guard),
                Err(TryLockError::WouldBlock) => (),
                Err(TryLockError::Poisoned(err)) => return Err(err),
            }
            std::thread::yield_now();
            if start.elapsed() > Self::TIMEOUT {
                std::panic::panic_any(READ_PANIC_MESSAGE);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn safe_write(&self) -> Self::WriteOutput<'_> {
        self.write()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn safe_write(&self) -> Self::WriteOutput<'_> {
        use std::sync::TryLockError;
        let start = std::time::Instant::now();
        loop {
            match self.try_write() {
                Ok(guard) => return Ok(guard),
                Err(TryLockError::WouldBlock) => (),
                Err(TryLockError::Poisoned(err)) => return Err(err),
            }
            std::thread::yield_now();
            if start.elapsed() > Self::TIMEOUT {
                std::panic::panic_any(WRITE_PANIC_MESSAGE);
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::safelock::test::panic_to_string;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn successful_read_write_parking_lot() {
        let rw_lock = RwLock::new(());
        let read_guard1 = rw_lock.safe_read();
        let read_guard2 = rw_lock.safe_read();
        drop(read_guard1);
        drop(read_guard2);
        drop(rw_lock.safe_write());
    }

    #[test]
    fn successful_read_write_lock_std() {
        let rw_lock = std::sync::RwLock::new(());
        let read_guard1 = rw_lock.safe_read();
        let read_guard2 = rw_lock.safe_read();
        drop(read_guard1);
        drop(read_guard2);
        drop(rw_lock.safe_write());
    }

    #[test]
    fn failed_read_write_lock_parking_lot() {
        let rw_lock = RwLock::new(());
        let read_guard1 = rw_lock.safe_read();
        let read_guard2 = rw_lock.safe_read();
        drop(read_guard1);
        drop(read_guard2);
        let _write_guard1 = rw_lock.safe_write();
        let panic_message = catch_unwind(AssertUnwindSafe(|| rw_lock.safe_write()))
            .expect_err("RwLockSafeLock did not panic");
        let message =
            panic_to_string(panic_message).expect("RwLockSafeLock panicked with wrong type");
        assert_eq!(message, WRITE_PANIC_MESSAGE);
    }

    #[test]
    fn failed_read_write_lock_std() {
        let rw_lock = std::sync::RwLock::new(());
        let read_guard1 = rw_lock.safe_read();
        let read_guard2 = rw_lock.safe_read();
        drop(read_guard1);
        drop(read_guard2);
        let _write_guard1 = rw_lock.safe_write();
        let panic_message = catch_unwind(AssertUnwindSafe(|| rw_lock.safe_write()))
            .expect_err("RwLockSafeLock did not panic");
        let message =
            panic_to_string(panic_message).expect("RwLockSafeLock panicked with wrong type");
        assert_eq!(message, WRITE_PANIC_MESSAGE);
    }
}
