//! The backdrop's shader is valid WGSL: a typo would otherwise only show when the window first
//! draws.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use iced::wgpu;
use photon_iced::backdrop::SHADER;

#[test]
fn the_shader_is_valid_wgsl() {
    let module = wgpu::naga::front::wgsl::parse_str(SHADER).map_err(|e| e.emit_to_string(SHADER));
    assert!(module.is_ok(), "backdrop.wgsl does not parse: {module:?}");
    let module = module.expect("parsed above");
    let checked = wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::empty(),
    )
    .validate(&module);
    assert!(checked.is_ok(), "backdrop.wgsl is not valid: {checked:?}");
}
