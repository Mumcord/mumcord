//! Windows backend: the WinRT `SpeechSynthesizer` with the installed Windows voices, played by
//! the system media player on the default output device. The older SAPI interface is not used.

use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer};
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::HSTRING;

use crate::native::Platform;
use crate::{Availability, Unavailable, Utterance, Voice};

pub(crate) struct WinRtSpeech {
    player: Option<MediaPlayer>,
}

impl Platform for WinRtSpeech {
    fn open() -> Result<Self, Unavailable> {
        // SAFETY: initialises WinRT for this thread; "already initialised" is fine.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        Ok(Self { player: None })
    }

    fn voices(&mut self) -> Availability {
        let list = SpeechSynthesizer::AllVoices().map_err(failed)?;
        let voices: Vec<Voice> = list
            .into_iter()
            .filter_map(|voice| {
                Some(Voice {
                    id: voice.Id().ok()?.to_string_lossy(),
                    name: voice.DisplayName().ok()?.to_string_lossy(),
                    language: voice.Language().ok()?.to_string_lossy(),
                })
            })
            .collect();
        if voices.is_empty() {
            return Err(Unavailable::NoVoice);
        }
        Ok(crate::sorted(voices))
    }

    fn start(&mut self, utterance: &Utterance) -> Result<(), Unavailable> {
        self.stop();
        let synthesizer = SpeechSynthesizer::new().map_err(failed)?;
        if let Some(id) = utterance.voice.as_deref() {
            let wanted = HSTRING::from(id);
            let voice = SpeechSynthesizer::AllVoices()
                .map_err(failed)?
                .into_iter()
                .find(|v| v.Id().is_ok_and(|v| v == wanted));
            if let Some(voice) = voice {
                synthesizer.SetVoice(&voice).map_err(failed)?;
            }
        }
        synthesizer
            .Options()
            .and_then(|o| o.SetSpeakingRate(utterance.speed()))
            .map_err(failed)?;
        // Plain text only: the SSML variant is never used (FR-22.16).
        let stream = synthesizer
            .SynthesizeTextToStreamAsync(&HSTRING::from(utterance.text.as_str()))
            .and_then(|op| op.join())
            .map_err(failed)?;
        let source = MediaSource::CreateFromStream(&stream, &stream.ContentType().map_err(failed)?)
            .map_err(failed)?;
        let player = MediaPlayer::new().map_err(failed)?;
        player.SetSource(&source).map_err(failed)?;
        player.SetVolume(utterance.volume()).map_err(failed)?;
        player.Play().map_err(failed)?;
        self.player = Some(player);
        Ok(())
    }

    fn speaking(&mut self) -> bool {
        self.player
            .as_ref()
            .and_then(|p| p.PlaybackSession().ok())
            .and_then(|s| s.PlaybackState().ok())
            .is_some_and(|state| {
                state == MediaPlaybackState::Playing
                    || state == MediaPlaybackState::Opening
                    || state == MediaPlaybackState::Buffering
            })
    }

    fn stop(&mut self) {
        if let Some(player) = self.player.take() {
            let _ = player.Pause();
            let _ = player.Close();
        }
    }
}

/// Only the error code is logged; WinRT messages never carry the text.
fn failed(error: windows::core::Error) -> Unavailable {
    tracing::debug!(code = error.code().0, "Windows speech request failed");
    Unavailable::NotResponding
}
