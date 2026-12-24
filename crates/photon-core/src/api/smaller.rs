//! [`SmallerApi`](photon_api) for [`Core`].

use photon_api::session::BoxFuture;
use photon_api::smaller::SmallerApi;

use crate::Core;
use crate::media::off_thread;
use crate::smaller;

impl<P> SmallerApi for Core<P> {
    #[tracing::instrument(name = "smaller.picture", skip_all, fields(bytes = bytes.len()))]
    fn smaller_picture(&self, filename: String, bytes: Vec<u8>) -> BoxFuture<(String, Vec<u8>)> {
        Box::pin(async move {
            // The file is kept back, to send it as it is should the work fail.
            let file = std::sync::Arc::new(bytes);
            let read = std::sync::Arc::clone(&file);
            let made = off_thread(move || smaller::smaller(&read)).await.flatten();
            let Some(made) = made else {
                let bytes = std::sync::Arc::try_unwrap(file).unwrap_or_else(|file| file.to_vec());
                return (filename, bytes);
            };
            tracing::info!(before = file.len(), after = made.bytes.len(), "made smaller");
            (made.name(&filename), made.bytes)
        })
    }
}
