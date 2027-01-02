//! The only `unsafe` code of the app: asks Windows for the thumbnail of a file, the one that Explorer
//! shows. `unsafe` marks calls that the compiler cannot check, because they go to Windows; each has
//! a comment on why it is right.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::path::Path;

use windows::Win32::Foundation::{E_UNEXPECTED, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::core::{Error, HSTRING, Result};

use super::Pixels;

/// The longest side asked for, in pixels. Windows keeps thumbnails of this size in its own cache.
const SIZE_LIMIT: i32 = 256;
/// Only to be safe when an answer makes no sense.
const SIDE_MAX: i32 = 4096;

/// COM, the part of Windows that the shell needs, is switched on for a single thread, and off again
/// when this is dropped.
pub struct Com {
    /// A raw pointer cannot go to another thread, so neither can this.
    _only_this_thread: PhantomData<*const ()>,
}

impl Com {
    pub fn start() -> Result<Self> {
        // SAFETY: no pointers are given. A success is paired with `CoUninitialize` in `drop`, on the
        // same thread, because the value cannot leave it.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self {
            _only_this_thread: PhantomData,
        })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: a value exists only after a successful `CoInitializeEx` on this thread.
        unsafe { CoUninitialize() }
    }
}

/// A picture of Windows, freed when dropped, so also after an error.
struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: the handle is ours alone, and nothing uses it after this.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// A "device context", without which `GetDIBits` does not work. Freed like [`Bitmap`].
struct MemoryDc(HDC);

impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: as in `Bitmap`.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

/// An error also when the file has no thumbnail: without one, Windows must not give the icon of the
/// program instead. Can block for as long as the disk or the network does. `_com` is not used, it
/// proves that COM runs on this thread.
pub fn thumbnail(_com: &Com, path: &Path) -> Result<Pixels> {
    let path = HSTRING::from(path);
    // SAFETY: `path` ends with a zero and lives until the end of the call; COM runs on this thread.
    let item: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&path, None) }?;
    let size = SIZE {
        cx: SIZE_LIMIT,
        cy: SIZE_LIMIT,
    };
    // SAFETY: `item` is valid. The bitmap becomes ours, and `Bitmap` frees it.
    let bitmap = Bitmap(unsafe { item.GetImage(size, SIIGBF_THUMBNAILONLY) }?);
    read_pixels(&bitmap)
}

fn read_pixels(bitmap: &Bitmap) -> Result<Pixels> {
    let mut info = BITMAP::default();
    // SAFETY: `info` is a `BITMAP` of exactly the size given, which is what Windows writes for a bitmap.
    let written = unsafe {
        GetObjectW(
            bitmap.0.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut info).cast::<c_void>()),
        )
    };
    let (width, height) = (info.bmWidth, info.bmHeight);
    if written == 0 || !(1..=SIDE_MAX).contains(&width) || !(1..=SIDE_MAX).contains(&height) {
        return Err(Error::from_hresult(E_UNEXPECTED));
    }

    // What we want to get, whatever the bitmap is like inside: Windows converts it.
    let mut wanted = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative = from the top row down.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // Cannot overflow: both are at most `SIDE_MAX`.
    let mut bytes = vec![0; (width * height * 4) as usize];
    // SAFETY: no pointers are given; the result is checked below.
    let dc = MemoryDc(unsafe { CreateCompatibleDC(None) });
    if dc.0.is_invalid() {
        return Err(Error::from_hresult(E_UNEXPECTED));
    }
    // SAFETY: `bytes` has room for `height` rows of `width` pixels of 4 bytes, as `wanted` says, and
    // with 32 bits there is no table of colours to be written after the header. All of it lives until
    // the end of the call.
    let rows = unsafe {
        GetDIBits(
            dc.0,
            bitmap.0,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast::<c_void>()),
            &raw mut wanted,
            DIB_RGB_COLORS,
        )
    };
    if rows != height {
        return Err(Error::from_hresult(E_UNEXPECTED));
    }
    Ok(Pixels {
        width,
        height,
        bytes,
    })
}
