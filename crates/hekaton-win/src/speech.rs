//! Speaking aloud with the Windows voice (SAPI), for the `say` step. One thread owns the voice; a
//! new line cuts off the one still playing, and an empty line only stops it. Nothing is sent
//! anywhere: SAPI's voices are on this computer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Media::Speech::{
    ISpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SPRS_DONE, SPVOICESTATUS, SpVoice,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{HSTRING, PWSTR};

/// The line to the speech thread, started on the first `say`.
static SPEAKER: OnceLock<Mutex<Sender<String>>> = OnceLock::new();

/// A line is playing.
static SPEAKING: AtomicBool = AtomicBool::new(false);

/// The voice could not be made on this computer.
static NO_VOICE: AtomicBool = AtomicBool::new(false);

/// Speak `text` (empty: stop speaking). Returns at once.
pub(crate) fn say(text: &str) -> Result<(), String> {
    if NO_VOICE.load(Ordering::SeqCst) {
        return Err("this computer has no Windows voice to speak with".into());
    }
    // the line counts as playing from now, so an ear's words that arrive before the voice starts
    // are not taken for the person's
    SPEAKING.store(!text.is_empty(), Ordering::SeqCst);
    let speaker = SPEAKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        let started = std::thread::Builder::new()
            .name("speech".into())
            .spawn(move || run(&rx));
        if started.is_err() {
            NO_VOICE.store(true, Ordering::SeqCst);
        }
        Mutex::new(tx)
    });
    let sent = speaker
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .send(text.to_string());
    if sent.is_err() || NO_VOICE.load(Ordering::SeqCst) {
        SPEAKING.store(false, Ordering::SeqCst);
        return Err("this computer has no Windows voice to speak with".into());
    }
    Ok(())
}

/// Is a line playing?
pub(crate) fn speaking() -> bool {
    SPEAKING.load(Ordering::SeqCst)
}

fn run(rx: &mpsc::Receiver<String>) {
    // SAFETY: this thread's own COM start, balanced below
    let inited = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    // SAFETY: an in-process COM class on this thread
    match unsafe { CoCreateInstance::<_, ISpVoice>(&SpVoice, None, CLSCTX_ALL) } {
        Ok(voice) => serve(&voice, rx),
        Err(_) => {
            NO_VOICE.store(true, Ordering::SeqCst);
            SPEAKING.store(false, Ordering::SeqCst);
        }
    }
    if inited {
        // SAFETY: balances the CoInitializeEx above; the voice was released
        unsafe { CoUninitialize() };
    }
}

fn serve(voice: &ISpVoice, rx: &mpsc::Receiver<String>) {
    let mut next = rx.recv().ok();
    while let Some(text) = next.take() {
        SPEAKING.store(!text.is_empty(), Ordering::SeqCst);
        speak(voice, &text);
        // play it out, unless a new line comes first
        let cut_in = loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => break Some(line),
                Err(RecvTimeoutError::Timeout) if done(voice) => break None,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        if cut_in.is_some() {
            next = cut_in;
            continue;
        }
        // a moment for the room to go quiet before an ear's words count again
        std::thread::sleep(Duration::from_millis(300));
        next = match rx.try_recv() {
            Ok(line) => Some(line),
            Err(_) => {
                SPEAKING.store(false, Ordering::SeqCst);
                rx.recv().ok()
            }
        };
    }
}

fn speak(voice: &ISpVoice, text: &str) {
    let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32;
    let line = HSTRING::from(text);
    // SAFETY: the voice lives on this thread; the text outlives the call (SAPI copies it)
    let _ = unsafe { voice.Speak(&line, flags, None) };
}

fn done(voice: &ISpVoice) -> bool {
    let mut status = SPVOICESTATUS::default();
    let mut bookmark = PWSTR::null();
    // SAFETY: both out-pointers are valid for the call
    if unsafe { voice.GetStatus(&mut status, &mut bookmark) }.is_err() {
        return true;
    }
    if !bookmark.is_null() {
        // SAFETY: SAPI allocated it with CoTaskMemAlloc
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(bookmark.0 as *const _)) };
    }
    status.dwRunningState == SPRS_DONE.0 as u32
}
