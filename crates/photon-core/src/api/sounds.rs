//! [`SoundsApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::sounds::SoundsApi;

impl<P> SoundsApi for Core<P> {}
