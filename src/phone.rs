//! The core inside the Android app. It runs as WebAssembly: the screens call `lanelog_call`, and the app outside
//! provides files, the clock and Bluetooth. Buffers handed out start with their length as four bytes.
use crate::{api::{App, Call, Reply, Task}, proto::{self, Incoming, Outgoing}, store::{Disk, Store}, talk::Link};
use anyhow::{bail, ensure, Context as _, Result};
use chrono::{DateTime, FixedOffset, Utc};
use std::{cell::RefCell, collections::VecDeque, future::{poll_fn, Future}, pin::Pin, sync::{Mutex, OnceLock}, task::{Context, Poll, Waker}, time::Duration};

#[link(wasm_import_module = "app")]
extern "C" {
    fn disk_get(kind: *const u8, kind_len: usize, name: *const u8, name_len: usize) -> *mut u8;
    fn disk_put(kind: *const u8, kind_len: usize, name: *const u8, name_len: usize, data: *const u8, len: usize) -> i32;
    fn disk_delete(kind: *const u8, kind_len: usize, name: *const u8, name_len: usize) -> i32;
    fn disk_list(kind: *const u8, kind_len: usize) -> *mut u8;
    fn ble_open();
    fn ble_send(data: *const u8, len: usize);
    fn ble_close();
    /// milliseconds since 1970
    fn now_ms() -> f64;
    fn offset_minutes() -> i32;
}

#[no_mangle]
pub extern "C" fn lanelog_alloc(len: usize) -> *mut u8 { Box::into_raw(vec![0u8; len].into_boxed_slice()).cast() }
/// # Safety
/// Takes back exactly what `lanelog_alloc` gave out.
#[no_mangle]
pub unsafe extern "C" fn lanelog_free(p: *mut u8, len: usize) { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len))) }

/// Takes over a buffer with a length in front. Null means there is nothing.
unsafe fn take(p: *mut u8) -> Option<Vec<u8>> {
    if p.is_null() { return None }
    let len = u32::from_le_bytes(*p.cast::<[u8; 4]>()) as usize;
    let out = std::slice::from_raw_parts(p.add(4), len).to_vec();
    lanelog_free(p, len + 4);
    Some(out)
}
fn give(data: &[u8]) -> *mut u8 {
    let p = lanelog_alloc(data.len() + 4);
    // SAFETY: the buffer was just made large enough
    unsafe {
        std::ptr::copy_nonoverlapping((data.len() as u32).to_le_bytes().as_ptr(), p, 4);
        std::ptr::copy_nonoverlapping(data.as_ptr(), p.add(4), data.len());
    }
    p
}

struct Phone;
// SAFETY of all calls below: pointers come from live slices and the app only reads them during the call
impl Disk for Phone {
    fn get(&self, k: &str, n: &str) -> Result<Option<Vec<u8>>> { Ok(unsafe { take(disk_get(k.as_ptr(), k.len(), n.as_ptr(), n.len())) }) }
    fn put(&self, k: &str, n: &str, d: &[u8]) -> Result<()> {
        ensure!(unsafe { disk_put(k.as_ptr(), k.len(), n.as_ptr(), n.len(), d.as_ptr(), d.len()) } == 1, "could not save. Is the phone full?");
        Ok(())
    }
    fn delete(&self, k: &str, n: &str) -> Result<()> {
        ensure!(unsafe { disk_delete(k.as_ptr(), k.len(), n.as_ptr(), n.len()) } == 1, "could not delete");
        Ok(())
    }
    fn list(&self, k: &str) -> Result<Vec<String>> {
        let b = unsafe { take(disk_list(k.as_ptr(), k.len())) }.context("could not read the library")?;
        Ok(String::from_utf8(b)?.lines().filter(|l| !l.is_empty()).map(Into::into).collect())
    }
}

enum Event { Open, Data(Vec<u8>), Closed(String) }
static EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
static APP: OnceLock<App> = OnceLock::new();
thread_local!(static WORK: RefCell<Option<Pin<Box<dyn Future<Output = ()>>>>> = const { RefCell::new(None) });

fn clock() -> Duration { Duration::from_millis(unsafe { now_ms() } as u64) }

async fn event(wait: Duration) -> Result<Event> {
    let end = clock() + wait;
    poll_fn(|_| match EVENTS.lock().unwrap().pop_front() {
        Some(e) => Poll::Ready(Ok(e)),
        None if clock() >= end => Poll::Ready(Err(anyhow::anyhow!("the goggles stopped answering"))),
        None => Poll::Pending,
    }).await
}

struct Bluetooth;
impl Link for Bluetooth {
    async fn send(&mut self, m: Outgoing) -> Result<()> {
        let b = m.encode();
        unsafe { ble_send(b.as_ptr(), b.len()) }
        Ok(())
    }
    async fn receive(&mut self, wait: Duration) -> Result<Incoming> {
        loop {
            match event(wait).await? {
                Event::Data(b) => return proto::decode(&b),
                Event::Closed(why) => bail!("{why}"),
                Event::Open => {}
            }
        }
    }
    fn now(&self) -> Duration { clock() }
}

async fn goggles(app: &App, task: Task) -> Result<String> {
    EVENTS.lock().unwrap().clear();
    unsafe { ble_open() }
    // pairing waits for the person to compare codes, so allow plenty of time
    let r = async {
        loop {
            match event(Duration::from_secs(90)).await? { Event::Open => break, Event::Closed(why) => bail!("{why}"), Event::Data(_) => {} }
        }
        app.run(&mut Bluetooth, task, unsafe { now_ms() } as i64 / 1000).await
    }.await;
    unsafe { ble_close() }
    r
}

fn app() -> Result<&'static App> {
    if APP.get().is_none() { let _ = APP.set(App::new(Store::new(Box::new(Phone))?, "android")); }
    APP.get().context("could not start")
}

/// Request: method, newline, path, newline, body. Answer: status, newline, kind, newline, file name, newline, body.
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn lanelog_call(p: *const u8, len: usize) -> *mut u8 {
    let r = std::slice::from_raw_parts(p, len);
    let mut parts = r.splitn(3, |b| *b == b'\n');
    let mut text = || std::str::from_utf8(parts.next().unwrap_or(&[])).unwrap_or("");
    let (method, path) = (text(), text());
    let body = parts.next().unwrap_or(&[]);
    let offset = FixedOffset::east_opt(offset_minutes() * 60).unwrap_or(FixedOffset::east_opt(0).unwrap());
    let now = DateTime::<Utc>::from_timestamp_millis(now_ms() as i64).unwrap_or_default().with_timezone(&offset);
    let json = |status: u16, v: serde_json::Value| (status, "application/json", String::new(), v.to_string().into_bytes());
    let (status, mime, name, data) = match app() {
        Err(e) => json(500, serde_json::json!({ "error": format!("{e:#}") })),
        Ok(a) => match a.handle(&Call { method, path, body, now }) {
            Reply::Json(s, v) => json(s, v),
            Reply::File { mime, name, data } => (200, mime, name, data),
            Reply::Start(task) => {
                WORK.with(|w| *w.borrow_mut() = Some(Box::pin(async move { a.finish(goggles(a, task).await) })));
                lanelog_tick();
                json(200, serde_json::json!({}))
            }
        },
    };
    give(&[format!("{status}\n{mime}\n{name}\n").as_bytes(), &data].concat())
}

/// kind 0: connected, 1: data arrived, 2: closed, with the reason as text.
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn lanelog_event(kind: u32, p: *const u8, len: usize) {
    let b = if len == 0 { vec![] } else { std::slice::from_raw_parts(p, len).to_vec() };
    EVENTS.lock().unwrap().push_back(match kind { 0 => Event::Open, 1 => Event::Data(b), _ => Event::Closed(String::from_utf8_lossy(&b).into_owned()) });
    lanelog_tick();
}

/// Lets a running Bluetooth task continue. Called on every event and a few times a second.
#[no_mangle]
pub extern "C" fn lanelog_tick() {
    WORK.with(|w| {
        // taken out while it runs, so an event arriving in the middle cannot collide with it
        let Some(mut f) = w.borrow_mut().take() else { return };
        if f.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending() { *w.borrow_mut() = Some(f) }
    });
}
