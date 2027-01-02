//! A file to the owner's chat with themselves, through the connected client:
//! its bytes go to WhatsApp encrypted, and a message in the chat says where
//! they are.

use super::db::Linking;
use super::sending::{ANOTHER_PHONE, SEND_TIMEOUT};
use super::{Up, WhatsAppService};
use bytes::Bytes;
use std::future::Future;
use std::time::Duration;
use tokio::time::timeout;
use whatsapp_rust::media::{document_message, image_message, DocumentOptions, ImageOptions};
use whatsapp_rust::prelude::wa;
use whatsapp_rust::upload::{UploadOptions, UploadResponse};
use whatsapp_rust::wacore::download::MediaType;

/// For the whole upload, with what the library tries again.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(150);
/// The largest picture WhatsApp takes as one.
const PICTURE_BYTES: usize = 16 * 1024 * 1024;

/// A file, and what is said of it.
pub(crate) struct ForOwner {
    pub name: String,
    pub mime: &'static str,
    pub bytes: Bytes,
    pub caption: String,
}

impl ForOwner {
    /// As what it is sent: a picture WhatsApp shows, else a document, which
    /// the phone opens with what it has for it.
    fn is_picture(&self) -> bool {
        matches!(self.mime, "image/jpeg" | "image/png") && self.bytes.len() <= PICTURE_BYTES
    }

    /// The message that says where `uploaded` is.
    fn message(&self, uploaded: UploadResponse) -> wa::Message {
        let caption = Some(self.caption.clone()).filter(|caption| !caption.is_empty());
        let mimetype = Some(self.mime.to_string());
        match self.is_picture() {
            true => image_message(
                uploaded,
                ImageOptions {
                    caption,
                    mimetype,
                    ..ImageOptions::default()
                },
            ),
            false => document_message(
                uploaded,
                DocumentOptions {
                    caption,
                    mimetype,
                    file_name: Some(self.name.clone()),
                    ..DocumentOptions::default()
                },
            ),
        }
    }
}

impl WhatsAppService {
    /// Send `file` to the chat with themselves of who linked the phone as
    /// `linking`, where it still goes once its bytes are at WhatsApp.
    ///
    /// SECURITY: through a client of that linking only, as
    /// [`WhatsAppService::send_to_owner`]. Nobody is told of the bytes before
    /// `goes_on` says so, and without the message nobody can read them.
    pub(crate) async fn send_file_to_owner(
        &self,
        linking: &Linking,
        file: ForOwner,
        goes_on: impl Future<Output = bool> + Send,
    ) -> Result<(), &'static str> {
        #[cfg(test)]
        {
            let phone = self.phone.read().clone();
            if let Some(phone) = phone {
                return phone.take_file(linking, file, goes_on).await;
            }
        }
        let up = self.client.read().clone();
        let up = up.filter(|_| self.is_running());
        let Up {
            client,
            linking: of,
        } = up.ok_or("it is not connected")?;
        if of != *linking {
            return Err(ANOTHER_PHONE);
        }
        let own = client.get_pn().map(|jid| jid.to_non_ad());
        let own = own.ok_or("the device does not say whose it is")?;
        let kind = match file.is_picture() {
            true => MediaType::Image,
            false => MediaType::Document,
        };
        let upload = client.upload(file.bytes.to_vec(), kind, UploadOptions::new());
        // SECURITY: what the library says can name the address of the upload.
        let uploaded = match timeout(UPLOAD_TIMEOUT, upload).await {
            Ok(Ok(uploaded)) => uploaded,
            Ok(Err(_)) => return Err("it did not take the file"),
            Err(_) => return Err("the upload took too long"),
        };
        if !goes_on.await {
            return Err("it is for nobody there any more");
        }
        let sending = client.send_message(own, file.message(uploaded));
        match timeout(SEND_TIMEOUT, sending).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(_)) => Err("it did not take the message"),
            Err(_) => Err("the message took too long"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone opens what WhatsApp would not show.
    #[test]
    fn only_what_whatsapp_shows_goes_as_a_picture() {
        let of = |mime: &'static str, bytes: usize| ForOwner {
            name: "openalgo-image-1.png".into(),
            mime,
            bytes: vec![0; bytes].into(),
            caption: String::new(),
        };
        assert!(of("image/png", PICTURE_BYTES).is_picture());
        assert!(of("image/jpeg", 1).is_picture());
        assert!(!of("image/png", PICTURE_BYTES + 1).is_picture());
        for mime in ["image/webp", "image/gif", "video/mp4", "audio/mpeg"] {
            assert!(!of(mime, 1).is_picture(), "{}", mime);
        }
    }
}
