//! What `dr-platform` asks of Android's Java side: the Keystore, the
//! clipboard's formatting and the system's picture decoder (`MainActivity`).

use android_activity::AndroidApp;
use dr_platform::android::System;
use dr_platform::image_codec::Decoded;
use dr_platform::secrets::{Result, Seal, SecretError};
use jni::objects::{JByteArray, JIntArray, JObject, JObjectArray, JString, JValue};
use jni::{jni_sig, jni_str};

use crate::activity::with_activity;

pub struct Android(pub AndroidApp);

impl Android {
    /// `seal` or `unseal`; both take bytes and a name, and give bytes or null.
    fn vault(
        &self,
        method: &'static jni::strings::JNIStr,
        bytes: &[u8],
        owner: &str,
        operation: &'static str,
    ) -> Result<Option<Vec<u8>>> {
        with_activity(&self.0, |env, activity| {
            let bytes = env.byte_array_from_slice(bytes)?;
            let owner = env.new_string(owner)?;
            let answer = env
                .call_method(
                    activity,
                    method,
                    jni_sig!("([BLjava/lang/String;)[B"),
                    &[JValue::Object(&bytes), JValue::Object(&owner)],
                )?
                .l()?;
            if answer.is_null() {
                return Ok(None);
            }
            let answer = env.cast_local::<JByteArray>(answer)?;
            env.convert_byte_array(&answer).map(Some)
        })
        .map_err(|e| {
            // Java's own words are in logcat; they name no value.
            log::warn!("the Keystore did not {operation}: {e}");
            SecretError::Platform { operation, code: 0 }
        })
    }
}

impl Seal for Android {
    fn seal(&self, plain: &[u8], owner: &str) -> Result<Vec<u8>> {
        self.vault(jni_str!("seal"), plain, owner, "write")?
            .ok_or(SecretError::Damaged)
    }

    fn unseal(&self, sealed: &[u8], owner: &str) -> Result<Option<Vec<u8>>> {
        self.vault(jni_str!("unseal"), sealed, owner, "read")
    }
}

impl System for Android {
    fn clipboard_html(&self) -> Option<String> {
        let read = with_activity(&self.0, |env, activity| {
            let html = env
                .call_method(
                    activity,
                    jni_str!("clipboardHtml"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            text(env, html)
        });
        read.unwrap_or_else(|e| {
            log::warn!("the clipboard's formatting could not be read: {e}");
            None
        })
    }

    fn add_clipboard_html(&self, html: &str) {
        let added = with_activity(&self.0, |env, activity| {
            let html = env.new_string(html)?;
            env.call_method(
                activity,
                jni_str!("addClipboardHtml"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&html)],
            )
            .map(drop)
        });
        // Android takes no clip of a megabyte or more; the text is there.
        if let Err(e) = added {
            log::warn!("the copy goes without its formatting: {e}");
        }
    }

    fn picture(&self, bytes: &[u8], side: u32) -> std::result::Result<Option<Decoded>, String> {
        with_activity(&self.0, |env, activity| {
            let bytes = env.byte_array_from_slice(bytes)?;
            let side = JValue::Int(i32::try_from(side).unwrap_or(i32::MAX));
            let answer = env
                .call_method(
                    activity,
                    jni_str!("decodePicture"),
                    jni_sig!("([BI)[Ljava/lang/Object;"),
                    &[JValue::Object(&bytes), side],
                )?
                .l()?;
            decoded(env, answer)
        })
        .map_err(|e| format!("the system could not decode the picture: {e}"))
    }
}

/// What `MainActivity.decodePicture` answers with.
fn decoded(env: &mut jni::Env<'_>, answer: JObject<'_>) -> jni::errors::Result<Option<Decoded>> {
    if answer.is_null() {
        return Ok(None);
    }
    let answer = env.cast_local::<JObjectArray<JObject>>(answer)?;
    let size = answer.get_element(env, 0)?;
    let size = env.cast_local::<JIntArray>(size)?;
    let mut sides = [0; 2];
    size.get_region(env, 0, &mut sides)?;
    let [width, height] = sides.map(|side| u32::try_from(side).unwrap_or(0));
    let pixels = answer.get_element(env, 1)?;
    let rgba = if pixels.is_null() {
        Vec::new()
    } else {
        let pixels = env.cast_local::<JByteArray>(pixels)?;
        env.convert_byte_array(&pixels)?
    };
    Ok(Some(Decoded {
        width,
        height,
        rgba,
    }))
}

/// A Java string that may be null.
pub fn text(env: &mut jni::Env<'_>, text: JObject<'_>) -> jni::errors::Result<Option<String>> {
    if text.is_null() {
        return Ok(None);
    }
    let text = env.cast_local::<JString>(text)?;
    Ok(Some(text.mutf8_chars(env)?.into()))
}
