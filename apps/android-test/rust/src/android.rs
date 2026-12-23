//! What Kotlin calls (dev.corvax.test.Core).
use crate::{Node, PORT};
use jni::objects::{JClass, JObject, JString};
use jni::sys::jstring;
use jni::JNIEnv;
use std::sync::{Arc, OnceLock};
use tokio::runtime::Runtime;

struct Running { rt: Runtime, node: Arc<Node> }
static RUNNING: OnceLock<Running> = OnceLock::new();

fn text(env: &mut JNIEnv, s: &JString) -> String { env.get_string(s).map(Into::into).unwrap_or_default() }

/// Start once per process. Returns "" or what went wrong.
#[no_mangle]
pub extern "system" fn Java_dev_corvax_test_Core_start(mut env: JNIEnv, _: JClass, context: JObject, dir: JString) -> jstring {
    let r = (|| -> Result<(), String> {
        if RUNNING.get().is_some() { return Ok(()) }
        let dir = text(&mut env, &dir);
        let context = env.new_global_ref(context).map_err(|e| e.to_string())?;
        let vm = env.get_java_vm().map_err(|e| e.to_string())?;
        // iroh reads the phone's DNS servers through this
        static ONCE: std::sync::Once = std::sync::Once::new();
        // SAFETY: the VM lives as long as the process. The context is a global reference to the application, which
        // is never freed, so it stays valid too.
        ONCE.call_once(|| {
            unsafe { corvax_iroh::iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), context.as_raw().cast()) }
            std::mem::forget(context);
        });
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
        let node = rt.block_on(Node::start(std::path::Path::new(&dir), PORT)).map_err(|e| e.to_string())?;
        let _ = RUNNING.set(Running { rt, node });
        Ok(())
    })();
    env.new_string(r.err().unwrap_or_default()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_dev_corvax_test_Core_status(env: JNIEnv, _: JClass) -> jstring {
    let s = RUNNING.get().map(|r| r.node.status().to_string()).unwrap_or_default();
    env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_dev_corvax_test_Core_note(mut env: JNIEnv, _: JClass, what: JString) {
    let what = text(&mut env, &what);
    if let Some(r) = RUNNING.get() { r.node.note(&what) }
}

#[no_mangle]
pub extern "system" fn Java_dev_corvax_test_Core_networkChanged(mut env: JNIEnv, _: JClass, what: JString) {
    let what = text(&mut env, &what);
    if let Some(r) = RUNNING.get() { let n = r.node.clone(); r.rt.spawn(async move { n.network_changed(&what).await }); }
}
