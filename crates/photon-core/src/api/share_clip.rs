//! [`ShareClipApi`](photon_api) for [`Core`].

use photon_api::Observable;
use photon_api::share_clip::ClipVm;
use photon_api::share_clip::ShareClipApi;

use crate::Core;

impl<P> ShareClipApi for Core<P> {
    fn share_clip(&self) -> &Observable<ClipVm> {
        self.calls.clips().vm()
    }

    fn save_clip(&self) {
        self.calls.save_clip();
    }
}
