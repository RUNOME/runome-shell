//! Lets other programs ask for a picture or a color of the screen through the desktop portal.

use futures::channel::oneshot;
use serde::{Deserialize, Serialize};
use zbus::{ObjectServer, OwnedObjectPath, Type, as_variant::optional};

use super::portal::{CANCELLED, CHOSEN, Reporter, SharingEvent, answered};
use crate::screenshot::{ColorParts, PictureRequest};

/// The version of the interface that this follows.
const VERSION: u32 = 2;

pub(super) struct PicturePortal(pub Reporter);

#[derive(Debug, Default, Deserialize, Type)]
#[serde(default)]
#[zbus(signature = "a{sv}")]
struct PictureOptions {
    /// Whether the user wants to choose the part of the screen.
    #[serde(with = "optional")]
    interactive: Option<bool>,
    /// Whether the portal knows that the user allows pictures without a question.
    #[serde(with = "optional")]
    permission_store_checked: Option<bool>,
}

impl PictureOptions {
    /// Returns whether a picture may be taken without asking the user.
    fn is_allowed(&self) -> bool {
        self.permission_store_checked == Some(true) && self.interactive != Some(true)
    }
}

#[derive(Debug, Default, Deserialize, Type)]
#[serde(default)]
#[zbus(signature = "a{sv}")]
struct ColorOptions {}

#[derive(Debug, Default, Serialize, Type)]
#[zbus(signature = "a{sv}")]
struct PictureResults {
    #[serde(with = "optional", skip_serializing_if = "Option::is_none")]
    uri: Option<String>,
}

#[derive(Debug, Default, Serialize, Type)]
#[zbus(signature = "a{sv}")]
struct ColorResults {
    #[serde(with = "optional", skip_serializing_if = "Option::is_none")]
    color: Option<ColorParts>,
}

fn response<T>(answer: Option<&T>) -> u32 {
    if answer.is_some() { CHOSEN } else { CANCELLED }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl PicturePortal {
    async fn screenshot(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        _parent_window: &str,
        options: PictureOptions,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<(u32, PictureResults)> {
        let (answer, uri) = oneshot::channel();
        let request = if options.is_allowed() {
            PictureRequest::Screen(answer)
        } else {
            PictureRequest::Chosen(answer)
        };
        self.0.report(SharingEvent::PictureAsked(request));
        let uri = answered(server, &handle, &self.0.wake, uri).await?;
        Ok((response(uri.as_ref()), PictureResults { uri }))
    }

    async fn pick_color(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        _parent_window: &str,
        _options: ColorOptions,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<(u32, ColorResults)> {
        let (answer, color) = oneshot::channel();
        self.0.report(SharingEvent::PictureAsked(PictureRequest::Color(answer)));
        let color = answered(server, &handle, &self.0.wake, color).await?;
        Ok((response(color.as_ref()), ColorResults { color }))
    }

    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        VERSION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_known_permission_skips_the_question() {
        let is_allowed = |interactive, permission_store_checked| {
            let options = PictureOptions {
                interactive,
                permission_store_checked,
            };
            options.is_allowed()
        };
        assert!(is_allowed(None, Some(true)));
        assert!(!is_allowed(Some(true), Some(true)));
        assert!(!is_allowed(None, None));
        assert!(!is_allowed(Some(false), Some(false)));
    }
}
