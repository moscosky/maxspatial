//! macOS desktop capture using Apple's ScreenCaptureKit through the pure-Rust
//! `objc2` bindings. This deliberately avoids the `screencapturekit` crate's
//! Swift bridge, so the project does not require the full Xcode toolchain.

use super::{DesktopCaptureBackend, DesktopCaptureDisplay, DesktopFrame};
use anyhow::{anyhow, bail, Context, Result};
use block2::RcBlock;
use objc2::{
    define_class,
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
    AnyThread, DefinedClass,
};
use objc2_core_media::{CMTime, CMSampleBuffer};
use objc2_foundation::{NSArray, NSError, NSObject};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamOutput, SCStreamOutputType, SCWindow,
};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
        Arc,
    },
    thread,
    time::Duration,
};

const MAX_CAPTURE_WIDTH: usize = 1920;
const MAX_CAPTURE_HEIGHT: usize = 1080;
const BGRA_PIXEL_FORMAT: u32 = u32::from_be_bytes(*b"BGRA");
const PIXEL_BUFFER_LOCK_READ_ONLY: u64 = 1;

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferGetImageBuffer(sample_buffer: *mut c_void) -> *mut c_void;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferLockBaseAddress(pixel_buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pixel_buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferGetWidth(pixel_buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(pixel_buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetBytesPerRow(pixel_buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetBaseAddress(pixel_buffer: *mut c_void) -> *mut c_void;
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_retain(object: *mut c_void) -> *mut c_void;
    fn objc_release(object: *mut c_void);
}

#[derive(Clone)]
struct OutputIvars {
    frames: SyncSender<DesktopFrame>,
    sequence: Arc<AtomicU64>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements. The ivars are
    // thread-safe and this object is called from ScreenCaptureKit's sample queue.
    #[unsafe(super(NSObject))]
    #[ivars = OutputIvars]
    struct RokidCaptureOutput;

    unsafe impl NSObjectProtocol for RokidCaptureOutput {}

    unsafe impl SCStreamOutput for RokidCaptureOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        #[allow(non_snake_case)]
        unsafe fn stream_didOutputSampleBuffer_ofType(
            &self,
            _stream: &SCStream,
            sample_buffer: &CMSampleBuffer,
            output_type: SCStreamOutputType,
        ) {
            if output_type != SCStreamOutputType::Screen {
                return;
            }
            // ScreenCaptureKit delivers a CMSampleBuffer backed by a CVPixelBuffer.
            let sample_ptr = sample_buffer as *const CMSampleBuffer as *mut c_void;
            let pixel_buffer = unsafe { CMSampleBufferGetImageBuffer(sample_ptr) };
            if pixel_buffer.is_null() {
                return;
            }
            if unsafe { CVPixelBufferLockBaseAddress(pixel_buffer, PIXEL_BUFFER_LOCK_READ_ONLY) } != 0 {
                return;
            }

            let width = unsafe { CVPixelBufferGetWidth(pixel_buffer) };
            let height = unsafe { CVPixelBufferGetHeight(pixel_buffer) };
            let stride = unsafe { CVPixelBufferGetBytesPerRow(pixel_buffer) };
            let base = unsafe { CVPixelBufferGetBaseAddress(pixel_buffer) } as *const u8;
            let packed_row = width.saturating_mul(4);
            let valid = width > 0 && height > 0 && stride >= packed_row && !base.is_null();

            if valid {
                let source = unsafe { std::slice::from_raw_parts(base, stride.saturating_mul(height)) };
                let mut rgba = vec![0u8; packed_row.saturating_mul(height)];
                for y in 0..height {
                    let src = &source[y * stride..y * stride + packed_row];
                    let dst = &mut rgba[y * packed_row..(y + 1) * packed_row];
                    for (src_px, dst_px) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                        dst_px[0] = src_px[2];
                        dst_px[1] = src_px[1];
                        dst_px[2] = src_px[0];
                        dst_px[3] = src_px[3];
                    }
                }
                let frame = DesktopFrame {
                    width: width as u32,
                    height: height as u32,
                    rgba,
                    sequence: self.ivars().sequence.fetch_add(1, Ordering::Relaxed) + 1,
                };
                // The receiver is intentionally bounded to one frame; never stall
                // ScreenCaptureKit's callback waiting for the renderer.
                let _ = self.ivars().frames.try_send(frame);
            }

            let _ = unsafe { CVPixelBufferUnlockBaseAddress(pixel_buffer, PIXEL_BUFFER_LOCK_READ_ONLY) };
        }
    }
);

impl RokidCaptureOutput {
    fn new(frames: SyncSender<DesktopFrame>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(OutputIvars {
            frames,
            sequence: Arc::new(AtomicU64::new(0)),
        });
        // SAFETY: We initialize the NSObject superclass after setting ivars.
        unsafe { objc2::msg_send![super(this), init] }
    }
}

#[derive(Clone, Copy)]
struct DisplayInfo {
    id: u32,
    width: u32,
    height: u32,
    retained_ptr: usize,
}

fn query_displays(retain_display_id: Option<u32>) -> Result<Vec<DisplayInfo>> {
    let (tx, rx) = mpsc::sync_channel::<Result<Vec<DisplayInfo>>>(1);
    let completion = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        if !error.is_null() || content.is_null() {
            let _ = tx.send(Err(anyhow!(
                "ScreenCaptureKit could not enumerate shareable displays; check Screen Recording permission"
            )));
            return;
        }
        // The completion block owns a temporary reference to the content. Retain
        // only the selected SCDisplay across the channel boundary.
        let content_ref = unsafe { &*content };
        let displays = unsafe { content_ref.displays() };
        let mut result = Vec::new();
        for display in displays.iter() {
            let id = unsafe { display.displayID() };
            let width = unsafe { display.width() }.max(1) as u32;
            let height = unsafe { display.height() }.max(1) as u32;
            let retained_ptr = if retain_display_id == Some(id) {
                unsafe { objc_retain(&*display as *const SCDisplay as *mut c_void) as usize }
            } else {
                0
            };
            result.push(DisplayInfo { id, width, height, retained_ptr });
        }
        let _ = tx.send(Ok(result));
    });

    // ScreenCaptureKit performs this request asynchronously; the block is kept
    // alive until the completion callback has populated the channel.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&completion) };
    rx.recv_timeout(Duration::from_secs(15))
        .context("timed out waiting for ScreenCaptureKit display enumeration")?
}

fn await_stream_operation(
    start: impl FnOnce(&block2::Block<dyn Fn(*mut NSError)>),
) -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    let completion = RcBlock::new(move |error: *mut NSError| {
        let _ = tx.send(error.is_null());
    });
    start(&completion);
    match rx.recv_timeout(Duration::from_secs(15)) {
        Ok(true) => Ok(()),
        Ok(false) => bail!("ScreenCaptureKit stream operation failed"),
        Err(error) => Err(anyhow!("timed out waiting for ScreenCaptureKit: {error}")),
    }
}

pub struct MacOsDesktopCapture;

impl DesktopCaptureBackend for MacOsDesktopCapture {
    fn enumerate_displays(&self) -> Result<Vec<DesktopCaptureDisplay>> {
        let displays = query_displays(None)?;
        if displays.is_empty() {
            bail!("ScreenCaptureKit returned no displays. Grant Screen Recording permission and restart the app.");
        }
        Ok(displays
            .into_iter()
            .map(|display| DesktopCaptureDisplay {
                id: display.id,
                name: format!("Display {} ({}×{})", display.id, display.width, display.height),
                width: display.width,
                height: display.height,
            })
            .collect())
    }

    fn capture_display(
        &self,
        display_id: u32,
        stop: &AtomicBool,
        frames: SyncSender<DesktopFrame>,
    ) -> Result<()> {
        let displays = query_displays(Some(display_id))?;
        let display = displays
            .into_iter()
            .find(|display| display.id == display_id)
            .ok_or_else(|| anyhow!("Display {display_id} is no longer available"))?;
        if display.retained_ptr == 0 {
            bail!("Could not retain the selected macOS display");
        }

        let display_ref = unsafe { &*(display.retained_ptr as *const SCDisplay) };
        let source_w = display.width.max(1) as usize;
        let source_h = display.height.max(1) as usize;
        let scale = (MAX_CAPTURE_WIDTH as f64 / source_w as f64)
            .min(MAX_CAPTURE_HEIGHT as f64 / source_h as f64)
            .min(1.0);
        let width = ((source_w as f64 * scale).round() as usize).max(1);
        let height = ((source_h as f64 * scale).round() as usize).max(1);

        let excluded = NSArray::<SCWindow>::new();
        let filter = unsafe {
            SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                display_ref,
                &excluded,
            )
        };
        let configuration = unsafe { SCStreamConfiguration::new() };
        unsafe {
            configuration.setWidth(width);
            configuration.setHeight(height);
            configuration.setPixelFormat(BGRA_PIXEL_FORMAT);
            configuration.setShowsCursor(true);
            configuration.setMinimumFrameInterval(CMTime::new(1, 30));
        }

        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &configuration,
                None,
            )
        };
        let output = RokidCaptureOutput::new(frames);
        let output_protocol = ProtocolObject::from_ref(&*output);
        let output_result = unsafe {
            stream.addStreamOutput_type_sampleHandlerQueue_error(
                &output_protocol,
                SCStreamOutputType::Screen,
                None,
            )
        };
        if output_result.is_err() {
            unsafe { objc_release(display.retained_ptr as *mut c_void) };
            bail!("Could not attach the ScreenCaptureKit frame callback");
        }

        let start_result = await_stream_operation(|completion| unsafe {
            stream.startCaptureWithCompletionHandler(Some(completion));
        });
        if let Err(error) = start_result {
            unsafe { objc_release(display.retained_ptr as *mut c_void) };
            return Err(error.context("starting ScreenCaptureKit stream"));
        }

        while !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(40));
        }

        let stop_result = await_stream_operation(|completion| unsafe {
            stream.stopCaptureWithCompletionHandler(Some(completion));
        });
        unsafe { objc_release(display.retained_ptr as *mut c_void) };
        stop_result.context("stopping ScreenCaptureKit stream")
    }
}
