// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Installed only in the allocation and poll probe. Count from just before
//! the backend starts until both streams and outstanding device work finish.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

struct Allocator;
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static POLLS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forward each request with its original layout. Both counters are
// allocation-free and neither retains nor modifies allocator pointers.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

pub(super) fn poll() {
    POLLS.fetch_add(1, Relaxed);
}

pub(super) fn replay() -> eyre::Result<()> {
    let images = crate::program::load(crate::PLAYBACK)?;
    let backend = crate::Backend::new();
    let before = ALLOCATIONS.load(Relaxed);
    backend.run(images)?;
    let allocations = ALLOCATIONS.load(Relaxed) - before;
    println!("allocations {allocations}\npolls {}", POLLS.load(Relaxed));
    Ok(())
}
