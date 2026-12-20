//! [`StringsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::strings;
use photon_api::strings::MessageId;
use photon_api::strings::StringsApi;

impl<P> StringsApi for Core<P> {
    fn text(id: MessageId) -> &'static str {
        strings::text(id)
    }
}
