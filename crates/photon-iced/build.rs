//! Gives the Windows program its icon, which Explorer and shortcuts show.

use std::error::Error;

const RESOURCES: &str = "assets/windows.rc";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={RESOURCES}");
    println!("cargo::rerun-if-changed=assets/photon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS")? == "windows" {
        embed_resource::compile_for(RESOURCES, ["photon-iced"], embed_resource::NONE)
            .manifest_required()?;
    }
    Ok(())
}
