//! Serialize retained definitions at the browser boundary.

use js_sys::{Array, Object, Reflect};
use ranim_core::animation::def_node::{AnimDefNode, AnimDefNodeContent};
use wasm_bindgen::JsValue;

pub(super) fn snapshot(duration: f64, roots: &[AnimDefNode]) -> Result<JsValue, JsValue> {
    object(&[("duration", duration.into()), ("roots", nodes(roots)?)])
}

fn nodes(definitions: &[AnimDefNode]) -> Result<JsValue, JsValue> {
    let result = Array::new();
    for definition in definitions {
        let kind = match &definition.content {
            AnimDefNodeContent::Stack(_) => "stack",
            AnimDefNodeContent::Sequence(_) => "sequence",
            AnimDefNodeContent::Scoped { .. } => "scoped",
            AnimDefNodeContent::Tagged { .. } => "tagged",
            AnimDefNodeContent::Derived(_) => "derived",
            AnimDefNodeContent::DerivedScoped { .. } => "derived_scoped",
            AnimDefNodeContent::Leaf(_) => {
                if definition.is_audio() {
                    "audio"
                } else {
                    "anim"
                }
            }
        };
        let range = definition.time_range();
        let active = definition.active_range();
        let content_duration = definition.content_duration_secs();
        let scope_val = match definition.scope_def() {
            Some(scope) => {
                let window_val = match scope.resolved_window(content_duration) {
                    Some(w) => Array::of2(&w.start.into(), &w.end.into()).into(),
                    None => JsValue::NULL,
                };
                object(&[
                    ("name", scope.scope_name().into()),
                    ("isStatic", scope.is_static().into()),
                    ("range", window_val),
                    ("holdAfter", scope.hold_after().into()),
                ])?
            }
            None => JsValue::NULL,
        };
        result.push(&object(&[
            ("name", definition.anim_name().into()),
            ("kind", kind.into()),
            (
                "range",
                Array::of2(&range.start.into(), &range.end.into()).into(),
            ),
            ("holdBefore", definition.hold_before().into()),
            ("holdAfter", definition.hold_after().into()),
            (
                "activeRange",
                Array::of2(&active.start.into(), &active.end.into()).into(),
            ),
            ("contentDuration", content_duration.into()),
            ("enabled", definition.enabled().into()),
            ("scope", scope_val),
            (
                "simStep",
                definition
                    .sim_step()
                    .map(JsValue::from)
                    .unwrap_or(JsValue::NULL),
            ),
            ("children", nodes(definition.definitions())?),
        ])?);
    }
    Ok(result.into())
}

fn object(fields: &[(&str, JsValue)]) -> Result<JsValue, JsValue> {
    let result = Object::new();
    for (key, value) in fields {
        Reflect::set(&result, &JsValue::from_str(key), value)?;
    }
    Ok(result.into())
}
