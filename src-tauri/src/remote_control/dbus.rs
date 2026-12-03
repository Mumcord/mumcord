//! The D-Bus door of remote control on Linux and FreeBSD (FR-23.34 – FR-23.36, spec 23 §8.4).
//!
//! While "Allow remote control" is on, Mumcord owns `app.mumcord.client.RemoteControl` on the
//! user's session bus and serves one object with the interface `app.mumcord.client.RemoteControl1`.
//! Its methods are the commands of the command line and go through the same rules; its read-only
//! properties are the own state of `status`, with the standard `PropertiesChanged` signal. Only the
//! session bus, never the system bus, and only when that bus is reached through a local socket
//! (FR-23.2). Every call is checked to come from this user (FR-23.4). Mumble's own name
//! `net.sourceforge.mumble.mumble` is deliberately not answered (§8.4). No D-Bus activation file
//! is installed: a call never starts Mumcord (FR-23.36).

use std::sync::Weak;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use zbus::message::{Header, Message};
use zbus::names::ErrorName;
use zbus::{Connection, connection};

use super::channel::Refusal;
use super::protocol::{Call, Command, Exit, Failure, Response, Status};
use super::{RemoteControl, Via};

/// The well-known name, below the application identifier.
pub const NAME: &str = "app.mumcord.client.RemoteControl";
/// The one object.
pub const PATH: &str = "/app/mumcord/client/RemoteControl";
/// The interface; the `1` is its version.
pub const INTERFACE: &str = "app.mumcord.client.RemoteControl1";

/// The bus the door connects to.
#[derive(Debug, Clone)]
pub enum Bus {
    /// The user's session bus.
    Session,
    /// A private bus at this address (tests).
    #[cfg(test)]
    Address(String),
}

/// Property changes are signalled at most this often; faster ones collapse into the latest state
/// (`Talking` at most 10 times per second, §8.4).
const SIGNAL_SPACING: Duration = Duration::from_millis(100);

/// The running door: a task that owns the name while the main switch is on.
pub struct Service {
    switch: watch::Sender<bool>,
    status: watch::Sender<Status>,
    task: JoinHandle<()>,
}

impl Service {
    pub fn start(runtime: &Handle, remote: Weak<RemoteControl>, bus: Bus) -> Self {
        let (switch, on) = watch::channel(false);
        let (status, changes) = watch::channel(Status::default());
        let task = runtime.spawn(run(remote, bus, on, changes));
        Self {
            switch,
            status,
            task,
        }
    }

    /// The own state now; the door signals the properties that changed.
    pub fn publish(&self, status: Status) {
        self.status.send_if_modified(|current| {
            let changed = *current != status;
            *current = status;
            changed
        });
    }

    /// Follows the main switch: on owns the name, off releases it at once (FR-23.6).
    pub fn switch(&self, enabled: bool) {
        self.switch.send_replace(enabled);
    }

    /// Mumcord quits: closing the connection releases the name.
    pub fn stop(self) {
        self.task.abort();
    }
}

/// Owns the name while the switch is on. Runs one step after the other, so switching off and
/// on again quickly can never race two connections for the name.
async fn run(
    remote: Weak<RemoteControl>,
    bus: Bus,
    mut on: watch::Receiver<bool>,
    mut changes: watch::Receiver<Status>,
) {
    loop {
        if on.wait_for(|on| *on).await.is_err() {
            return;
        }
        match connect(&bus, remote.clone()).await {
            Ok(connection) => {
                tracing::info!(
                    name = NAME,
                    interface = INTERFACE,
                    "remote control: D-Bus on"
                );
                report(&remote, true);
                signal_changes(&connection, &remote, &mut on, &mut changes).await;
                if let Err(e) = connection.release_name(NAME).await {
                    tracing::warn!(error = %e, "remote control: releasing the D-Bus name failed");
                }
                drop(connection);
                tracing::info!("remote control: D-Bus off");
                report(&remote, false);
            }
            Err(reason) => {
                // Logged once per switching on; the command line is not affected (FR-23.35).
                tracing::warn!("remote control: D-Bus not available: {reason}");
                report(&remote, false);
                if on.wait_for(|on| !*on).await.is_err() {
                    return;
                }
            }
        }
    }
}

/// Signals property changes until the switch goes off.
async fn signal_changes(
    connection: &Connection,
    remote: &Weak<RemoteControl>,
    on: &mut watch::Receiver<bool>,
    changes: &mut watch::Receiver<Status>,
) {
    let Some(mut signalled) = remote.upgrade().map(|r| r.status()) else {
        return;
    };
    changes.mark_unchanged();
    loop {
        tokio::select! {
            () = switched_off(on) => return,
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
                let status = *changes.borrow_and_update();
                if let Err(e) = signal(connection, signalled, status).await {
                    tracing::warn!(error = %e, "remote control: signalling a D-Bus change failed");
                }
                signalled = status;
                tokio::time::sleep(SIGNAL_SPACING).await;
            }
        }
    }
}

/// Returns once the main switch is off (or the service is gone).
async fn switched_off(on: &mut watch::Receiver<bool>) {
    let _ = on.wait_for(|on| !*on).await.map(drop);
}

/// Sends `PropertiesChanged` for every property that differs between `old` and `new`.
async fn signal(connection: &Connection, old: Status, new: Status) -> zbus::Result<()> {
    let iface = connection
        .object_server()
        .interface::<_, Interface>(PATH)
        .await?;
    let emitter = iface.signal_emitter();
    let object = iface.get().await;
    if old.connected != new.connected {
        object.connected_changed(emitter).await?;
    }
    if old.voice != new.voice {
        object.voice_changed(emitter).await?;
    }
    if old.muted != new.muted {
        object.muted_changed(emitter).await?;
    }
    if old.deafened != new.deafened {
        object.deafened_changed(emitter).await?;
    }
    if old.talking != new.talking {
        object.talking_changed(emitter).await?;
    }
    if old.talk_mode != new.talk_mode {
        object.talk_mode_changed(emitter).await?;
    }
    if old.remote_talk != new.remote_talk {
        object.remote_talk_changed(emitter).await?;
    }
    Ok(())
}

fn report(remote: &Weak<RemoteControl>, ready: bool) {
    if let Some(remote) = remote.upgrade() {
        remote.dbus_ready(ready);
    }
}

/// Connects, serves the interface and takes the name without taking it from anyone else.
async fn connect(bus: &Bus, remote: Weak<RemoteControl>) -> Result<Connection, String> {
    let builder = match bus {
        Bus::Session => {
            let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
            if let Some(address) = address.as_deref()
                && !is_local_address(address)
            {
                return Err("the session bus is not reached through a local socket".to_owned());
            }
            connection::Builder::session()
        }
        #[cfg(test)]
        Bus::Address(address) => connection::Builder::address(address.as_str()),
    };
    builder
        .serve_at(PATH, Interface { remote })
        .name(NAME)
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .build()
        .await
        .map_err(|e| match e {
            zbus::Error::NameTaken => "the name is already taken on the session bus".to_owned(),
            other => other.to_string(),
        })
}

/// Whether every address of the session bus is a local socket (`unix:`), never TCP (FR-23.2).
fn is_local_address(address: &str) -> bool {
    let mut entries = address.split(';').filter(|entry| !entry.trim().is_empty());
    let mut any = false;
    let local = entries.all(|entry| {
        any = true;
        entry.trim_start().starts_with("unix:")
    });
    any && local
}

/// Whether the caller of a method runs as this user: the bus knows the user of each connection
/// (FR-23.4, the second lock beside the bus's own policy).
async fn same_user(connection: &Connection, header: &Header<'_>) -> bool {
    let Some(sender) = header.sender() else {
        return false;
    };
    let proxy = match zbus::fdo::DBusProxy::builder(connection)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
    {
        Ok(proxy) => proxy,
        Err(e) => {
            tracing::warn!(error = %e, "remote control: asking the bus for the caller failed");
            return false;
        }
    };
    proxy
        .get_connection_unix_user(sender.clone().into())
        .await
        .is_ok_and(|uid| uid == crate::private_dir::uid())
}

/// The object on the bus.
struct Interface {
    remote: Weak<RemoteControl>,
}

impl Interface {
    async fn call(
        &self,
        call: Call,
        connection: &Connection,
        header: &Header<'_>,
    ) -> Result<(), Refused> {
        let remote = self.remote.upgrade().ok_or(Refused::OFF)?;
        if !same_user(connection, header).await {
            remote.refused(Refusal::OtherUser, Via::DBus);
            return Err(Refused::OTHER_USER);
        }
        match remote.execute(call, Via::DBus) {
            Some(Response { ok: true, .. }) => Ok(()),
            Some(Response { error, .. }) => Err(Refused::from(error.unwrap_or(Failure::Internal))),
            None => Err(Refused::OFF),
        }
    }

    /// The own state for a property read. `header` is `None` only for Mumcord's own change
    /// signal; a read from the bus is checked like a call (FR-23.4).
    async fn read(
        &self,
        connection: &Connection,
        header: Option<&Header<'_>>,
    ) -> zbus::fdo::Result<Status> {
        let remote = self
            .remote
            .upgrade()
            .ok_or_else(|| zbus::fdo::Error::Failed(Refused::OFF.text.to_owned()))?;
        if let Some(header) = header
            && !same_user(connection, header).await
        {
            remote.refused(Refusal::OtherUser, Via::DBus);
            return Err(zbus::fdo::Error::AccessDenied(
                Refused::OTHER_USER.text.to_owned(),
            ));
        }
        Ok(remote.status())
    }

    async fn command(
        &self,
        command: Command,
        connection: &Connection,
        header: &Header<'_>,
    ) -> Result<(), Refused> {
        self.call(Call::new(command), connection, header).await
    }
}

#[zbus::interface(name = "app.mumcord.client.RemoteControl1")]
impl Interface {
    async fn mute(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::Mute, connection, &header).await
    }

    async fn unmute(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::Unmute, connection, &header).await
    }

    async fn toggle_mute(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::ToggleMute, connection, &header).await
    }

    async fn deafen(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::Deaf, connection, &header).await
    }

    async fn undeafen(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::Undeaf, connection, &header).await
    }

    async fn toggle_deafen(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::ToggleDeaf, connection, &header).await
    }

    async fn start_talking(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::StartTalking, connection, &header)
            .await
    }

    async fn stop_talking(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::StopTalking, connection, &header)
            .await
    }

    async fn show_window(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::Show, connection, &header).await
    }

    async fn hide_window(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::Hide, connection, &header).await
    }

    async fn toggle_window(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        self.command(Command::ToggleWindow, connection, &header)
            .await
    }

    /// Hands a `mumble://` or `mumcord://` link to the link handling (FR-23.24).
    async fn open_url(
        &self,
        url: String,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Refused> {
        let call = Call {
            command: Command::Open,
            link: Some(url),
        };
        self.call(call, connection, &header).await
    }

    #[zbus(property)]
    async fn connected(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Option<Header<'_>>,
    ) -> zbus::fdo::Result<bool> {
        Ok(self.read(connection, header.as_ref()).await?.connected)
    }

    #[zbus(property)]
    async fn voice(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Option<Header<'_>>,
    ) -> zbus::fdo::Result<bool> {
        Ok(self.read(connection, header.as_ref()).await?.voice)
    }

    #[zbus(property)]
    async fn muted(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Option<Header<'_>>,
    ) -> zbus::fdo::Result<bool> {
        Ok(self.read(connection, header.as_ref()).await?.muted)
    }

    #[zbus(property)]
    async fn deafened(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Option<Header<'_>>,
    ) -> zbus::fdo::Result<bool> {
        Ok(self.read(connection, header.as_ref()).await?.deafened)
    }

    #[zbus(property)]
    async fn talking(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Option<Header<'_>>,
    ) -> zbus::fdo::Result<bool> {
        Ok(self.read(connection, header.as_ref()).await?.talking)
    }

    /// `push_to_talk`, `voice_activation` or `continuous`.
    #[zbus(property)]
    async fn talk_mode(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Option<Header<'_>>,
    ) -> zbus::fdo::Result<String> {
        Ok(self
            .read(connection, header.as_ref())
            .await?
            .talk_mode
            .name()
            .to_owned())
    }

    #[zbus(property)]
    async fn remote_talk(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Option<Header<'_>>,
    ) -> zbus::fdo::Result<bool> {
        Ok(self.read(connection, header.as_ref()).await?.remote_talk)
    }
}

/// A refused call: the D-Bus error name and a fixed English text without any private data
/// (FR-23.5, FR-23.36).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    pub name: &'static str,
    pub text: &'static str,
}

impl Refused {
    const OTHER_USER: Self = Self {
        name: "org.freedesktop.DBus.Error.AccessDenied",
        text: "only the same user may control Mumcord",
    };
    const OFF: Self = Self {
        name: "org.freedesktop.DBus.Error.Failed",
        text: "remote control is turned off (Settings → Remote control)",
    };

    fn from(failure: Failure) -> Self {
        let text = |exit: Exit| exit.message().unwrap_or("internal error");
        match failure {
            Failure::NotAllowed => Self {
                name: "app.mumcord.client.RemoteControl1.Error.NotAllowed",
                text: text(Exit::NotAllowed),
            },
            Failure::NotInVoice => Self {
                name: "app.mumcord.client.RemoteControl1.Error.NotInVoice",
                text: text(Exit::NotInVoice),
            },
            Failure::NotApplicable => Self {
                name: "app.mumcord.client.RemoteControl1.Error.NotApplicable",
                text: text(Exit::NotApplicable),
            },
            Failure::Busy => Self {
                name: "app.mumcord.client.RemoteControl1.Error.Busy",
                text: text(Exit::Busy),
            },
            Failure::BadLink | Failure::UnknownCommand => Self {
                name: "org.freedesktop.DBus.Error.InvalidArgs",
                text: "only mumble:// and mumcord:// links can be opened",
            },
            Failure::Internal => Self {
                name: "org.freedesktop.DBus.Error.Failed",
                text: text(Exit::Internal),
            },
        }
    }
}

impl zbus::DBusError for Refused {
    fn create_reply(&self, call: &Header<'_>) -> zbus::Result<Message> {
        Message::error(call, self.name).build(&self.text)
    }

    fn name(&self) -> ErrorName<'_> {
        ErrorName::from_static_str_unchecked(self.name)
    }

    fn description(&self) -> Option<&str> {
        Some(self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_local_session_bus_is_used() {
        assert!(is_local_address("unix:path=/run/user/1000/bus"));
        assert!(is_local_address("unix:abstract=/tmp/dbus-x,guid=1"));
        assert!(is_local_address(
            "unix:path=/run/user/1000/bus;unix:abstract=/tmp/x"
        ));
        assert!(!is_local_address("tcp:host=10.0.0.2,port=1234"));
        assert!(!is_local_address(
            "unix:path=/run/user/1000/bus;tcp:host=localhost,port=1"
        ));
        assert!(!is_local_address("nonce-tcp:host=localhost,port=1"));
        assert!(!is_local_address(""));
    }

    #[test]
    fn errors_carry_the_specified_names_and_fixed_texts() {
        assert_eq!(
            Refused::from(Failure::NotAllowed).name,
            "app.mumcord.client.RemoteControl1.Error.NotAllowed"
        );
        assert_eq!(
            Refused::from(Failure::NotAllowed).text,
            "this command opens the microphone; allow it in Settings → Remote control"
        );
        for (failure, suffix) in [
            (Failure::NotInVoice, "NotInVoice"),
            (Failure::NotApplicable, "NotApplicable"),
            (Failure::Busy, "Busy"),
        ] {
            assert_eq!(
                Refused::from(failure).name,
                format!("{INTERFACE}.Error.{suffix}")
            );
        }
    }
}
