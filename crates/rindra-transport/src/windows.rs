use super::{Region, SIZE};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::{io, ptr};
use windows_sys::Win32::{
    Foundation::*,
    System::{Memory::*, Threading::*},
};

pub struct Mapping {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    _mapping: OwnedHandle,
    event: OwnedHandle,
}

// SAFETY: The view is process-wide, accessed only through atomic words and
// released once on drop. OwnedHandle is movable between threads.
unsafe impl Send for Mapping {}

static NEXT: AtomicU32 = AtomicU32::new(0);

fn owned(handle: HANDLE, creating: bool) -> io::Result<OwnedHandle> {
    let error = io::Error::last_os_error();
    if handle.is_null() {
        return Err(error);
    }
    // SAFETY: The only callers transfer a new kernel handle from Create/Open.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    if creating && error.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
        return Err(error);
    }
    Ok(handle)
}

impl Mapping {
    pub fn create() -> io::Result<(Self, String)> {
        let name = format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Ok((Self::map(&name, true)?, name))
    }

    pub fn open(address: &str) -> io::Result<Self> {
        Self::map(address, false)
    }

    fn map(address: &str, create: bool) -> io::Result<Self> {
        if address.len() > 32 || !address.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let name = |suffix: &str| {
            format!(r"Local\rindra-{address}-{suffix}")
                .encode_utf16()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let data = name("audio");
        let notify = name("wake");
        // SAFETY: Names are NUL terminated and live for each call. Create
        // zero-filled paging-file storage or open the existing named objects.
        let (mapping, event) = unsafe {
            if create {
                (
                    owned(
                        CreateFileMappingW(
                            INVALID_HANDLE_VALUE,
                            ptr::null(),
                            PAGE_READWRITE,
                            0,
                            SIZE as u32,
                            data.as_ptr(),
                        ),
                        true,
                    )?,
                    owned(CreateEventW(ptr::null(), 0, 0, notify.as_ptr()), true)?,
                )
            } else {
                (
                    owned(OpenFileMappingW(FILE_MAP_WRITE, 0, data.as_ptr()), false)?,
                    owned(
                        OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, notify.as_ptr()),
                        false,
                    )?,
                )
            }
        };
        // SAFETY: Map exactly SIZE bytes at offset zero or fail.
        let view = unsafe { MapViewOfFile(mapping.as_raw_handle(), FILE_MAP_WRITE, 0, 0, SIZE) };
        if view.Value.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            view,
            _mapping: mapping,
            event,
        })
    }

    pub fn region(&self) -> &Region {
        // SAFETY: The page-aligned view lives at least as long as this borrow.
        // All bit patterns are valid and all accesses use fixed-width atomics.
        unsafe { &*self.view.Value.cast::<Region>() }
    }

    pub fn signal(&self, _: &AtomicU32) {
        // SAFETY: The creator owns an event with modify access.
        unsafe {
            SetEvent(self.event.as_raw_handle());
        }
    }

    pub fn wait(&self, _: &AtomicU32, _: u32) {
        // SAFETY: The worker owns a synchronizable event for this call.
        unsafe {
            WaitForSingleObject(self.event.as_raw_handle(), 100);
        }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: This owner uniquely releases the view after its last borrow.
        unsafe {
            UnmapViewOfFile(self.view);
        }
    }
}
