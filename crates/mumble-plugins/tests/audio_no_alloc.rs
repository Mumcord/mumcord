//! The taps run on Mumcord's audio threads, so they must not allocate or free (CLAUDE.md
//! real-time rule, FR-19.51a), also not while plugins with audio access come and go. A counting
//! global allocator checks it; counts are per thread, so the helper side and the thread that
//! adds and removes bridges do not interfere.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mumcord_mumble_plugins::audio::serve::{AudioThread, Callbacks};
use mumcord_mumble_plugins::audio::{AudioBridge, AudioHub, FRAME_SAMPLES};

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

/// # Safety
/// `pcm` holds `samples × channels` values.
unsafe extern "C" fn halve_input(
    pcm: *mut i16,
    samples: u32,
    channels: u16,
    _: u32,
    _: bool,
) -> bool {
    // SAFETY: see the function contract.
    let pcm = unsafe { slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    pcm.iter_mut().for_each(|s| *s /= 2);
    true
}

/// # Safety
/// `pcm` holds `samples × channels` values.
unsafe extern "C" fn halve_source(
    pcm: *mut f32,
    samples: u32,
    channels: u16,
    _: u32,
    _: bool,
    _: u32,
) -> bool {
    // SAFETY: see the function contract.
    let pcm = unsafe { slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    pcm.iter_mut().for_each(|s| *s /= 2.0);
    true
}

/// # Safety
/// `pcm` holds `samples × channels` values.
unsafe extern "C" fn halve_output(pcm: *mut f32, samples: u32, channels: u16, _: u32) -> bool {
    // SAFETY: see the function contract.
    let pcm = unsafe { slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    pcm.iter_mut().for_each(|s| *s /= 2.0);
    true
}

/// A slow plugin as well: misses and stalls are counted on the audio thread too.
unsafe extern "C" fn slow_output(_: *mut f32, _: u32, _: u16, _: u32) -> bool {
    std::thread::sleep(Duration::from_millis(15));
    false
}

#[test]
fn the_taps_never_allocate_while_plugins_come_and_go() {
    let dir = tempfile::tempdir().expect("a folder for the shared files");
    let callbacks = [
        Callbacks {
            input: Some(halve_input),
            source: Some(halve_source),
            output: Some(halve_output),
        },
        Callbacks {
            output: Some(slow_output),
            ..Callbacks::default()
        },
    ];
    let mut plugins = Vec::new();
    for callbacks in callbacks {
        let bridge = Arc::new(AudioBridge::create_in(dir.path()).expect("the shared file"));
        let path = bridge.path().expect("its file");
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .expect("the shared file opens");
        // SAFETY: the callbacks are plain functions of this test.
        let thread = unsafe { AudioThread::start(&file, callbacks) }.expect("the audio thread");
        bridge.activate(callbacks.lanes());
        plugins.push((bridge, thread));
    }
    let hub = Arc::new(AudioHub::default());
    let mut input = hub.input_tap();
    let mut mix = hub.mix_tap();

    // Another thread adds and removes the plugins all the time, as the engine does when the
    // user switches "Audio access".
    let running = Arc::new(AtomicBool::new(true));
    let churn = std::thread::spawn({
        let hub = hub.clone();
        let bridges: Vec<_> = plugins.iter().map(|(bridge, _)| bridge.clone()).collect();
        let running = running.clone();
        move || {
            while running.load(Ordering::Relaxed) {
                for bridge in &bridges {
                    hub.add(bridge.clone());
                    std::thread::sleep(Duration::from_millis(7));
                }
                for bridge in &bridges {
                    hub.remove(bridge);
                    hub.sweep();
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    });

    let mut mic = [0.25; FRAME_SAMPLES];
    let mut voices = [[0.5; FRAME_SAMPLES]; 3];
    let (mut left, mut right) = ([0.1; FRAME_SAMPLES], [0.2; FRAME_SAMPLES]);
    let before = heap_calls();
    for _ in 0..200 {
        input.process(&mut mic, true);
        mix.begin();
        for (slot, voice) in voices.iter_mut().enumerate() {
            mix.source(slot, slot as u32 + 10, voice);
        }
        mix.end();
        mix.output(&mut left, &mut right);
        std::thread::sleep(Duration::from_millis(2));
    }
    let calls = heap_calls() - before;
    running.store(false, Ordering::Relaxed);
    churn.join().expect("the churn thread");
    assert_eq!(calls, 0, "the taps allocated or freed {calls} times");
    let frames: u64 = plugins.iter().map(|(b, _)| b.stats().frames()).sum();
    assert!(frames > 0, "no frame ever reached a plugin");
}
