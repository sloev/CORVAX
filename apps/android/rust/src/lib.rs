//! What Kotlin calls (io.github.sloev.corvax.Core). Every call is safe before the start and after the stop.
#![cfg(target_os = "android")]
use corvax_bridge::{Bridge, Https, Options, PORT, REST};
use corvax_iroh::Network;
use jni::objects::{JByteArray, JClass, JObject, JString};
use jni::sys::{jboolean, jlong, jstring};
use jni::JNIEnv;
use std::io::ErrorKind;
use std::sync::{Arc, Condvar, Mutex, Once};
use std::time::Duration;
use tokio::runtime::{Handle, Runtime};

const ANCHORS: &str = include_str!("../../../../anchors.txt");
struct Running { rt: Runtime, bridge: Bridge }
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
/// Counts what changed. Outside the runtime, so that waiting for it is safe while that stops.
static CHANGES: (Mutex<i64>, Condvar) = (Mutex::new(1), Condvar::new());
fn change() { *CHANGES.0.lock().unwrap() += 1; CHANGES.1.notify_all() }

fn running() -> Option<(Handle, Bridge)> { RUNNING.lock().unwrap().as_ref().map(|r| (r.rt.handle().clone(), r.bridge.clone())) }
fn text(env: &mut JNIEnv, s: &JString) -> String { env.get_string(s).map(Into::into).unwrap_or_default() }
fn give(env: JNIEnv, s: String) -> jstring { env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut()) }

/// `secret`: 64 bytes, the address's seed and then the endpoint's. Returns "", "port" when another app has the port, or
/// what went wrong.
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_start(mut env: JNIEnv, _: JClass, context: JObject, dir: JString, secret: JByteArray) -> jstring {
    let r = (|| -> Result<(), String> {
        let mut running = RUNNING.lock().unwrap();
        if running.is_some() { return Ok(()) }
        let dir = text(&mut env, &dir);
        let secret = env.convert_byte_array(&secret).map_err(|e| e.to_string())?;
        let (seed, endpoint) = match (secret.get(..32).map(<[u8; 32]>::try_from), secret.get(32..).map(<[u8; 32]>::try_from)) { (Some(Ok(a)), Some(Ok(b))) => (a, b), _ => return Err("the key is damaged".into()) };
        // iroh reads the phone's DNS servers through this
        static ONCE: Once = Once::new();
        let vm = env.get_java_vm().map_err(|e| e.to_string())?;
        let context = env.new_global_ref(context).map_err(|e| e.to_string())?;
        ONCE.call_once(|| {
            // SAFETY: the VM lives as long as the process. The context is a global reference to the application, which
            // is never freed, so it stays valid too.
            unsafe { corvax_iroh::iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), context.as_raw().cast()) }
            std::mem::forget(context);
        });
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
        let start = async { Bridge::start(Options { seed, endpoint, dir: dir.into(), port: PORT, anchors: ANCHORS.into(), net: Arc::new(Https::new()?), network: Network::Internet, rest: REST }).await };
        match rt.block_on(start) {
            Ok(bridge) => {
                let b = bridge.clone();
                rt.spawn(async move { let mut seen = 0; loop { seen = b.changed(seen).await; change() } });
                change();
                *running = Some(Running { rt, bridge });
                Ok(())
            }
            Err(e) => { rt.shutdown_background(); Err(if e.kind() == ErrorKind::AddrInUse { "port".into() } else { e.to_string() }) }
        }
    })();
    give(env, r.err().unwrap_or_default())
}
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_stop(_: JNIEnv, _: JClass) {
    let r = RUNNING.lock().unwrap().take();
    if let Some(r) = r { r.bridge.note("stopped"); drop(r.bridge); r.rt.shutdown_timeout(Duration::from_secs(1)); change() }
}
/// JSON: address, question, grants. "" while it isn't running.
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_status(env: JNIEnv, _: JClass) -> jstring { give(env, running().map(|r| r.1.status().to_string()).unwrap_or_default()) }
/// JSON: how much went each way in the last hour, by grant. "" while it isn't running.
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_traffic(env: JNIEnv, _: JClass) -> jstring { give(env, running().map(|r| r.1.traffic().to_string()).unwrap_or_default()) }
/// The newest line first. Each starts with the time in seconds.
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_log(env: JNIEnv, _: JClass) -> jstring { give(env, running().map(|r| r.1.log().join("\n")).unwrap_or_default()) }
/// Waits up to a minute for something new since `seen`. Returns the new count.
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_changed(_: JNIEnv, _: JClass, seen: jlong) -> jlong {
    let n = CHANGES.0.lock().unwrap();
    *CHANGES.1.wait_timeout_while(n, Duration::from_secs(60), |n| *n == seen).unwrap().0
}
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_answer(mut env: JNIEnv, _: JClass, id: JString, allow: jboolean) -> jboolean {
    let id = text(&mut env, &id);
    running().is_some_and(|r| r.1.answer(&id, allow != 0)).into()
}
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_remove(mut env: JNIEnv, _: JClass, id: JString) {
    let id = text(&mut env, &id);
    if let Some((_, b)) = running() { b.remove(&id); }
}
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_note(mut env: JNIEnv, _: JClass, what: JString) {
    let what = text(&mut env, &what);
    if let Some((_, b)) = running() { b.note(&what) }
}
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_networkChanged(mut env: JNIEnv, _: JClass, what: JString) {
    let what = text(&mut env, &what);
    if let Some((rt, b)) = running() { rt.spawn(async move { b.network_changed(&what).await }); }
}
/// A QR code: one line per row, `1` is dark.
#[no_mangle]
pub extern "system" fn Java_io_github_sloev_corvax_Core_qr(mut env: JNIEnv, _: JClass, what: JString) -> jstring {
    let what = text(&mut env, &what);
    let rows = qrcode::QrCode::new(what).map(|q| { let w = q.width(); q.to_colors().chunks(w).map(|r| r.iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect::<String>()).collect::<Vec<_>>().join("\n") });
    give(env, rows.unwrap_or_default())
}
