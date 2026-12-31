//! What `Hub.java` calls.

use hub::embed;
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;

/// Returns the address for the window, or `!` and what went wrong.
#[no_mangle]
pub extern "system" fn Java_com_kodescape_keymoor_Hub_start<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, data: JString<'a>, web: JString<'a>) -> jstring {
    let answer = begin(&mut env, &data, &web).unwrap_or_else(|e| format!("!{e}"));
    env.new_string(answer).map_or(std::ptr::null_mut(), |s| s.into_raw())
}
fn begin(env: &mut JNIEnv, data: &JString, web: &JString) -> Result<String, String> {
    let mut text = |s: &JString| env.get_string(s).map(String::from).map_err(|e| e.to_string());
    let (data, web) = (text(data)?, text(web)?);
    let listener = embed::listen(embed::PORT).map_err(|e| format!("Another app uses port {} on this device, which Keymoor needs. ({e})", embed::PORT))?;
    embed::start(listener, data.into(), web.into(), env!("CARGO_PKG_VERSION"), |_| {})
}
