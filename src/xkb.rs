use crate::ron_edit::XkbNames;
use anyhow::{Context, Result, bail, ensure};
use libloading::{Library, Symbol};
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;

const CONTEXT_NO_DEFAULT_INCLUDES: c_int = 1;
const KEY_UP: c_int = 0;
const KEY_DOWN: c_int = 1;
const STATE_MODS_EFFECTIVE: c_int = 1 << 3;
const KEYCODE_CAPS: u32 = 66;
const KEYCODE_LFSH: u32 = 50;
const KEYSYM_CAPS_LOCK: u32 = 0xffe5;

#[repr(C)]
struct RuleNames {
    rules: *const c_char,
    model: *const c_char,
    layout: *const c_char,
    variant: *const c_char,
    options: *const c_char,
}

type ContextNew = unsafe extern "C" fn(c_int) -> *mut c_void;
type ContextUnref = unsafe extern "C" fn(*mut c_void);
type IncludePathAppend = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type KeymapNew = unsafe extern "C" fn(*mut c_void, *const RuleNames, c_int) -> *mut c_void;
type KeymapUnref = unsafe extern "C" fn(*mut c_void);
type StateNew = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type StateUnref = unsafe extern "C" fn(*mut c_void);
type StateUpdateKey = unsafe extern "C" fn(*mut c_void, u32, c_int) -> c_int;
type StateKeyGetOneSym = unsafe extern "C" fn(*mut c_void, u32) -> u32;
type StateModNameIsActive = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_int;

struct Xkb {
    lib: Library,
}

impl Xkb {
    fn load() -> Result<Self> {
        let lib = unsafe { Library::new("libxkbcommon.so.0") }
            .context("cannot load libxkbcommon.so.0")?;
        Ok(Self { lib })
    }

    fn sym<T>(&self, name: &[u8]) -> Result<Symbol<'_, T>> {
        unsafe { self.lib.get(name) }
            .with_context(|| format!("libxkbcommon has no {}", String::from_utf8_lossy(name)))
    }
}

fn cstr(s: &str) -> Result<CString> {
    CString::new(s).context("string contains NUL")
}

pub enum Includes<'a> {
    Default,
    Only(&'a [&'a Path]),
}

pub fn verify(names: &XkbNames, options: &str, includes: Includes<'_>) -> Result<()> {
    let xkb = Xkb::load()?;
    let context_new: Symbol<ContextNew> = xkb.sym(b"xkb_context_new\0")?;
    let context_unref: Symbol<ContextUnref> = xkb.sym(b"xkb_context_unref\0")?;
    let include_append: Symbol<IncludePathAppend> =
        xkb.sym(b"xkb_context_include_path_append\0")?;
    let keymap_new: Symbol<KeymapNew> = xkb.sym(b"xkb_keymap_new_from_names\0")?;
    let keymap_unref: Symbol<KeymapUnref> = xkb.sym(b"xkb_keymap_unref\0")?;
    let state_new: Symbol<StateNew> = xkb.sym(b"xkb_state_new\0")?;
    let state_unref: Symbol<StateUnref> = xkb.sym(b"xkb_state_unref\0")?;
    let update_key: Symbol<StateUpdateKey> = xkb.sym(b"xkb_state_update_key\0")?;
    let get_sym: Symbol<StateKeyGetOneSym> = xkb.sym(b"xkb_state_key_get_one_sym\0")?;
    let mod_active: Symbol<StateModNameIsActive> = xkb.sym(b"xkb_state_mod_name_is_active\0")?;

    let rules = cstr(&names.rules)?;
    let model = cstr(&names.model)?;
    let layout = cstr(&names.layout)?;
    let variant = cstr(&names.variant)?;
    let options = cstr(options)?;
    let lock = cstr("Lock")?;
    let rule_names = RuleNames {
        rules: rules.as_ptr(),
        model: model.as_ptr(),
        layout: layout.as_ptr(),
        variant: variant.as_ptr(),
        options: options.as_ptr(),
    };

    unsafe {
        let flags = match includes {
            Includes::Default => 0,
            Includes::Only(_) => CONTEXT_NO_DEFAULT_INCLUDES,
        };
        let ctx = context_new(flags);
        ensure!(!ctx.is_null(), "xkb_context_new failed");
        if let Includes::Only(paths) = includes {
            for p in paths {
                let p = cstr(&p.to_string_lossy())?;
                include_append(ctx, p.as_ptr());
            }
        }
        let keymap = keymap_new(ctx, &rule_names, 0);
        context_unref(ctx);
        if keymap.is_null() {
            bail!(
                "the keymap does not compile with options \"{}\"",
                options.to_string_lossy()
            );
        }
        let state = state_new(keymap);
        keymap_unref(keymap);
        ensure!(!state.is_null(), "xkb_state_new failed");

        let press = |key: u32| {
            update_key(state, key, KEY_DOWN);
        };
        let release = |key: u32| {
            update_key(state, key, KEY_UP);
        };
        let lock_on = || mod_active(state, lock.as_ptr(), STATE_MODS_EFFECTIVE) == 1;

        press(KEYCODE_CAPS);
        let sym = get_sym(state, KEYCODE_CAPS);
        release(KEYCODE_CAPS);
        let caps_locks = lock_on();

        press(KEYCODE_LFSH);
        press(KEYCODE_CAPS);
        release(KEYCODE_CAPS);
        release(KEYCODE_LFSH);
        let shift_caps_locks = lock_on();
        let shift_caps_sym = get_sym(state, KEYCODE_CAPS);
        state_unref(state);

        ensure!(
            sym == KEYSYM_CAPS_LOCK,
            "Caps Lock sends keysym {sym:#x}, expected Caps_Lock"
        );
        ensure!(!caps_locks, "Caps Lock still turns on the Lock modifier");
        ensure!(
            !shift_caps_locks,
            "Shift+Caps Lock still turns on the Lock modifier"
        );
        ensure!(
            shift_caps_sym == KEYSYM_CAPS_LOCK,
            "Caps Lock sends keysym {shift_caps_sym:#x} after Shift, expected Caps_Lock"
        );
    }
    Ok(())
}
