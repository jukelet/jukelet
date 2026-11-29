//! A bare-metal image that calls the layout function and the renderer.
//! It is linked and measured, never run.

#![no_std]
#![no_main]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::hint::black_box;
use core::sync::atomic::{AtomicUsize, Ordering};

use no_std_check::domain::{Rgb, TileDescription};
use no_std_check::layout::{Grid, layout};
use no_std_check::render::{PixelFormat, RenderProfile, render};

const HEAP_SIZE: usize = 256 * 1024;

struct Bump {
    heap: UnsafeCell<[u8; HEAP_SIZE]>,
    next: AtomicUsize,
}

// Safety: allocation only moves `next` forward atomically, so no two callers
// receive overlapping memory.
unsafe impl Sync for Bump {}

unsafe impl GlobalAlloc for Bump {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let base = self.heap.get() as usize;
        let mut current = self.next.load(Ordering::Relaxed);
        loop {
            let start = (base + current).next_multiple_of(layout.align()) - base;
            let end = start + layout.size();
            if end > HEAP_SIZE {
                return core::ptr::null_mut();
            }
            match self.next.compare_exchange(current, end, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => return (base + start) as *mut u8,
                Err(seen) => current = seen,
            }
        }
    }

    unsafe fn dealloc(&self, _pointer: *mut u8, _layout: Layout) {}
}

#[global_allocator]
static ALLOCATOR: Bump = Bump { heap: UnsafeCell::new([0; HEAP_SIZE]), next: AtomicUsize::new(0) };

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let font: &[u8] = black_box(&[]);
    let tile = TileDescription {
        label: black_box("Bajki").into(),
        background: Rgb(0, 0, 0),
        foreground: Rgb(255, 255, 255),
        badge: None,
    };
    let profile = RenderProfile { size: black_box(96), format: PixelFormat::Rgb565, font_px: 18.0 };
    black_box(render(&tile, profile, font).ok());
    black_box(layout(Grid { columns: black_box(5), rows: 3 }, black_box(40), 0));
    loop {}
}
