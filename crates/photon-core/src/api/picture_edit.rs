//! [`PictureEditApi`](photon_api) for [`Core`].

use crate::Core;
use crate::media::off_thread;
use crate::picture_edit;
use photon_api::drafts::DraftAttachment;
use photon_api::media::Picture;
use photon_api::picture_edit::NotEditable;
use photon_api::picture_edit::PictureEdit;
use photon_api::picture_edit::PictureEditApi;
use photon_api::session::BoxFuture;
use std::sync::Arc;

impl<P> PictureEditApi for Core<P> {
    #[tracing::instrument(name = "picture_edit.edited", skip_all, fields(edits = edits.len()))]
    fn edited_picture(
        &self,
        file: Arc<[u8]>,
        edits: Vec<PictureEdit>,
    ) -> BoxFuture<Result<Picture, NotEditable>> {
        Box::pin(async move {
            off_thread(move || picture_edit::edited(&file, &edits))
                .await
                .unwrap_or(Err(NotEditable))
        })
    }

    #[tracing::instrument(name = "picture_edit.attachment", skip_all)]
    fn edited_attachment(
        &self,
        filename: Arc<str>,
        picture: Picture,
    ) -> BoxFuture<Result<DraftAttachment, NotEditable>> {
        Box::pin(async move {
            off_thread(move || picture_edit::attachment(&filename, &picture))
                .await
                .unwrap_or(Err(NotEditable))
        })
    }
}
