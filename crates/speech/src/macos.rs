//! macOS backend: `AVSpeechSynthesizer` with the voices installed in the system. The older
//! `NSSpeechSynthesizer` is deprecated and not used.

use objc2::rc::Retained;
use objc2_avf_audio::{
    AVSpeechBoundary, AVSpeechSynthesisVoice, AVSpeechSynthesizer, AVSpeechUtterance,
    AVSpeechUtteranceDefaultSpeechRate, AVSpeechUtteranceMaximumSpeechRate,
    AVSpeechUtteranceMinimumSpeechRate,
};
use objc2_foundation::NSString;

use crate::native::Platform;
use crate::{Availability, Unavailable, Utterance, Voice};

pub(crate) struct AvSpeech {
    synthesizer: Retained<AVSpeechSynthesizer>,
}

impl Platform for AvSpeech {
    fn open() -> Result<Self, Unavailable> {
        // SAFETY: creating a synthesizer has no preconditions; it stays on this thread.
        let synthesizer = unsafe { AVSpeechSynthesizer::new() };
        Ok(Self { synthesizer })
    }

    fn voices(&mut self) -> Availability {
        // SAFETY: class method without preconditions; the array and voices are retained.
        let list = unsafe { AVSpeechSynthesisVoice::speechVoices() };
        let voices: Vec<Voice> = list
            .iter()
            .map(|voice| {
                // SAFETY: plain property getters of a valid voice.
                let (id, name, language) =
                    unsafe { (voice.identifier(), voice.name(), voice.language()) };
                Voice {
                    id: id.to_string(),
                    name: name.to_string(),
                    language: language.to_string(),
                }
            })
            .collect();
        if voices.is_empty() {
            return Err(Unavailable::NoVoice);
        }
        Ok(crate::sorted(voices))
    }

    fn start(&mut self, utterance: &Utterance) -> Result<(), Unavailable> {
        let text = NSString::from_str(&utterance.text);
        // SAFETY: the utterance is created from a valid string and configured before it is
        // handed to the synthesizer; rate and volume are within the documented ranges.
        unsafe {
            let spoken = AVSpeechUtterance::speechUtteranceWithString(&text);
            if let Some(id) = utterance.voice.as_deref() {
                let voice = AVSpeechSynthesisVoice::voiceWithIdentifier(&NSString::from_str(id));
                spoken.setVoice(voice.as_deref());
            }
            spoken.setRate(rate(
                utterance.speed(),
                AVSpeechUtteranceMinimumSpeechRate,
                AVSpeechUtteranceDefaultSpeechRate,
                AVSpeechUtteranceMaximumSpeechRate,
            ));
            #[allow(clippy::cast_possible_truncation, reason = "0.0–1.0")]
            spoken.setVolume(utterance.volume() as f32);
            self.synthesizer.speakUtterance(&spoken);
        }
        Ok(())
    }

    fn speaking(&mut self) -> bool {
        // SAFETY: property getter of a valid synthesizer.
        unsafe { self.synthesizer.isSpeaking() }
    }

    fn stop(&mut self) {
        // SAFETY: stopping is allowed at any time.
        unsafe {
            self.synthesizer
                .stopSpeakingAtBoundary(AVSpeechBoundary::Immediate);
        }
    }
}

/// The system's rates are not linear: 1.0× is the default rate, 0.5× halfway to the minimum,
/// 2.0× halfway to the maximum. Tuned by ear in the hands-on check (spec 22 section 13).
#[allow(clippy::cast_possible_truncation, reason = "a speed of 0.5–2.0")]
fn rate(speed: f64, min: f32, default: f32, max: f32) -> f32 {
    let speed = speed as f32;
    if speed < 1.0 {
        default - (default - min) * (1.0 - speed)
    } else {
        default + (max - default) * (speed - 1.0) / 2.0
    }
}
