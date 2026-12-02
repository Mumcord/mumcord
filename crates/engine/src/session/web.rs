//! Lookups on the web for the UI: link previews, inline images, audio files and the public
//! server list. Each one asks the settings first whether it may go out.

use super::Engine;

impl Engine {
    /// Preview card for a link in a message (FR-1.49, FR-1.50); `None` when previews are
    /// switched off in the settings or there is nothing to show. Nothing is fetched while the
    /// switch is off.
    pub async fn link_preview(&self, url: &str) -> Option<crate::web::LinkPreview> {
        match self.settings() {
            Ok(settings) if settings.link_previews => self.inner.previews.preview(url).await,
            Ok(_) => None,
            Err(e) => {
                tracing::warn!(error = %e, "reading the settings for a link preview failed");
                None
            }
        }
    }

    /// The figures the public server query answers for the `mumble://` link card (issue #175).
    /// Nothing is asked while the link-preview privacy switch is off, or while the user blocks
    /// the person whose message carried the link (issue #140). `refresh` asks a server that
    /// answered before, which is what the card's Retry button does.
    pub async fn server_query(
        &self,
        address: &str,
        port: u16,
        refresh: bool,
    ) -> crate::server_query::QueryOutcome {
        match self.settings() {
            Ok(settings) if settings.link_previews => {
                self.inner.queries.query(address, port, refresh).await
            }
            Ok(_) => crate::server_query::QueryOutcome::NotAllowed,
            Err(e) => {
                tracing::warn!(error = %e, "reading the settings for a server query failed");
                crate::server_query::QueryOutcome::NotAllowed
            }
        }
    }

    /// The public server list (issue #68). Fetched only on this call, which the UI makes when the
    /// user opens the server browser; `agent` names this client honestly.
    pub async fn public_servers(
        &self,
        agent: &str,
    ) -> Result<Vec<crate::public_servers::PublicServer>, crate::public_servers::PublicListError>
    {
        self.inner.public_servers.list(agent).await
    }

    /// Ping, users and user limit of one listed server, paced with all other browser pings;
    /// `None` when it did not answer.
    pub async fn public_server_ping(
        &self,
        host: &str,
        port: u16,
    ) -> Option<crate::server_query::ServerQuery> {
        self.inner.public_servers.ping(host, port).await
    }

    /// An external image or image link from a message, ready to show inline (FR-1.55); `None`
    /// when previews are switched off in the settings (then nothing is fetched) or the image
    /// cannot be shown.
    pub async fn inline_image(&self, url: &str) -> Option<crate::web::InlineImage> {
        match self.settings() {
            Ok(settings) if settings.link_previews => self.inner.previews.inline_image(url).await,
            Ok(_) => None,
            Err(e) => {
                tracing::warn!(error = %e, "reading the settings for an inline image failed");
                None
            }
        }
    }

    /// Format and size of a direct audio link for its player card (issue #260); `None` when
    /// previews are switched off in the settings (then nothing is fetched) or the link is not a
    /// playable audio file.
    pub async fn audio_info(&self, url: &str) -> Option<crate::web::AudioInfo> {
        if !self.previews_allowed("audio info") {
            return None;
        }
        self.inner.previews.audio_info(url).await
    }

    /// The audio file of a direct audio link, fetched after the user clicked play (issue
    /// #260); `None` when previews are switched off or the file cannot be played.
    pub async fn audio_file(&self, url: &str) -> Option<crate::web::AudioFile> {
        if !self.previews_allowed("an audio file") {
            return None;
        }
        self.inner.previews.audio_file(url).await
    }

    /// Whether the link-preview privacy switch allows fetching `what`.
    fn previews_allowed(&self, what: &str) -> bool {
        match self.settings() {
            Ok(settings) => settings.link_previews,
            Err(e) => {
                tracing::warn!(error = %e, "reading the settings for {what} failed");
                false
            }
        }
    }
}
