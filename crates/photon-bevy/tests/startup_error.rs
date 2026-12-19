//! FR-025 / constitution I: with no usable GPU adapter the user is told why, in words, instead
//! of getting a blank window. The decision is a pure function; no GPU is needed to test it. The
//! words come from the core's table, where they are pinned.

use photon_api::strings::{MessageId, StringsApi};
use photon_bevy::client_bridge::AppCore;
use photon_bevy::ui::startup_error::{GpuProbe, StartupError, check_gpu};

fn found(name: &str, software: bool) -> GpuProbe {
    GpuProbe::Found {
        adapter_name: name.to_owned(),
        software,
    }
}

#[test]
fn no_adapter_is_a_startup_error() {
    assert_eq!(
        check_gpu(&GpuProbe::NotFound),
        Err(StartupError::NoGpuAdapter)
    );
}

#[test]
fn a_hardware_adapter_is_fine() {
    assert_eq!(check_gpu(&found("Some GPU", false)), Ok(()));
}

#[test]
fn a_software_adapter_is_slow_but_usable() {
    assert_eq!(check_gpu(&found("llvmpipe", true)), Ok(()));
}

#[test]
fn an_unchecked_target_is_left_to_the_renderer() {
    assert_eq!(check_gpu(&GpuProbe::Unchecked), Ok(()));
}

#[test]
fn the_words_are_the_cores() {
    let error = StartupError::NoGpuAdapter;
    assert_eq!(error.title(), MessageId::NoGpuAdapter);
    assert_eq!(error.explanation(), MessageId::NoGpuAdapterHelp);
    let (title, body) = error.text::<AppCore>();
    assert_eq!(title, AppCore::text(MessageId::NoGpuAdapter));
    assert_eq!(body, AppCore::text(MessageId::NoGpuAdapterHelp));
    assert!(body.contains("Vulkan"), "{body}");
}
