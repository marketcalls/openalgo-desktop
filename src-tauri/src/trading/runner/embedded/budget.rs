//! One run's memory budget: the allocator its QuickJS runtime allocates
//! through.
//!
//! QuickJS answers an allocation over its own limit with an "out of memory"
//! error a script (or the engine) can catch, so the host could not tell a
//! run that outgrew its memory from one whose script failed. This allocator
//! refuses the allocation itself and raises a flag the interrupt handler
//! reads, so the run is stopped, uncatchably, at QuickJS's next check, and
//! the trader is told why.

use rquickjs::allocator::{Allocator, RustAllocator};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Rust's allocator with a ceiling on the bytes held at once.
pub(super) struct Budgeted {
    limit: usize,
    used: usize,
    exhausted: Arc<AtomicBool>,
}

impl Budgeted {
    pub(super) fn new(limit: usize, exhausted: Arc<AtomicBool>) -> Self {
        Self {
            limit,
            used: 0,
            exhausted,
        }
    }

    /// Whether `more` bytes fit; raises the flag when they do not.
    fn admit(&mut self, more: usize) -> bool {
        match self.used.checked_add(more) {
            Some(total) if total <= self.limit => true,
            _ => {
                self.exhausted.store(true, Ordering::SeqCst);
                false
            }
        }
    }
}

// SAFETY: every pointer handed out comes from `RustAllocator`, and every
// pointer taken back is passed to it unchanged; this type only counts.
unsafe impl Allocator for Budgeted {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if size == 0 || !self.admit(size) {
            return ptr::null_mut();
        }
        let p = RustAllocator.alloc(size);
        if !p.is_null() {
            // SAFETY: `p` was just allocated by `RustAllocator`.
            self.used += unsafe { RustAllocator::usable_size(p) };
        }
        p
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        // `RustAllocator::calloc` panics on an overflowing product, and a
        // panic cannot cross QuickJS's C frames: refuse it here instead.
        let Some(total) = count.checked_mul(size) else {
            return ptr::null_mut();
        };
        if total == 0 || !self.admit(total) {
            return ptr::null_mut();
        }
        let p = RustAllocator.calloc(count, size);
        if !p.is_null() {
            // SAFETY: `p` was just allocated by `RustAllocator`.
            self.used += unsafe { RustAllocator::usable_size(p) };
        }
        p
    }

    unsafe fn dealloc(&mut self, ptr: *mut u8) {
        if ptr.is_null() {
            return;
        }
        // SAFETY: the caller hands back a pointer this allocator gave out.
        unsafe {
            self.used = self.used.saturating_sub(RustAllocator::usable_size(ptr));
            RustAllocator.dealloc(ptr);
        }
    }

    unsafe fn realloc(&mut self, ptr: *mut u8, new_size: usize) -> *mut u8 {
        if ptr.is_null() {
            return self.alloc(new_size);
        }
        if new_size == 0 {
            // SAFETY: as for `dealloc`.
            unsafe { self.dealloc(ptr) };
            return ptr::null_mut();
        }
        // SAFETY: the caller hands back a pointer this allocator gave out.
        let old = unsafe { RustAllocator::usable_size(ptr) };
        if new_size > old && !self.admit(new_size - old) {
            return ptr::null_mut();
        }
        // SAFETY: as above; on failure the old block is left as it was.
        let p = unsafe { RustAllocator.realloc(ptr, new_size) };
        if !p.is_null() {
            // SAFETY: `p` was just allocated by `RustAllocator`.
            let now = unsafe { RustAllocator::usable_size(p) };
            self.used = self.used.saturating_sub(old).saturating_add(now);
        }
        p
    }

    unsafe fn usable_size(ptr: *mut u8) -> usize {
        // SAFETY: the caller hands back a pointer this allocator gave out.
        unsafe { RustAllocator::usable_size(ptr) }
    }
}
