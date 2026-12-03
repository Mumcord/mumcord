//! Speech Dispatcher backend (Linux and FreeBSD): the service's own text protocol (SSIP) over
//! its socket in the user's session. No C library is linked, so Mumcord starts and works on
//! a computer without Speech Dispatcher; read aloud is then "not installed" (FR-22.47).

use std::io::ErrorKind;
use std::time::Duration;

use ssip_client_async::fifo::asynchronous_tokio::Builder;
use ssip_client_async::tokio::AsyncClient;
use ssip_client_async::{
    ClientName, ClientScope, MessageScope, NotificationType, OK_CLIENT_NAME_SET,
    OK_NOTIFICATION_SET, OK_RATE_SET, OK_RECEIVING_DATA, OK_VOICE_SET, OK_VOLUME_SET, Response,
};
use tokio::io::{BufReader, BufWriter};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::watch;

use crate::{
    Availability, CALL_TIMEOUT, Outcome, SPEAK_TIMEOUT, Unavailable, Utterance, Voice, timed,
};

type Client = AsyncClient<BufReader<OwnedReadHalf>, BufWriter<OwnedWriteHalf>>;

/// How long `speech-dispatcher --spawn` may take to start the service.
const SPAWN_TIMEOUT: Duration = Duration::from_secs(5);

/// The connection to Speech Dispatcher, opened on first use and again after a failure.
#[derive(Default)]
pub(crate) struct Dispatcher {
    client: Option<Client>,
    /// Voice set on the connection; `None` is the service's default.
    voice: Option<String>,
}

impl Dispatcher {
    pub(crate) async fn check(&mut self) -> Availability {
        // A fresh connection, so a service that was installed or restarted meanwhile is found.
        self.client = None;
        let result = self.voices().await;
        if result.is_err() {
            self.client = None;
        }
        result
    }

    async fn voices(&mut self) -> Availability {
        let client = self.connected().await?;
        let voices = timed(async {
            client.list_synthesis_voices().await.map_err(failed)?;
            client.receive_synthesis_voices().await.map_err(failed)
        })
        .await?;
        let voices: Vec<Voice> = voices
            .into_iter()
            .map(|v| Voice {
                language: language_tag(v.language.as_deref(), v.dialect.as_deref()),
                id: v.name.clone(),
                name: v.name,
            })
            .collect();
        if voices.is_empty() {
            return Err(Unavailable::NoVoice);
        }
        Ok(crate::sorted(voices))
    }

    /// The open connection, connecting (and starting the service) when there is none.
    async fn connected(&mut self) -> Result<&mut Client, Unavailable> {
        if self.client.is_none() {
            self.client = Some(connect().await?);
            self.voice = None;
        }
        self.client.as_mut().ok_or(Unavailable::NotResponding)
    }

    pub(crate) async fn speak(
        &mut self,
        utterance: &Utterance,
        stop: &mut watch::Receiver<u64>,
    ) -> Outcome {
        // Going back to the default voice needs a fresh connection: SSIP has no "reset".
        if utterance.voice.is_none() && self.voice.is_some() {
            self.client = None;
        }
        match self.try_speak(utterance, stop).await {
            Ok(outcome) => outcome,
            Err(reason) => {
                self.client = None;
                Outcome::Failed(reason)
            }
        }
    }

    async fn try_speak(
        &mut self,
        utterance: &Utterance,
        stop: &mut watch::Receiver<u64>,
    ) -> Result<Outcome, Unavailable> {
        let wanted = utterance.voice.clone();
        let change_voice = wanted.is_some() && wanted != self.voice;
        let client = self.connected().await?;
        let message = timed(async {
            if let Some(voice) = wanted.as_deref().filter(|_| change_voice) {
                client
                    .set_synthesis_voice(ClientScope::Current, voice)
                    .await
                    .map_err(failed)?
                    .check_status(OK_VOICE_SET)
                    .await
                    .map_err(failed)?;
            }
            client
                .set_rate(ClientScope::Current, rate(utterance.speed_percent))
                .await
                .map_err(failed)?
                .check_status(OK_RATE_SET)
                .await
                .map_err(failed)?;
            client
                .set_volume(ClientScope::Current, volume(utterance.volume_percent))
                .await
                .map_err(failed)?
                .check_status(OK_VOLUME_SET)
                .await
                .map_err(failed)?;
            client
                .speak()
                .await
                .map_err(failed)?
                .check_status(OK_RECEIVING_DATA)
                .await
                .map_err(failed)?;
            client
                .send_lines(&[data_line(&utterance.text)])
                .await
                .map_err(failed)?;
            client.receive_message_id().await.map_err(failed)
        })
        .await?;
        if change_voice {
            self.voice = wanted;
        }
        let client = self.connected().await?;
        let message = message.to_string();
        let ended = async {
            let mut stopped = false;
            loop {
                tokio::select! {
                    response = client.receive() => match response.map_err(failed)? {
                        Response::EventEnd(id) if id.message == message => {
                            return Ok(if stopped { Outcome::Stopped } else { Outcome::Finished });
                        }
                        Response::EventCanceled(id) if id.message == message => {
                            return Ok(Outcome::Stopped);
                        }
                        // Answers to the cancel and events of earlier messages.
                        _ => {}
                    },
                    changed = stop.changed(), if !stopped => {
                        let _ = changed;
                        stopped = true;
                        // `self` is only this connection's messages: a screen reader using the
                        // same service is never cut off.
                        client.cancel(MessageScope::Last).await.map_err(failed)?;
                    }
                }
            }
        };
        tokio::time::timeout(SPEAK_TIMEOUT, ended)
            .await
            .unwrap_or(Err(Unavailable::NotResponding))
    }
}

/// Connects to the session's socket, starting the service the documented way when it does
/// not run yet. A missing `speech-dispatcher` program means "not installed".
async fn connect() -> Result<Client, Unavailable> {
    let client = match open().await {
        Ok(client) => client,
        Err(_) => {
            spawn_service().await?;
            open().await.map_err(|error| {
                tracing::info!(kind = ?error.kind(), "Speech Dispatcher did not start");
                Unavailable::NotInstalled
            })?
        }
    };
    let mut client = client;
    timed(async {
        client
            .set_client_name(ClientName::new("user", "mumcord"))
            .await
            .map_err(failed)?
            .check_status(OK_CLIENT_NAME_SET)
            .await
            .map_err(failed)?;
        for kind in [NotificationType::End, NotificationType::Cancel] {
            client
                .set_notification(kind, true)
                .await
                .map_err(failed)?
                .check_status(OK_NOTIFICATION_SET)
                .await
                .map_err(failed)?;
        }
        Ok(())
    })
    .await?;
    Ok(client)
}

async fn open() -> std::io::Result<Client> {
    tokio::time::timeout(CALL_TIMEOUT, Builder::default().build())
        .await
        .unwrap_or_else(|_| Err(std::io::Error::from(ErrorKind::TimedOut)))
}

async fn spawn_service() -> Result<(), Unavailable> {
    let mut command = tokio::process::Command::new("speech-dispatcher");
    command
        .arg("--spawn")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(SPAWN_TIMEOUT, command.status()).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) if error.kind() == ErrorKind::NotFound => Err(Unavailable::NotInstalled),
        Ok(Err(error)) => {
            tracing::info!(kind = ?error.kind(), "starting Speech Dispatcher failed");
            Err(Unavailable::NotInstalled)
        }
        Err(_) => Err(Unavailable::NotInstalled),
    }
}

/// Any protocol or socket error: the service stopped answering. The error text can carry the
/// service's answer, never message text, but only its kind is logged.
fn failed(error: ssip_client_async::ClientError) -> Unavailable {
    tracing::debug!(
        kind = match error {
            ssip_client_async::ClientError::Io(_) => "io",
            ssip_client_async::ClientError::Ssip(_) => "status",
            _ => "protocol",
        },
        "Speech Dispatcher request failed"
    );
    Unavailable::NotResponding
}

/// SSIP rate -100..100 with 0 as the voice's normal rate: 0.5× → -100, 1.0× → 0, 2.0× → 100.
fn rate(speed_percent: u16) -> i8 {
    let speed = i32::from(speed_percent.clamp(crate::MIN_SPEED_PERCENT, crate::MAX_SPEED_PERCENT));
    let rate = if speed < 100 {
        (speed - 100) * 2
    } else {
        speed - 100
    };
    i8::try_from(rate).unwrap_or(0)
}

/// SSIP volume -100..100: 0 % → -100, 50 % → 0, 100 % → 100.
fn volume(volume_percent: u8) -> i8 {
    let volume = i32::from(volume_percent.min(crate::MAX_VOLUME_PERCENT));
    i8::try_from(volume * 2 - 100).unwrap_or(0)
}

/// The text as one SSIP data line. Line breaks would start new lines and a line of only "."
/// would end the data early, so text can never smuggle protocol commands in.
fn data_line(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if line.starts_with('.') {
        format!(".{line}")
    } else {
        line
    }
}

fn language_tag(language: Option<&str>, dialect: Option<&str>) -> String {
    match (language, dialect) {
        (Some(language), Some(dialect)) if !dialect.is_empty() && dialect != "none" => {
            format!("{language}-{}", dialect.to_uppercase())
        }
        (Some(language), _) => language.to_owned(),
        (None, _) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_maps_to_the_ssip_rate_with_normal_at_zero() {
        assert_eq!(rate(50), -100);
        assert_eq!(rate(100), 0);
        assert_eq!(rate(150), 50);
        assert_eq!(rate(200), 100);
        assert_eq!(rate(10), -100);
        assert_eq!(rate(500), 100);
    }

    #[test]
    fn volume_maps_to_the_ssip_range() {
        assert_eq!(volume(0), -100);
        assert_eq!(volume(70), 40);
        assert_eq!(volume(100), 100);
        assert_eq!(volume(255), 100);
    }

    #[test]
    fn text_cannot_end_the_data_block_or_add_lines() {
        assert_eq!(data_line("."), "..");
        assert_eq!(data_line(".hi"), "..hi");
        assert_eq!(
            data_line("a\r\n.\r\nSET self RATE 100"),
            "a  .  SET self RATE 100"
        );
    }

    #[test]
    fn languages_get_their_dialect() {
        assert_eq!(language_tag(Some("en"), Some("us")), "en-US");
        assert_eq!(language_tag(Some("de"), Some("none")), "de");
        assert_eq!(language_tag(None, None), "");
    }
}

/// Talks to the real Speech Dispatcher of this computer at volume 0; run by hand with
/// `cargo test -p mumcord-speech -- --ignored`.
#[cfg(test)]
mod live {
    use super::*;

    #[tokio::test]
    #[ignore = "needs a running Speech Dispatcher"]
    async fn lists_voices_speaks_and_stops() {
        let mut dispatcher = Dispatcher::default();
        let voices = dispatcher.check().await.expect("voices");
        assert!(!voices.is_empty());
        let (stop_tx, mut stop) = watch::channel(0_u64);
        let utterance = Utterance {
            text: "Read aloud test".into(),
            voice: None,
            speed_percent: 200,
            volume_percent: 0,
        };
        assert_eq!(
            dispatcher.speak(&utterance, &mut stop).await,
            Outcome::Finished
        );
        let long = Utterance {
            text: "This is a long sentence that is stopped before its end. ".repeat(5),
            voice: Some(voices[0].id.clone()),
            ..utterance
        };
        stop.mark_unchanged();
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stop_tx.send_modify(|g| *g += 1);
            stop_tx
        });
        let started = std::time::Instant::now();
        assert_eq!(dispatcher.speak(&long, &mut stop).await, Outcome::Stopped);
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(stopper.await);
    }
}
