//! The device loopback on Windows and macOS against the real default output device: a tone
//! Mumcord's test plays there must come back as the system reference (specs/20, phase C/D).
//! Needs an output device, so it only runs on request:
//! `cargo test -p mumcord-audio --test system_capture_loopback -- --ignored`.
#![cfg(any(windows, target_os = "macos"))]

use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use mumcord_audio::FRAME_SAMPLES;
use mumcord_audio::dsp::{DspChain, DspControls, echo_reference};
use mumcord_audio::io::system_capture::{self, SystemCapture};

/// A 440 Hz tone on the default output device, at the device's own format.
fn play_tone() -> cpal::Stream {
    let device = cpal::default_host()
        .default_output_device()
        .expect("an output device");
    let config = device.default_output_config().expect("output config");
    assert_eq!(
        config.sample_format(),
        cpal::SampleFormat::F32,
        "the shared mix format is float"
    );
    let channels = usize::from(config.channels());
    let rate = config.sample_rate() as f32;
    let mut phase = 0.0f32;
    let stream = device
        .build_output_stream(
            config.into(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for frame in data.chunks_mut(channels) {
                    let sample = (phase * TAU).sin() * 0.05;
                    phase = (phase + 440.0 / rate).fract();
                    frame.fill(sample);
                }
            },
            |error| eprintln!("tone stream error: {error}"),
            None,
        )
        .expect("tone stream");
    stream.play().expect("tone plays");
    stream
}

#[test]
#[ignore = "plays a tone on the real output device"]
fn a_tone_on_the_output_device_becomes_the_system_reference() {
    assert_eq!(system_capture::availability(), Ok(()));
    let _tone = play_tone();

    let controls = Arc::new(DspControls::default());
    controls.set_system_echo_reference(true);
    let (_own, own_consumer) = echo_reference();
    let (producer, consumer) = echo_reference();
    let mut chain = DspChain::new(controls.clone(), own_consumer).with_system_reference(consumer);

    let opened = Instant::now();
    let capture = SystemCapture::open(producer, None)
        .map_err(|(_, e)| e.code())
        .expect("capture opens");
    eprintln!("opened in {:?}", opened.elapsed());
    let (input, mut output) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
        chain.process(&input, &mut output);
    }

    let stats = capture.stats();
    eprintln!(
        "capture: {stats:?}; fed to the canceller: {}; fallbacks: {}",
        controls.system_reference_frames(),
        controls.system_reference_fallbacks()
    );
    assert_eq!(capture.failure(), None);
    assert!(controls.system_reference_active(), "the canceller uses it");
    assert!(stats.frames >= 200, "frames arrive in real time");
    assert!(stats.frames <= 320, "at 48 kHz, not faster");
    assert!(
        stats.frames_with_signal * 2 >= stats.frames,
        "the tone comes back"
    );
    assert!(capture.close().is_some(), "the ring end comes back");
}
