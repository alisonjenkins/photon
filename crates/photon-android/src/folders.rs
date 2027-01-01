//! The folders an Android app may use.

use std::path::Path;

/// Where the system keeps its certificate authorities: the one it updates by itself (Android 14
/// and later), then the one that came with it.
const AUTHORITIES: [&str; 2] = [
    "/apex/com.android.conscrypt/cacerts",
    "/system/etc/security/cacerts",
];

/// Point the folders the app looks up by environment (`dirs`, the temporary folder) into `data`,
/// the app's private storage. Android sets none of them to a place the app may write to.
///
/// Call it first: nothing else of ours may run yet.
pub fn use_own(data: &Path) {
    let cache = data.join("cache");
    for (name, folder) in [
        ("HOME", data.to_path_buf()),
        ("XDG_DATA_HOME", data.join("data")),
        ("XDG_CONFIG_HOME", data.join("config")),
        ("XDG_CACHE_HOME", cache.clone()),
        ("TMPDIR", cache.join("tmp")),
    ] {
        if let Err(error) = std::fs::create_dir_all(&folder) {
            eprintln!("photon: cannot make {}: {error}", folder.display());
        }
        set(name, &folder);
    }
}

/// Point every TLS connection of ours at the system's certificate authorities, which
/// `rustls-native-certs` does not find on Android by itself.
///
/// Call it first: nothing else of ours may run yet.
pub fn trust_the_systems_authorities() {
    match AUTHORITIES
        .iter()
        .map(Path::new)
        .find(|folder| folder.is_dir())
    {
        Some(folder) => set("SSL_CERT_DIR", folder),
        None => eprintln!("photon: no certificate authorities found; no server will be trusted"),
    }
}

fn set(name: &str, folder: &Path) {
    // SAFETY: no thread of this library runs yet. The system's own threads in the process
    // could read the environment meanwhile, but none reads these names after it started us.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var(name, folder);
    }
}
