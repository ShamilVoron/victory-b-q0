//! Optional backing for the measured large resource allocation.
//! The outer title callback runs as usual. Only its matching default
//! allocation and corresponding default free choose the backing here.

use std::alloc::Layout;
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
};

const TARGET_SIZE: usize = 21_102_592;
const TARGET_ATTRIBUTES: u64 = 0x3080_8000;
const MEM_WRITE_WATCH: u32 = 0x20_0000;

thread_local! {
    static OPEN: Cell<bool> = const { Cell::new(false) };
}

fn target(size: usize, attributes: u64) -> bool {
    size == TARGET_SIZE && attributes == TARGET_ATTRIBUTES
}

pub(super) struct Scope(bool);

impl Scope {
    fn open() -> Self {
        Self(OPEN.replace(true))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        OPEN.set(self.0);
    }
}

pub(super) fn enter(size: usize, attributes: u64) -> Option<Scope> {
    if !target(size, attributes) {
        return None;
    }
    static ENABLED: OnceLock<bool> = OnceLock::new();
    if *ENABLED.get_or_init(|| std::env::var_os("VICTORY_XMEM_PRIVATE_WATCH").is_some_and(|s| s == "1")) {
        Some(Scope::open())
    } else {
        None
    }
}

#[derive(Clone, Copy)]
pub(super) struct Block {
    pub(super) base: usize,
    pub(super) bytes: usize,
}

static BLOCKS: OnceLock<Mutex<HashMap<usize, Block>>> = OnceLock::new();

pub(super) fn try_allocate(size: usize, attributes: u64, layout: Layout) -> Option<*mut u8> {
    if !target(size, attributes) || !OPEN.get() || layout.align() != 64 << 10 {
        return None;
    }
    // The request already contains the same alignment prefix as the system heap.
    // SAFETY: ordinary reserve+commit of a fresh address in our process.
    let base = unsafe {
        VirtualAlloc(std::ptr::null(), layout.size(), MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE)
    };
    if base.is_null() {
        return None;
    }
    if !(base as usize).is_multiple_of(layout.align()) {
        // SAFETY: release our own unused reservation.
        unsafe { VirtualFree(base, 0, MEM_RELEASE) };
        return None;
    }
    remember((base as usize) + layout.align(), Block { base: base as usize, bytes: layout.size() });
    Some(base.cast())
}

pub(super) fn remember(user: usize, block: Block) {
    BLOCKS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner())
        .insert(user, block);
}

pub(super) fn take(user: *mut c_void) -> Option<Block> {
    BLOCKS.get()?.lock().unwrap_or_else(|e| e.into_inner()).remove(&(user as usize))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::GetWriteWatch;

    #[test]
    fn matching_default_call_in_a_scope_allocates_watched_pages_and_tracks_release() {
        let layout = Layout::from_size_align(TARGET_SIZE + (64 << 10), 64 << 10).unwrap();
        assert!(try_allocate(TARGET_SIZE, TARGET_ATTRIBUTES, layout).is_none());
        {
            let _outer = Scope::open();
            assert!(try_allocate(TARGET_SIZE + 1, TARGET_ATTRIBUTES, layout).is_none());
            {
                let _inner = Scope::open();
                assert!(OPEN.get());
            }
            assert!(OPEN.get());
            let base = try_allocate(TARGET_SIZE, TARGET_ATTRIBUTES, layout).unwrap();
            let user = unsafe { base.add(layout.align()) };
            assert_eq!(user as usize % layout.align(), 0);
            unsafe {
                *user.add(7) = 19;
                *user.add(8192) = 47;
            }
            let mut pages = [std::ptr::null_mut(); 16];
            let mut count = pages.len();
            let mut granularity = 0;
            let status = unsafe {
                GetWriteWatch(0, user.cast(), 64 << 10, pages.as_mut_ptr(), &mut count, &mut granularity)
            };
            assert_eq!((status, count, granularity), (0, 2, 4096));
            assert_eq!(pages[0], user.cast());
            assert_eq!(pages[1], unsafe { user.add(8192).cast() });
            let block = take(user.cast()).unwrap();
            assert_eq!(block.base, base as usize);
            assert_eq!(block.bytes, layout.size());
            assert!(take(user.cast()).is_none());
            assert_ne!(unsafe { VirtualFree(block.base as *mut c_void, 0, MEM_RELEASE) }, 0);
        }
        assert!(!OPEN.get());
    }
}
