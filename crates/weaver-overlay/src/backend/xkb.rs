//! Key events to [`Key`]s through libxkbcommon, for both backends: real
//! layouts (us,ara…), Shift, AltGr, Caps and NumLock, and the numpad.
//! [`translate`] is the pure part; [`Xkb`] owns the keymap and state.

// The other module that may: it calls libxkbcommon through its C API.
#![allow(unsafe_code)]

use std::ffi::{c_char, CString};
use std::ptr::null_mut;

use xkbcommon_dl::{
    xkb_context, xkb_context_flags, xkb_keymap, xkb_keymap_compile_flags, xkb_keymap_format, xkb_rule_names,
    xkb_state, xkb_state_component, xkbcommon_option, XkbCommon,
};

use crate::edit::{Edit, Motion};
use crate::machine::Key;

/// Keysyms the prompt reacts to (from xkbcommon-keysyms.h).
mod sym {
    pub const BACKSPACE: u32 = 0xff08;
    pub const TAB: u32 = 0xff09;
    pub const RETURN: u32 = 0xff0d;
    pub const ESCAPE: u32 = 0xff1b;
    pub const HOME: u32 = 0xff50;
    pub const LEFT: u32 = 0xff51;
    pub const RIGHT: u32 = 0xff53;
    pub const END: u32 = 0xff57;
    pub const INSERT: u32 = 0xff63;
    pub const KP_ENTER: u32 = 0xff8d;
    pub const KP_HOME: u32 = 0xff95;
    pub const KP_LEFT: u32 = 0xff96;
    pub const KP_RIGHT: u32 = 0xff98;
    pub const KP_END: u32 = 0xff9c;
    pub const KP_INSERT: u32 = 0xff9e;
    pub const KP_DELETE: u32 = 0xff9f;
    pub const DELETE: u32 = 0xffff;
}

/// The modifiers that change what a key means to the prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// One key press, as xkb resolved it: `sym` and `text` in the active layout
/// and level, `latin` the key's keysym in the first layout (so Ctrl+C works
/// with the Arabic layout active, as in other apps).
pub fn translate(sym: u32, latin: u32, text: Option<char>, mods: Mods) -> Option<Key> {
    let Mods { ctrl, shift, alt } = mods;
    let word = ctrl;
    let mv = |to| Some(Key::Edit(Edit::Move { to, select: shift }));
    match sym {
        sym::ESCAPE => return Some(Key::Escape),
        sym::RETURN | sym::KP_ENTER => return Some(Key::Enter),
        sym::BACKSPACE => return Some(Key::Edit(Edit::Backspace { word })),
        sym::DELETE | sym::KP_DELETE if shift && !ctrl => return Some(Key::Cut),
        sym::DELETE | sym::KP_DELETE => return Some(Key::Edit(Edit::Delete { word })),
        sym::INSERT | sym::KP_INSERT if shift => return Some(Key::Paste),
        sym::INSERT | sym::KP_INSERT if ctrl => return Some(Key::Copy),
        sym::HOME | sym::KP_HOME => return mv(Motion::Home),
        sym::END | sym::KP_END => return mv(Motion::End),
        sym::LEFT | sym::KP_LEFT => return mv(if ctrl { Motion::WordLeft } else { Motion::Left }),
        sym::RIGHT | sym::KP_RIGHT => return mv(if ctrl { Motion::WordRight } else { Motion::Right }),
        sym::TAB => return None,
        _ => {}
    }
    if ctrl {
        // Shortcuts go by the key's Latin letter, whatever layout is active.
        return match char::from_u32(latin).map(|c| c.to_ascii_lowercase()) {
            Some('a') => Some(Key::Edit(Edit::SelectAll)),
            Some('c') => Some(Key::Copy),
            Some('x') => Some(Key::Cut),
            Some('v') => Some(Key::Paste),
            Some('z') => Some(Key::Edit(Edit::Undo)),
            Some('n') => Some(Key::NewChat),
            _ => None,
        };
    }
    if alt {
        // Alt+key is a shortcut for some other program, never text.
        return None;
    }
    text.filter(|c| !c.is_control()).map(Key::Char)
}

/// A libxkbcommon keymap plus its live modifier and layout state.
pub struct Xkb {
    lib: &'static XkbCommon,
    ctx: *mut xkb_context,
    keymap: *mut xkb_keymap,
    state: *mut xkb_state,
}

impl Xkb {
    pub fn new(backend: &str) -> Result<Xkb, String> {
        let lib = xkbcommon_option().ok_or_else(|| {
            format!("{backend}: libxkbcommon.so.0 is not installed, so the prompt can't read the keyboard")
        })?;
        // SAFETY: plain constructor; checked for null.
        let ctx = unsafe { (lib.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS) };
        if ctx.is_null() {
            return Err(format!("{backend}: xkb_context_new failed"));
        }
        Ok(Xkb { lib, ctx, keymap: null_mut(), state: null_mut() })
    }

    /// A keymap in the text format (Wayland's `wl_keyboard.keymap`).
    pub fn set_keymap_text(&mut self, text: &[u8]) -> Result<(), String> {
        let len = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        // SAFETY: `len` readable bytes at `text`; xkb copies what it needs.
        let keymap = unsafe {
            (self.lib.xkb_keymap_new_from_buffer)(
                self.ctx,
                text.as_ptr() as *const c_char,
                len,
                xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
                xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
            )
        };
        self.install(keymap, "the compositor sent a keymap xkbcommon can't compile")
    }

    /// A keymap from RMLVO names (X11's `_XKB_RULES_NAMES`, what setxkbmap
    /// sets): `[rules, model, layout, variant, options]`.
    pub fn set_keymap_names(&mut self, names: &[String; 5]) -> Result<(), String> {
        let c: Vec<CString> = names
            .iter()
            .map(|s| CString::new(s.as_str()).map_err(|e| format!("xkb rule names: {e}")))
            .collect::<Result<_, _>>()?;
        let ptr = |s: &CString| if s.as_bytes().is_empty() { std::ptr::null() } else { s.as_ptr() };
        let rmlvo = xkb_rule_names {
            rules: ptr(&c[0]),
            model: ptr(&c[1]),
            layout: ptr(&c[2]),
            variant: ptr(&c[3]),
            options: ptr(&c[4]),
        };
        // SAFETY: the strings outlive the call; xkb copies them.
        let keymap = unsafe {
            (self.lib.xkb_keymap_new_from_names)(self.ctx, &rmlvo, xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS)
        };
        self.install(keymap, &format!("xkbcommon can't compile the keymap {names:?}"))
    }

    fn install(&mut self, keymap: *mut xkb_keymap, failed: &str) -> Result<(), String> {
        if keymap.is_null() {
            return Err(failed.to_owned());
        }
        // SAFETY: keymap is valid; we hold one reference to it and the state its own.
        unsafe {
            self.release();
            self.keymap = keymap;
            self.state = (self.lib.xkb_state_new)(keymap);
        }
        if self.state.is_null() {
            return Err("xkb_state_new failed".into());
        }
        Ok(())
    }

    /// Drop the keymap and state, if any.
    unsafe fn release(&mut self) {
        if !self.state.is_null() {
            (self.lib.xkb_state_unref)(self.state);
            self.state = null_mut();
        }
        if !self.keymap.is_null() {
            (self.lib.xkb_keymap_unref)(self.keymap);
            self.keymap = null_mut();
        }
    }

    pub fn has_keymap(&self) -> bool {
        !self.state.is_null()
    }

    /// Modifier masks and layout (group) as the display server reports them.
    pub fn update(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if !self.state.is_null() {
            // SAFETY: state is valid while non-null.
            unsafe { (self.lib.xkb_state_update_mask)(self.state, depressed, latched, locked, 0, 0, group) };
        }
    }

    fn active(&self, name: &[u8]) -> bool {
        // SAFETY: state is valid (checked by the caller); `name` is NUL-terminated.
        unsafe {
            (self.lib.xkb_state_mod_name_is_active)(
                self.state,
                name.as_ptr() as *const c_char,
                xkb_state_component::XKB_STATE_MODS_EFFECTIVE,
            ) > 0
        }
    }

    /// The key with xkb keycode `code` (evdev + 8) was pressed.
    pub fn key(&self, code: u32) -> Option<Key> {
        if self.state.is_null() {
            return None;
        }
        // SAFETY: state and keymap are valid while non-null; xkb owns `syms`.
        let (sym, ch, latin) = unsafe {
            let mut syms: *const u32 = std::ptr::null();
            let n = (self.lib.xkb_keymap_key_get_syms_by_level)(self.keymap, code, 0, 0, &mut syms);
            let latin = if n > 0 { *syms } else { 0 };
            (
                (self.lib.xkb_state_key_get_one_sym)(self.state, code),
                (self.lib.xkb_state_key_get_utf32)(self.state, code),
                latin,
            )
        };
        let mods = Mods { ctrl: self.active(b"Control\0"), shift: self.active(b"Shift\0"), alt: self.active(b"Mod1\0") };
        translate(sym, latin, char::from_u32(ch).filter(|&c| c != '\0'), mods)
    }
}

impl Drop for Xkb {
    fn drop(&mut self) {
        // SAFETY: releasing references we own.
        unsafe {
            self.release();
            (self.lib.xkb_context_unref)(self.ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
    const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };
    const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false };

    #[test]
    fn editing_keys_translate() {
        assert_eq!(translate(sym::BACKSPACE, 0, None, CTRL), Some(Key::Edit(Edit::Backspace { word: true })));
        assert_eq!(translate(sym::DELETE, 0, None, CTRL), Some(Key::Edit(Edit::Delete { word: true })));
        assert_eq!(translate(sym::LEFT, 0, None, SHIFT), Some(Key::Edit(Edit::Move { to: Motion::Left, select: true })));
        assert_eq!(translate(sym::END, 0, None, NONE), Some(Key::Edit(Edit::Move { to: Motion::End, select: false })));
        assert_eq!(translate(sym::INSERT, 0, None, SHIFT), Some(Key::Paste));
        assert_eq!(translate(sym::TAB, 0, Some('\t'), NONE), None);
    }

    #[test]
    fn ctrl_shortcuts_follow_the_latin_layout() {
        // Ctrl+C on the Arabic layout: the active sym is ؤ, the Latin one c.
        assert_eq!(translate(0x05c4, 'c' as u32, Some('ؤ'), CTRL), Some(Key::Copy));
        assert_eq!(translate('v' as u32, 'v' as u32, Some('\u{16}'), CTRL), Some(Key::Paste));
        assert_eq!(translate('q' as u32, 'q' as u32, Some('\u{11}'), CTRL), None, "unknown Ctrl chords type nothing");
        assert_eq!(translate('f' as u32, 'f' as u32, Some('f'), Mods { alt: true, ..NONE }), None);
    }

    /// The tests below compile real keymaps; xkeyboard-config must be installed.
    fn keymap(layout: &str, options: &str) -> Xkb {
        let mut x = Xkb::new("test").expect("libxkbcommon");
        let names = ["evdev", "pc105", layout, "", options].map(str::to_owned);
        x.set_keymap_names(&names).expect("keymap compiles");
        x
    }

    // evdev keycodes + 8.
    const KEY_C: u32 = 46 + 8;
    const KEY_H: u32 = 35 + 8;
    const KEY_KP1: u32 = 79 + 8;
    const KEY_KPPLUS: u32 = 78 + 8;
    const KEY_KPENTER: u32 = 96 + 8;
    const KEY_E: u32 = 18 + 8;
    // Real modifier masks (Shift, Lock, Control, Mod1, Mod2 = NumLock, Mod5 = AltGr).
    const M_SHIFT: u32 = 1;
    const M_CTRL: u32 = 4;
    const M_NUMLOCK: u32 = 16;
    const M_ALTGR: u32 = 128;

    #[test]
    fn numpad_types_digits_with_numlock_and_moves_without() {
        let mut x = keymap("us", "");
        x.update(0, 0, M_NUMLOCK, 0);
        assert_eq!(x.key(KEY_KP1), Some(Key::Char('1')));
        assert_eq!(x.key(KEY_KPPLUS), Some(Key::Char('+')));
        assert_eq!(x.key(KEY_KPENTER), Some(Key::Enter));
        x.update(0, 0, 0, 0);
        assert_eq!(x.key(KEY_KP1), Some(Key::Edit(Edit::Move { to: Motion::End, select: false })));
        assert_eq!(x.key(KEY_KPPLUS), Some(Key::Char('+')), "operators type either way");
    }

    #[test]
    fn arabic_group_types_arabic_and_keeps_latin_shortcuts() {
        let mut x = keymap("us,ara", "");
        x.update(0, 0, 0, 1);
        assert_eq!(x.key(KEY_H), Some(Key::Char('ا')));
        x.update(M_CTRL, 0, 0, 1);
        assert_eq!(x.key(KEY_C), Some(Key::Copy));
        x.update(M_SHIFT, 0, 0, 0);
        assert_eq!(x.key(KEY_H), Some(Key::Char('H')));
    }

    #[test]
    fn altgr_reaches_the_third_level() {
        let mut x = keymap("us", "lv3:ralt_switch,eurosign:e");
        x.update(M_ALTGR, 0, 0, 0);
        assert_eq!(x.key(KEY_E), Some(Key::Char('€')));
    }
}
