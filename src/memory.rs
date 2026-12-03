//! What the allocator keeps of what the app freed. glibc's malloc (Linux) keeps it in its arenas for the next
//! allocation, so a burst (a room's pictures decoded, a page of messages laid out) left the process holding memory it no
//! longer used, as far as the system saw. Here: two arenas, a fixed size past which an allocation is a mapping of its
//! own, given back as it's freed, and the arenas' free pages given back while the app is in use.

/// Tunes the allocator, before any thread starts.
pub fn tune() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    glibc::tune();
}

/// Notes a frame drawn, which may have freed memory.
pub fn note_activity() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    glibc::ACTIVITY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Gives the arenas' free pages back now: after the app let go of something large.
pub fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    glibc::trim();
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod glibc {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    /// Frames drawn so far, in any window.
    pub static ACTIVITY: AtomicU64 = AtomicU64::new(0);

    /// How often the arenas' free pages are given back, while frames are drawn.
    const EVERY: Duration = Duration::from_secs(20);

    /// An allocation this large or larger is a mapping of its own. glibc starts at 128 KiB and raises it to each mapped
    /// block freed, up to 32 MiB: after the first picture let go of, decoded frames went into the arenas, whose holes
    /// could be reused but not given back. Setting it keeps it where it is.
    const OWN_MAPPING_FROM: libc::c_int = 256 * 1024;

    pub fn tune() {
        // Each thread that allocates at once gets an arena of its own, up to eight per core: the decoders' and the
        // network's threads left the process holding far more than it used.
        unsafe {
            libc::mallopt(libc::M_ARENA_MAX, 2);
            libc::mallopt(libc::M_MMAP_THRESHOLD, OWN_MAPPING_FROM);
        }
        let started = std::thread::Builder::new().name("memory".into()).spawn(|| {
            let mut seen = 0;
            loop {
                std::thread::sleep(EVERY);
                let now = ACTIVITY.load(Ordering::Relaxed);
                if now != seen {
                    seen = now;
                    trim();
                }
            }
        });
        if let Err(e) = started {
            log::warn!("[memory] {e}");
        }
    }

    pub fn trim() {
        let start = Instant::now();
        unsafe {
            libc::malloc_trim(0);
        }
        log::debug!("[memory] free pages given back in {:?}", start.elapsed());
    }
}
