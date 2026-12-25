//! Interactive monitor fallback. Keep the OS capture indicator and honor access denial.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{factory, IInspectable},
    Foundation::{EventRegistrationToken, TypedEventHandler},
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::E_NOINTERFACE,
        Graphics::Dxgi::IDXGIDevice,
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
        },
    },
};

pub(super) fn eligible(code: HRESULT) -> bool {
    code == DXGI_ERROR_UNSUPPORTED || code == E_NOINTERFACE
}

// A free-threaded frame pool may be polled after a move. Balance each
// successful WinRT initialization on the same thread, including S_FALSE.
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Only initialized by the thread-local on successful RoInitialize.
        unsafe { RoUninitialize() }
    }
}
fn apartment() -> windows::core::Result<()> {
    thread_local! {
        // SAFETY: No borrowed state, initialization is balanced by Apartment::drop.
        static LOCAL: Result<Apartment,HRESULT> = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map(|()|Apartment).map_err(|e|e.code());
    }
    LOCAL.with(|result| {
        result
            .as_ref()
            .map(|_| ())
            .map_err(|code| WinError::from_hresult(*code))
    })
}

pub(super) struct Session {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    closed: Arc<AtomicBool>,
    token: EventRegistrationToken,
    cursor: Pointer,
}

pub(super) struct Frame {
    pub(super) texture: ID3D11Texture2D,
    owner: Direct3D11CaptureFrame,
}
impl Drop for Frame {
    fn drop(&mut self) {
        let _ = self.owner.Close();
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl Session {
    pub(super) fn open(
        output: &IDXGIOutput,
        device: &ID3D11Device,
        width: u32,
        height: u32,
    ) -> windows::core::Result<Self> {
        apartment()?;
        if !GraphicsCaptureSession::IsSupported()? {
            return Err(WinError::from_hresult(DXGI_ERROR_UNSUPPORTED));
        }
        let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
        // SAFETY: The live DXGI output supplies the requested monitor handle.
        let monitor = unsafe { output.GetDesc()? }.Monitor;
        // SAFETY: The interop factory validates the handle and returns an owned item.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor)? };
        let size = item.Size()?;
        if size.Width <= 0
            || size.Height <= 0
            || (size.Width as u32, size.Height as u32) != (width, height)
        {
            return Err(WinError::from_hresult(DXGI_ERROR_ACCESS_LOST));
        }
        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: The live DXGI device is the same one used by the texture pool.
        let direct: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        // Fail closed on older systems without independent cursor support.
        session.SetIsCursorCaptureEnabled(false)?;
        let closed = Arc::new(AtomicBool::new(false));
        let signal = closed.clone();
        let token = item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                signal.store(true, Ordering::Release);
                Ok(())
            }),
        )?;
        let this = Self {
            item,
            pool,
            session,
            size,
            closed,
            token,
            cursor: Pointer::default(),
        };
        this.session.StartCapture()?;
        Ok(this)
    }

    pub(super) fn next(
        &mut self,
        wait: Duration,
        pending: &mut VecDeque<CaptureEvent>,
    ) -> windows::core::Result<Option<Frame>> {
        apartment()?;
        self.cursor.poll(pending);
        let deadline = Instant::now() + wait;
        loop {
            if self.closed.load(Ordering::Acquire) {
                return Err(WinError::from_hresult(DXGI_ERROR_ACCESS_LOST));
            }
            match self.pool.TryGetNextFrame() {
                Ok(owner) => {
                    if owner.ContentSize()? != self.size {
                        return Err(WinError::from_hresult(DXGI_ERROR_ACCESS_LOST));
                    }
                    let access: IDirect3DDxgiInterfaceAccess = owner.Surface()?.cast()?;
                    // SAFETY: The surface belongs to the live frame kept through GPU submission.
                    let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    // SAFETY: Descriptor is writable and texture remains alive.
                    unsafe { texture.GetDesc(&mut desc) };
                    if desc.Width != self.size.Width as u32
                        || desc.Height != self.size.Height as u32
                        || desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                    {
                        return Err(WinError::from_hresult(DXGI_ERROR_ACCESS_LOST));
                    }
                    return Ok(Some(Frame { owner, texture }));
                }
                // windows-rs maps a successful null WinRT reference to Error::empty().
                Err(e) if e.code() == HRESULT(0) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if !pending.is_empty() || remaining.is_zero() {
                        return Ok(None);
                    }
                    std::thread::sleep(remaining.min(Duration::from_millis(1)));
                }
                Err(e) => return Err(e),
            }
        }
    }
}
#[derive(Default)]
struct Pointer {
    shape: usize,
    position: Option<CursorPosition>,
}
impl Pointer {
    fn poll(&mut self, pending: &mut VecDeque<CaptureEvent>) {
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorInfo, CURSORINFO, CURSOR_SHOWING};
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: A sized writable CURSORINFO receives a borrowed cursor handle.
        let shown = unsafe { GetCursorInfo(&mut info) }.is_ok() && info.flags == CURSOR_SHOWING;
        let handle = info.hCursor.0 as usize;
        if shown && handle != self.shape {
            if let Some(shape) = cursor_shape(info.hCursor) {
                queue_pending(pending, CaptureEvent::CursorShape(shape));
                self.shape = handle;
            }
        }
        let position = CursorPosition {
            x: info.ptScreenPos.x,
            y: info.ptScreenPos.y,
            visible: shown && self.shape == handle && handle != 0,
        };
        if self.position != Some(position) {
            self.position = Some(position);
            queue_pending(pending, CaptureEvent::CursorMoved(position));
        }
    }
}
use windows::Win32::{
    Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP,
    },
    UI::WindowsAndMessaging::{GetIconInfo, HCURSOR, HICON, ICONINFO},
};

struct Bitmaps(ICONINFO);
impl Drop for Bitmaps {
    fn drop(&mut self) {
        for handle in [self.0.hbmColor, self.0.hbmMask] {
            if !handle.is_invalid() {
                // SAFETY: GetIconInfo transfers these two bitmap copies to us.
                let _ = unsafe { DeleteObject(handle) };
            }
        }
    }
}
fn pixels(bitmap: HBITMAP, width: u32, height: u32) -> Option<Vec<u8>> {
    let mut data = vec![0u8; cursor_bgra_output_len(width, height)?];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: The memory DC is private to this synchronous conversion.
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    // SAFETY: The bitmap is owned and unselected. A top-down 32-bit row is exactly width*4 bytes.
    let rows = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            height,
            Some(data.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: This DC was allocated above and is no longer in use.
    let _ = unsafe { DeleteDC(dc) };
    (rows == height as i32).then_some(data)
}
fn cursor_shape(handle: HCURSOR) -> Option<CursorShape> {
    let mut raw = ICONINFO::default();
    // SAFETY: Valid borrowed cursor from GetCursorInfo, writable icon metadata.
    unsafe { GetIconInfo(HICON(handle.0), &mut raw) }.ok()?;
    let info = Bitmaps(raw);
    let icon = &info.0;
    let mono = icon.hbmColor.is_invalid();
    let source = if mono { icon.hbmMask } else { icon.hbmColor };
    let mut bitmap = BITMAP::default();
    // SAFETY: The bitmap is live and the destination has exactly the declared size.
    if unsafe {
        GetObjectW(
            source,
            size_of::<BITMAP>() as i32,
            Some((&mut bitmap as *mut BITMAP).cast()),
        )
    } != size_of::<BITMAP>() as i32
    {
        return None;
    }
    let width = u32::try_from(bitmap.bmWidth).ok()?;
    let rows = u32::try_from(bitmap.bmHeight).ok()?;
    let height = if mono { rows / 2 } else { rows };
    if icon.xHotspot >= width || icon.yHotspot >= height || (mono && rows % 2 != 0) {
        return None;
    }
    let mut data = pixels(source, width, rows)?;
    let blend_mode = if mono {
        let xor = data.split_off(data.len() / 2);
        apply_mask(&mut data, &xor, true);
        CursorBlendMode::WindowsAndXor
    } else if data.chunks_exact(4).all(|p| p[3] == 0) {
        let mask = pixels(icon.hbmMask, width, height)?;
        apply_mask(&mut data, &mask, false);
        CursorBlendMode::WindowsMaskedColor
    } else {
        CursorBlendMode::PremultipliedAlpha
    };
    Some(CursorShape {
        width,
        height,
        hotspot_x: icon.xHotspot,
        hotspot_y: icon.yHotspot,
        bgra8: data.into(),
        blend_mode,
    })
}
fn apply_mask(data: &mut [u8], other: &[u8], mono: bool) {
    for (pixel, mask) in data.chunks_exact_mut(4).zip(other.chunks_exact(4)) {
        if mono {
            pixel[3] = pixel[0];
            pixel[..3].copy_from_slice(&mask[..3]);
        } else {
            pixel[3] = mask[0];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback_requires_unsupported_duplication() {
        for code in [
            E_ACCESSDENIED,
            DXGI_ERROR_ACCESS_LOST,
            DXGI_ERROR_SESSION_DISCONNECTED,
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_WAIT_TIMEOUT,
        ] {
            assert!(!eligible(code));
        }
        assert!(eligible(DXGI_ERROR_UNSUPPORTED));
        assert!(eligible(E_NOINTERFACE));
    }
    #[test]
    fn cursor_mask_preserves_inversion_and_transparency() {
        let mut and = [255, 255, 255, 0, 0, 0, 0, 0];
        apply_mask(&mut and, &[255, 255, 255, 0, 0, 0, 0, 0], true);
        assert_eq!(and, [255, 255, 255, 255, 0, 0, 0, 0]);
        apply_mask(&mut and, &[0, 0, 0, 0, 255, 255, 255, 0], false);
        assert_eq!(and, [255, 255, 255, 0, 0, 0, 0, 255]);
    }
}
