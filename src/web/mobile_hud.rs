use crate::touch_hud::{self, Picture};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn set_touch_hud(on: bool) {
    touch_hud::set_active(on);
}

#[wasm_bindgen]
pub fn touch_hud_state() -> String {
    touch_hud::state()
}

#[wasm_bindgen]
pub fn touch_hud_command(json: String) {
    if touch_hud::queue(json) {
        super::wake();
    }
}

#[wasm_bindgen]
pub fn touch_hud_picture(id: String) -> JsValue {
    match touch_hud::picture(id, |width, height, rgba| {
        let object = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&object, &"width".into(), &width.into());
        let _ = js_sys::Reflect::set(&object, &"height".into(), &height.into());
        let data = js_sys::Uint8ClampedArray::from(rgba);
        let _ = js_sys::Reflect::set(&object, &"data".into(), &data);
        object
    }) {
        Picture::Pending => JsValue::NULL,
        Picture::Missing => JsValue::UNDEFINED,
        Picture::Ready(object) => object.into(),
    }
}
