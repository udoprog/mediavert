//! The manual, rendered from `manual/` by the trug-manual module and compiled
//! in through `build.rs`.

use std::rc::Rc;

use trug_manual::Manual;

thread_local! {
    static MANUAL: Rc<Manual> = Rc::new(decode(include_str!(concat!(env!("OUT_DIR"), "/manual.json"))));
}

/// The manual, decoded on first use. Without the module (`cargo test`,
/// clippy), build.rs includes an empty file, which is an empty manual.
pub fn get() -> Rc<Manual> {
    MANUAL.with(Rc::clone)
}

fn decode(json: &str) -> Manual {
    if json.trim().is_empty() {
        return empty();
    }

    match Manual::from_json(json) {
        Ok(manual) => manual,
        Err(error) => {
            web_sys::console::error_1(&format!("manual.json: {error}").into());
            empty()
        }
    }
}

fn empty() -> Manual {
    Manual {
        prefix: String::from("#/manual/"),
        pages: Vec::new(),
        navigation: Vec::new(),
    }
}
