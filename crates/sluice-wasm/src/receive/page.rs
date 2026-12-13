//! The page's side of a receive: its functions as a [`Sink`], and the objects handed to them.

use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use super::{Sink, Summary};
use crate::Bad;

/// The page's functions, as a [`Sink`].
pub(super) struct PageSink {
    pub(super) on_start: Function,
    pub(super) open_file: Function,
    pub(super) on_progress: Function,
    pub(super) signal: JsValue,
}

impl Sink for PageSink {
    type File = JsValue;

    async fn start(&mut self, summary: &Summary) -> Result<bool, Bad> {
        let list = js_sys::Array::new();
        for (path, size) in &summary.files {
            list.push(&entry(path, *size));
        }
        let object = Object::new();
        set(
            &object,
            "files",
            JsValue::from_f64(summary.files.len() as f64),
        );
        set(
            &object,
            "bytesTotal",
            JsValue::from_f64(summary.bytes as f64),
        );
        set(&object, "entries", list.into());
        let answer = settle(self.on_start.call1(&JsValue::NULL, &object))
            .await
            .map_err(|e| Bad(format!("the page's onStart failed: {e:?}")))?;
        Ok(answer.as_bool() == Some(true))
    }

    async fn open(&mut self, path: &str, size: u64) -> Result<JsValue, Bad> {
        settle(self.open_file.call1(&JsValue::NULL, &entry(path, size)))
            .await
            .map_err(|e| Bad(format!("the page could not open a file: {e:?}")))
    }

    async fn write(&mut self, file: &JsValue, bytes: Vec<u8>, offset: u64) -> Result<(), Bad> {
        let chunk = Uint8Array::from(bytes.as_slice());
        let returned = method(file, "write")
            .and_then(|write| write.call2(file, &chunk, &JsValue::from_f64(offset as f64)));
        settle(returned)
            .await
            .map(|_| ())
            .map_err(|e| Bad(format!("the page's writer failed: {e:?}")))
    }

    async fn close(&mut self, file: JsValue) -> Result<(), Bad> {
        let returned = method(&file, "close").and_then(|close| close.call0(&file));
        settle(returned)
            .await
            .map(|_| ())
            .map_err(|e| Bad(format!("the page's writer failed to close: {e:?}")))
    }

    fn progress(&mut self, done: u64, total: u64, file: &str) {
        let event = Object::new();
        set(&event, "bytesDone", JsValue::from_f64(done as f64));
        set(&event, "bytesTotal", JsValue::from_f64(total as f64));
        set(&event, "file", file.into());
        let _ = self.on_progress.call1(&JsValue::NULL, &event);
    }

    fn cancelled(&self) -> bool {
        !self.signal.is_undefined()
            && !self.signal.is_null()
            && Reflect::get(&self.signal, &"aborted".into())
                .ok()
                .and_then(|aborted| aborted.as_bool())
                == Some(true)
    }
}

/// A value a page's function returned, awaited when it is a promise.
async fn settle(returned: Result<JsValue, JsValue>) -> Result<JsValue, JsValue> {
    let value = returned?;
    match value.dyn_into::<Promise>() {
        Ok(promise) => JsFuture::from(promise).await,
        Err(value) => Ok(value),
    }
}

fn method(object: &JsValue, name: &str) -> Result<Function, JsValue> {
    Reflect::get(object, &name.into())?.dyn_into::<Function>()
}

fn entry(path: &str, size: u64) -> JsValue {
    let object = Object::new();
    set(&object, "path", path.into());
    set(&object, "size", JsValue::from_f64(size as f64));
    object.into()
}

pub(super) fn set(object: &Object, key: &str, value: JsValue) {
    let _ = Reflect::set(object, &key.into(), &value);
}
