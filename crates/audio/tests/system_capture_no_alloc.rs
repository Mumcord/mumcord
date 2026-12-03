//! The capture side of the system echo reference must not allocate or free (specs/20,
//! FR-20.10): what the capture callback does with a buffer touches the heap neither while the
//! send path takes the frames nor while the ring is full and frames are dropped. A counting
//! global allocator checks it; counts are per thread, so parallel tests do not interfere.
//!
//! The send path's side of the hand-over is measured next to the canceller it feeds, in
//! `crates/codec/src/dsp/tests/system_reference.rs` (AC-20.7).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use mumcord_audio::FRAME_SAMPLES;
use mumcord_audio::dsp::{DspChain, DspControls, echo_reference};
use mumcord_audio::io::system_capture::HandOver;

struct Counting;

thread_local! {
    static HEAP_CALLS: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    HEAP_CALLS.with(|count| count.set(count.get() + 1));
}

// SAFETY: forwards every call unchanged to the system allocator; it only counts the calls.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn heap_calls() -> usize {
    HEAP_CALLS.with(Cell::get)
}

/// One callback buffer as PipeWire delivers it: 1024 mono f32 samples, not a multiple of a
/// frame, so frames are cut across buffers.
fn buffer() -> Vec<u8> {
    (0..1024u32)
        .flat_map(|n| ((n as f32 * 0.05).sin() * 0.3).to_le_bytes())
        .collect()
}

#[test]
fn the_capture_callback_does_not_allocate() {
    let controls = Arc::new(DspControls::default());
    controls.set_system_echo_reference(true);
    let (_own, own_consumer) = echo_reference();
    let (producer, consumer) = echo_reference();
    let dropped = producer.dropped_counter();
    let mut chain = DspChain::new(controls.clone(), own_consumer).with_system_reference(consumer);
    let mut hand_over = HandOver::new(producer);
    let buffer = buffer();
    let (input, mut output) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
    let mut in_callback = 0;
    for _ in 0..500 {
        let before = heap_calls();
        hand_over.push_mono_le(&buffer);
        in_callback += heap_calls() - before;
        chain.process(&input, &mut output);
        chain.process(&input, &mut output);
    }
    assert_eq!(
        in_callback, 0,
        "capture callback while the send path drains"
    );
    assert!(controls.system_reference_active());
    assert!(controls.system_reference_frames() > 1000);
    assert_eq!(dropped.load(std::sync::atomic::Ordering::Relaxed), 0);

    // Nobody drains: the ring fills, frames are dropped and counted, nothing waits or allocates.
    let before = heap_calls();
    for _ in 0..100 {
        hand_over.push_mono_le(&buffer);
    }
    assert_eq!(heap_calls() - before, 0, "full ring");
    assert!(dropped.load(std::sync::atomic::Ordering::Relaxed) > 150);
}
