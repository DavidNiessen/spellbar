//! The plugin runtime's memory, metered by its allocator.
//!
//! QuickJS checks its own memory limit before it asks the allocator, and reports running out
//! as `InternalError: out of memory`, or, when not even that error fits in what is left, by
//! throwing `null`. Which of the two a plugin gets depends on how the system's allocator
//! rounds sizes. The allocator here keeps the limit instead of QuickJS and notes when it
//! refused memory, so running out is known for certain on every system.

use std::cell::Cell;
use std::rc::Rc;

use rquickjs::allocator::{Allocator, RustAllocator};

/// The bytes the runtime holds, its limit, and whether the limit refused anything.
#[derive(Debug, Default)]
pub(crate) struct Meter {
    used: Cell<usize>,
    /// `0`: no limit.
    limit: Cell<usize>,
    refused: Cell<bool>,
}

impl Meter {
    /// The most the runtime may hold from now on (`0`: no limit).
    pub(crate) fn set_limit(&self, bytes: usize) {
        self.limit.set(bytes);
    }

    /// Forgets earlier refusals, at the start of a call.
    pub(crate) fn begin(&self) {
        self.refused.set(false);
    }

    /// Whether memory was refused since [`Meter::begin`].
    pub(crate) fn refused(&self) -> bool {
        self.refused.get()
    }

    /// Whether `more` bytes fit, noting a refusal when they do not.
    fn admits(&self, more: usize) -> bool {
        let limit = self.limit.get();
        let fits = limit == 0 || self.used.get().saturating_add(more) <= limit;
        if !fits {
            self.refused.set(true);
        }
        fits
    }

    fn add(&self, bytes: usize) {
        self.used.set(self.used.get().saturating_add(bytes));
    }

    fn remove(&self, bytes: usize) {
        self.used.set(self.used.get().saturating_sub(bytes));
    }
}

/// Rust's allocator, within the [`Meter`]'s limit.
pub(crate) struct Metered(pub(crate) Rc<Meter>);

// SAFETY: every block comes from `RustAllocator`, which meets the trait's contract; this
// only refuses some requests (with a null pointer, which the contract allows) and counts.
unsafe impl Allocator for Metered {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if !self.0.admits(size) {
            return std::ptr::null_mut();
        }
        let block = RustAllocator.alloc(size);
        if !block.is_null() {
            // SAFETY: `block` was just allocated by `RustAllocator`.
            self.0.add(unsafe { RustAllocator::usable_size(block) });
        }
        block
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        let Some(total) = count.checked_mul(size) else {
            return std::ptr::null_mut();
        };
        if !self.0.admits(total) {
            return std::ptr::null_mut();
        }
        let block = RustAllocator.calloc(count, size);
        if !block.is_null() {
            // SAFETY: `block` was just allocated by `RustAllocator`.
            self.0.add(unsafe { RustAllocator::usable_size(block) });
        }
        block
    }

    unsafe fn dealloc(&mut self, block: *mut u8) {
        // SAFETY: the caller hands back a block of this allocator, which got it from
        // `RustAllocator`.
        unsafe {
            self.0.remove(RustAllocator::usable_size(block));
            RustAllocator.dealloc(block);
        }
    }

    unsafe fn realloc(&mut self, block: *mut u8, new_size: usize) -> *mut u8 {
        // SAFETY: the caller hands over a block of this allocator, which got it from
        // `RustAllocator`; a moved block is `RustAllocator`'s too.
        unsafe {
            let old_size = RustAllocator::usable_size(block);
            if new_size > old_size && !self.0.admits(new_size - old_size) {
                return std::ptr::null_mut();
            }
            let moved = RustAllocator.realloc(block, new_size);
            if !moved.is_null() {
                self.0.remove(old_size);
                self.0.add(RustAllocator::usable_size(moved));
            }
            moved
        }
    }

    unsafe fn usable_size(block: *mut u8) -> usize {
        // SAFETY: as for the caller, the block comes from `RustAllocator`.
        unsafe { RustAllocator::usable_size(block) }
    }
}

#[cfg(test)]
mod tests {
    use rquickjs::{Context, Runtime};

    use super::*;

    fn runtime(limit: usize) -> (Rc<Meter>, Runtime, Context) {
        let meter = Rc::new(Meter::default());
        meter.set_limit(limit);
        let runtime = Runtime::new_with_alloc(Metered(Rc::clone(&meter))).expect("runtime");
        let context = Context::full(&runtime).expect("context");
        (meter, runtime, context)
    }

    #[test]
    fn running_out_is_noted_however_quickjs_reports_it() {
        let (meter, _runtime, context) = runtime(8 * 1024 * 1024);
        meter.begin();
        let failed = context.with(|ctx| {
            ctx.eval::<(), _>("const hoard = []; for (;;) hoard.push(new Array(100000).fill(1));")
                .is_err()
        });
        assert!(failed);
        assert!(meter.refused());
        // Freed again once the script is gone, so the next call starts clean.
        meter.begin();
        let sum: i32 = context.with(|ctx| ctx.eval("1 + 2").expect("runs"));
        assert_eq!(sum, 3);
        assert!(!meter.refused());
    }

    #[test]
    fn a_thrown_null_is_not_running_out() {
        let (meter, _runtime, context) = runtime(8 * 1024 * 1024);
        meter.begin();
        assert!(context.with(|ctx| ctx.eval::<(), _>("throw null").is_err()));
        assert!(!meter.refused());
    }

    #[test]
    fn memory_is_given_back() {
        let (meter, runtime, context) = runtime(0);
        let before = meter.used.get();
        context.with(|ctx| {
            ctx.eval::<(), _>("globalThis.big = new Array(100000).fill(1);")
                .expect("runs");
        });
        assert!(meter.used.get() > before + 100_000);
        context.with(|ctx| {
            ctx.eval::<(), _>("globalThis.big = undefined;")
                .expect("runs");
        });
        runtime.run_gc();
        assert!(meter.used.get() < before + 100_000);
    }
}
