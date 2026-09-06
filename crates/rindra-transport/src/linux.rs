use super::{Region, SIZE};
use rustix::{fs, mm, thread::futex};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::sync::atomic::AtomicU32;
use std::{io, ptr};

pub struct Mapping {
    base: ptr::NonNull<Region>,
    _file: File,
}

// SAFETY: Only shared atomic accesses are exposed. The mapping is unmapped
// exactly once by its owner. Moving that owner does not move the mapped data.
unsafe impl Send for Mapping {}

impl Mapping {
    pub fn create() -> io::Result<(Self, String)> {
        let file = File::from(fs::memfd_create(
            "rindra",
            fs::MemfdFlags::CLOEXEC | fs::MemfdFlags::ALLOW_SEALING,
        )?);
        file.set_len(SIZE as u64)?;
        fs::fcntl_add_seals(
            &file,
            fs::SealFlags::SHRINK | fs::SealFlags::GROW | fs::SealFlags::SEAL,
        )?;
        let address = format!("{}:{}", std::process::id(), file.as_raw_fd());
        Ok((Self::map(file)?, address))
    }

    pub fn open(address: &str) -> io::Result<Self> {
        let (pid, fd) = address
            .split_once(':')
            .and_then(|(p, f)| Some((p.parse::<u32>().ok()?, f.parse::<u32>().ok()?)))
            .ok_or(io::ErrorKind::InvalidInput)?;
        let file = File::options()
            .read(true)
            .write(true)
            .open(format!("/proc/{pid}/fd/{fd}"))?;
        Self::map(file)
    }

    fn map(file: File) -> io::Result<Self> {
        if !fs::fcntl_get_seals(&file)?.contains(fs::SealFlags::SHRINK | fs::SealFlags::GROW)
            || file.metadata()?.len() != SIZE as u64
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // SAFETY: The sealed extent cannot change. mmap supplies page-aligned
        // storage, and both peers access the same fixed-width atomic layout.
        let raw = unsafe {
            mm::mmap(
                ptr::null_mut(),
                SIZE,
                mm::ProtFlags::READ | mm::ProtFlags::WRITE,
                mm::MapFlags::SHARED,
                &file,
                0,
            )?
        };
        let base = ptr::NonNull::new(raw.cast()).ok_or(io::ErrorKind::OutOfMemory)?;
        Ok(Self { base, _file: file })
    }

    pub fn region(&self) -> &Region {
        // SAFETY: All bit patterns are valid for Region's atomic words. Its
        // lifetime is bounded by this mapping and we never form an &mut Region.
        unsafe { self.base.as_ref() }
    }

    pub fn signal(&self, state: &AtomicU32) {
        let _ = futex::wake(state, futex::Flags::empty(), 1);
    }

    pub fn wait(&self, state: &AtomicU32, observed: u32) {
        let timeout = futex::Timespec {
            tv_sec: 0,
            tv_nsec: 100_000_000,
        };
        let _ = futex::wait(state, futex::Flags::empty(), observed, Some(&timeout));
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: Exactly the range returned by mmap, with no live references.
        let _ = unsafe { mm::munmap(self.base.as_ptr().cast(), SIZE) };
    }
}
