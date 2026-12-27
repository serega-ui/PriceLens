use libloading::os::windows::Library;
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_char, c_void},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

type Api = *mut c_void;

#[derive(Clone, Copy)]
pub enum Mode {
    Number,
    FullLine,
}
pub struct Text {
    pub value: String,
    pub confidence: i32,
}

#[derive(Default, Debug, PartialEq)]
pub enum OcrRun {
    #[default]
    Skipped,
    First,
    Repeat,
}

struct Measurement {
    active: Arc<AtomicBool>,
    report: OcrReport,
}

impl Measurement {
    fn active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
pub struct OcrReport {
    pub text: Vec<String>,
    pub run: OcrRun,
    pub loading: Duration,
    pub preparation: Duration,
    pub ocr: Duration,
}

/// Reuses Tesseract on one worker thread. The owner calls `expire` on
/// wakeup before submitting a frame, or `unload` when the client exits.
#[derive(Default)]
pub struct OcrSession {
    engines: RefCell<[Option<Engine>; 2]>,
    deadline: Cell<Option<Instant>>,
    measurement: RefCell<Option<Measurement>>,
}

impl OcrSession {
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline.get()
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        if self.deadline().is_some_and(|end| now >= end) {
            self.unload();
            return true;
        }
        false
    }

    pub fn unload(&mut self) {
        *self = Self::default();
    }

    pub fn offer(&mut self, frame: &crate::Frame) -> Option<crate::Offer> {
        frame.offer_with(self)
    }

    /// Collect OCR passes for this request only, before interpreting the amount.
    pub fn offer_with_text(&mut self, frame: &crate::Frame) -> (Option<crate::Offer>, Vec<String>) {
        let (offer, report) = self.measure(frame, Arc::new(AtomicBool::new(true)));
        (offer, report.unwrap_or_default().text)
    }

    pub fn measure(
        &mut self,
        frame: &crate::Frame,
        active: Arc<AtomicBool>,
    ) -> (Option<crate::Offer>, Option<OcrReport>) {
        *self.measurement.get_mut() = Some(Measurement {
            active,
            report: OcrReport::default(),
        });
        let offer = self.offer(frame);
        let report = self
            .measurement
            .get_mut()
            .take()
            .filter(Measurement::active)
            .map(|measurement| measurement.report);
        (offer, report)
    }

    fn active_report(&self) -> Option<std::cell::RefMut<'_, OcrReport>> {
        std::cell::RefMut::filter_map(self.measurement.borrow_mut(), |state| {
            state.as_mut().filter(|m| m.active()).map(|m| &mut m.report)
        })
        .ok()
    }

    pub(crate) fn start_stage(&self) -> Option<Instant> {
        self.measurement
            .borrow()
            .as_ref()?
            .active()
            .then(Instant::now)
    }

    pub(crate) fn finish_stage(
        &self,
        start: Option<Instant>,
        stage: fn(&mut OcrReport) -> &mut Duration,
    ) {
        if let Some(start) = start
            && let Some(mut report) = self.active_report()
        {
            *stage(&mut report) += start.elapsed();
        }
    }

    pub(crate) fn read(&self, image: &[u8], width: usize, recognition: Mode) -> Option<Text> {
        let mut engines = self.engines.borrow_mut();
        let slot = &mut engines[recognition as usize];
        if slot.is_none() {
            let start = self.start_stage();
            *slot = Engine::load(recognition);
            self.finish_stage(start, |r| &mut r.loading);
        }
        let engine = slot.as_mut()?;
        if let Some(mut report) = self.active_report()
            && report.run == OcrRun::Skipped
        {
            report.run = if self.deadline().is_none() {
                OcrRun::First
            } else {
                OcrRun::Repeat
            };
        }
        self.deadline
            .set(Some(Instant::now() + Duration::from_secs(300)));
        let start = self.start_stage();
        let text = engine.read(image, width);
        self.finish_stage(start, |r| &mut r.ocr);
        let text = text?;
        if let Some(mut report) = self.active_report()
            && !text.value.is_empty()
        {
            report.text.push(text.value.clone());
        }
        Some(text)
    }
}

struct Engine {
    api: Api,
    delete: unsafe extern "C" fn(Api),
    input: unsafe extern "C" fn(Api, *const u8, i32, i32, i32, i32),
    read: unsafe extern "C" fn(Api) -> *mut c_char,
    confidence: unsafe extern "C" fn(Api) -> i32,
    free: unsafe extern "C" fn(*mut c_char),
    clear: unsafe extern "C" fn(Api),
    // Keep all function pointers valid through TessBaseAPIDelete.
    _library: Library,
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.delete)(self.api) }
    }
}

impl Engine {
    fn load(recognition: Mode) -> Option<Self> {
        #[cfg(feature = "bundled-ocr")]
        let (data, library) = (
            std::env::current_exe().ok()?.parent()?.join("ocr"),
            "tesseract50.dll",
        );
        #[cfg(not(feature = "bundled-ocr"))]
        let (data, library) = (
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target"),
            r"tess\x64\tesseract50.dll",
        );
        let path = data.join(library);
        let data = CString::new(data.to_str()?).ok()?;
        // Tesseract 5 C API (capi.h). Load dependencies from the DLL folder and System32.
        // Resolve every symbol before allocating the engine. Both buffers outlive recognition.
        unsafe {
            let lib = Library::load_with_flags(
                path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .ok()?;
            let create = lib
                .get::<unsafe extern "C" fn() -> Api>(b"TessBaseAPICreate")
                .ok()?;
            let delete = lib
                .get::<unsafe extern "C" fn(Api)>(b"TessBaseAPIDelete")
                .ok()?;
            let init = lib
                .get::<unsafe extern "C" fn(Api, *const c_char, *const c_char) -> i32>(
                    b"TessBaseAPIInit3",
                )
                .ok()?;
            let mode = lib
                .get::<unsafe extern "C" fn(Api, i32)>(b"TessBaseAPISetPageSegMode")
                .ok()?;
            let input = lib
                .get::<unsafe extern "C" fn(Api, *const u8, i32, i32, i32, i32)>(
                    b"TessBaseAPISetImage",
                )
                .ok()?;
            let read = lib
                .get::<unsafe extern "C" fn(Api) -> *mut c_char>(b"TessBaseAPIGetUTF8Text")
                .ok()?;
            let confidence = lib
                .get::<unsafe extern "C" fn(Api) -> i32>(b"TessBaseAPIMeanTextConf")
                .ok()?;
            let free = lib
                .get::<unsafe extern "C" fn(*mut c_char)>(b"TessDeleteText")
                .ok()?;
            let clear = lib
                .get::<unsafe extern "C" fn(Api)>(b"TessBaseAPIClear")
                .ok()?;
            let api = create();
            if api.is_null() {
                return None;
            }
            if init(
                api,
                data.as_ptr(),
                match recognition {
                    Mode::Number => c"eng",
                    Mode::FullLine => c"eng+rus",
                }
                .as_ptr(),
            ) != 0
            {
                delete(api);
                return None;
            }
            mode(api, 7); // PSM_SINGLE_LINE
            Some(Self {
                api,
                delete: *delete,
                input: *input,
                read: *read,
                confidence: *confidence,
                free: *free,
                clear: *clear,
                _library: lib,
            })
        }
    }

    fn read(&mut self, image: &[u8], width: usize) -> Option<Text> {
        let api = self.api;
        let mut result = None;
        unsafe {
            (self.input)(
                api,
                image.as_ptr(),
                width as i32,
                (image.len() / width) as i32,
                1,
                width as i32,
            );
            let text = (self.read)(api);
            if !text.is_null() {
                result = CStr::from_ptr(text).to_str().ok().map(|s| Text {
                    value: s.split_whitespace().collect(),
                    confidence: (self.confidence)(api),
                });
                (self.free)(text);
            }
            (self.clear)(api);
        }
        result
    }
}
