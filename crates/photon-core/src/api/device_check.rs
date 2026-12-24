//! [`DeviceCheckApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::calls::DeviceKind;
use photon_api::device_check::DeviceCheckApi;
use photon_api::device_check::DeviceCheckVm;
use photon_api::ringing::CallKind;
use std::sync::Arc;

impl<P> DeviceCheckApi for Core<P> {
    fn device_check(&self) -> &Observable<Option<DeviceCheckVm>> {
        self.device_check.vm()
    }

    fn open_device_check(&self, room: &RoomId, kind: CallKind) -> bool {
        let open = self.calls.can_start() && self.device_check.open(room, kind);
        if open {
            self.speakers.look_up();
        }
        open
    }

    fn close_device_check(&self) {
        drop(self.device_check.close());
    }

    #[tracing::instrument(name = "device_check.turn", skip_all, fields(?kind, on))]
    fn turn_checked_device(&self, kind: DeviceKind, on: bool) {
        self.device_check.turn(kind, on);
    }

    #[tracing::instrument(name = "device_check.choose", skip_all, fields(?kind))]
    fn choose_checked_device(&self, kind: DeviceKind, device: Option<Arc<str>>) {
        self.device_check.choose(kind, device.as_ref());
        self.keep_device(kind, device.as_deref());
    }

    fn skip_device_check(&self, skip: bool) {
        if let Err(error) = self.calls_page.skip_device_check(skip) {
            tracing::warn!(%error, "skipping the device check holds until the next start only");
        }
    }
}

impl<P> Core<P> {
    /// Use `device` in calls from here on, and play through it if it is a speaker.
    pub(super) fn keep_device(&self, kind: DeviceKind, device: Option<&str>) {
        let kept = match kind {
            DeviceKind::Speaker => self.speakers.choose(device),
            DeviceKind::Microphone | DeviceKind::Camera => self.calls_page.keep_device(kind, device),
        };
        if let Err(error) = kept {
            tracing::warn!(%error, ?kind, "the picked device holds until the next start only");
        }
    }
}
