//! Where this process's resident memory sits, read from `/proc/self/smaps`.
//!
//! A single RSS figure cannot say whether memory went to the program's own code, the GPU
//! driver, fonts, or the heap, and each of those has a different fix. [`log_breakdown`]
//! writes one line that splits it, so a measured run on a real account shows where to cut.

use std::path::Path;

/// Resident memory, in KiB, split by what is mapped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Breakdown {
    /// The program's own code and data (its executable file).
    pub program_kib: u64,
    /// GPU driver libraries (Vulkan, Mesa, LLVM, DRM) and buffers mapped from the GPU.
    pub gpu_kib: u64,
    /// Font files the text renderer has mapped.
    pub fonts_kib: u64,
    /// The malloc heap and every anonymous mapping: allocations, arenas and thread stacks.
    pub heap_kib: u64,
    /// Every other shared library.
    pub libraries_kib: u64,
    /// Everything else, such as `SQLite`'s shared memory and other mapped files.
    pub other_kib: u64,
}

impl Breakdown {
    /// The whole resident set, in KiB.
    #[must_use]
    pub const fn total_kib(&self) -> u64 {
        self.program_kib
            .saturating_add(self.gpu_kib)
            .saturating_add(self.fonts_kib)
            .saturating_add(self.heap_kib)
            .saturating_add(self.libraries_kib)
            .saturating_add(self.other_kib)
    }
}

/// What a mapping holds, from its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Program,
    Gpu,
    Font,
    Heap,
    Library,
    Other,
}

/// Library names that belong to the GPU stack.
const GPU_LIBRARIES: [&str; 9] = [
    "libvulkan",
    "libLLVM",
    "libdrm",
    "libgallium",
    "libEGL",
    "libGLX",
    "libGL",
    "libnvidia",
    "libva",
];

fn kind_of(path: &str, program: &Path) -> Kind {
    if path.is_empty() || path.starts_with('[') {
        // `[heap]`, `[stack]`, `[anon:...]` and nameless mappings. `[vdso]` and friends are
        // a few pages.
        return Kind::Heap;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    if Path::new(path) == program {
        Kind::Program
    } else if path.starts_with("/dev/dri")
        || path.starts_with("/memfd:")
        || path.contains("/dri/")
        || GPU_LIBRARIES.iter().any(|gpu| name.starts_with(gpu))
    {
        Kind::Gpu
    } else if [".ttf", ".otf", ".ttc", ".otc", ".woff", ".woff2"]
        .iter()
        .any(|font| name.to_ascii_lowercase().ends_with(font))
    {
        Kind::Font
    } else if name.contains(".so") {
        Kind::Library
    } else {
        Kind::Other
    }
}

/// The breakdown of `smaps`, the text of `/proc/<pid>/smaps` for a process running
/// `program`.
#[must_use]
pub fn breakdown_of(smaps: &str, program: &Path) -> Breakdown {
    let mut breakdown = Breakdown::default();
    let mut kind = Kind::Other;
    for line in smaps.lines() {
        let mut fields = line.split_whitespace();
        let Some(first) = fields.next() else {
            continue;
        };
        if let Some(kib) = first.strip_prefix("Rss:").map(|_| fields.next()) {
            let kib: u64 = kib.and_then(|kib| kib.parse().ok()).unwrap_or(0);
            let slot = match kind {
                Kind::Program => &mut breakdown.program_kib,
                Kind::Gpu => &mut breakdown.gpu_kib,
                Kind::Font => &mut breakdown.fonts_kib,
                Kind::Heap => &mut breakdown.heap_kib,
                Kind::Library => &mut breakdown.libraries_kib,
                Kind::Other => &mut breakdown.other_kib,
            };
            *slot = slot.saturating_add(kib);
        } else if first.contains('-') && first.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            // A mapping's header: range, perms, offset, device, inode, then the path, which
            // may hold spaces.
            let path = line
                .splitn(6, char::is_whitespace)
                .nth(5)
                .map_or("", str::trim);
            kind = kind_of(path, program);
        }
    }
    breakdown
}

/// This process's breakdown, or `None` where `/proc/self/smaps` cannot be read (any system
/// but Linux).
#[must_use]
pub fn breakdown() -> Option<Breakdown> {
    let smaps = std::fs::read_to_string("/proc/self/smaps").ok()?;
    let program = std::env::current_exe().ok()?;
    Some(breakdown_of(&smaps, &program))
}

/// Log this process's breakdown at info, in MiB, with `moment` saying when it was taken
/// (such as "room list loaded" or "call ended").
///
/// `heap_in_use_mib` is what the program holds
/// ([`crate::allocator::in_use_bytes`]); far below `heap_mib`, `malloc` is keeping freed memory.
pub fn log_breakdown(moment: &str) {
    let Some(memory) = breakdown() else {
        tracing::debug!(moment, "resident memory not readable here");
        return;
    };
    tracing::info!(
        moment,
        total_mib = memory.total_kib() / 1024,
        program_mib = memory.program_kib / 1024,
        gpu_mib = memory.gpu_kib / 1024,
        fonts_mib = memory.fonts_kib / 1024,
        heap_mib = memory.heap_kib / 1024,
        heap_in_use_mib = crate::allocator::in_use_bytes().map(|bytes| bytes >> 20),
        libraries_mib = memory.libraries_kib / 1024,
        other_mib = memory.other_kib / 1024,
        "resident memory"
    );
}

#[cfg(all(test, target_os = "linux"))]
#[allow(clippy::expect_used, reason = "a test that panics is a failing test")]
mod tests {
    use std::path::Path;

    use super::{Breakdown, breakdown_of};

    fn mapping(path: &str, rss_kib: u64) -> String {
        format!(
            "7f0000000000-7f0000100000 r-xp 00000000 00:1f 1234                       {path}\n\
             Size:               1024 kB\n\
             Rss:                {rss_kib} kB\n\
             Pss:                {rss_kib} kB\n\
             VmFlags: rd ex mr mw me sd\n"
        )
    }

    #[test]
    fn each_mapping_counts_toward_what_it_holds() {
        let smaps = [
            mapping("/opt/photon/bin/photon-iced", 50_000),
            mapping("/usr/lib/libvulkan_radeon.so", 3_000),
            mapping("/usr/lib/libLLVM.so.20.1", 7_000),
            mapping("/memfd:allocation (deleted)", 2_000),
            mapping("/dev/dri/renderD128", 1_000),
            mapping("/usr/share/fonts/NotoColorEmoji.ttf", 4_000),
            mapping("/usr/share/fonts/NotoSansCJK-Regular.ttc", 500),
            mapping("[heap]", 20_000),
            mapping("", 30_000),
            mapping("[stack]", 100),
            mapping("/usr/lib/libc.so.6", 1_500),
            mapping("/home/a/store/matrix-sdk-state.sqlite3-shm", 32),
        ]
        .concat();

        let memory = breakdown_of(&smaps, Path::new("/opt/photon/bin/photon-iced"));

        assert_eq!(
            memory,
            Breakdown {
                program_kib: 50_000,
                gpu_kib: 13_000,
                fonts_kib: 4_500,
                heap_kib: 50_100,
                libraries_kib: 1_500,
                other_kib: 32,
            }
        );
        assert_eq!(memory.total_kib(), 119_132);
    }

    #[test]
    fn a_path_with_spaces_is_read_whole() {
        let smaps = mapping("/home/a/My Fonts/Some Face.otf", 10);

        let memory = breakdown_of(&smaps, Path::new("/bin/photon"));

        assert_eq!(memory.fonts_kib, 10);
    }

    #[test]
    fn this_process_reads_its_own_memory() {
        let memory = super::breakdown().expect("/proc/self/smaps is readable on Linux");

        assert!(memory.program_kib > 0, "the test binary's code is resident");
        assert!(memory.heap_kib > 0, "the test has a heap");
    }
}
