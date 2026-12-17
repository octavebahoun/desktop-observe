use std::collections::HashMap;
use std::thread::sleep;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

// Unicode typing over XTEST, native. Characters present in the
// keyboard map are typed with their keycode (+Shift for level 2).
// The others (accents missing from the layout, emoji, ×, œ...) get a
// spare keycode remapped to their keysym on BOTH levels, so the
// toolkit cannot case-fold them (the xdotool bug that turns "É" into
// "é"), typed, and the spare keycodes are restored afterwards.

const SHIFT_L: u32 = 0xffe1;

pub(crate) fn keysym_for(c: char) -> u32 {
    match c {
        '\n' => 0xff0d,
        '\t' => 0xff09,
        '\u{8}' => 0xff08,
        c if (c as u32) >= 0x20 && (c as u32) <= 0x7e => c as u32,
        c if (c as u32) >= 0xa0 && (c as u32) <= 0xff => c as u32,
        c => 0x0100_0000 | c as u32,
    }
}

struct Map {
    min: u8,
    per: usize,
    syms: Vec<u32>,
}

impl Map {
    fn load(conn: &RustConnection) -> Option<Map> {
        let setup = conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let r = conn
            .get_keyboard_mapping(min, max - min + 1)
            .ok()?
            .reply()
            .ok()?;
        Some(Map { min, per: r.keysyms_per_keycode as usize, syms: r.keysyms })
    }
    fn count(&self) -> usize {
        if self.per == 0 { 0 } else { self.syms.len() / self.per }
    }
    fn level(&self, i: usize, l: usize) -> u32 {
        if l < self.per { self.syms[i * self.per + l] } else { 0 }
    }
    // keysym -> (keycode, needs shift), levels 1 and 2 only.
    fn index(&self) -> HashMap<u32, (u8, bool)> {
        let mut m = HashMap::new();
        for i in 0..self.count() {
            let kc = self.min as usize + i;
            if kc > 255 {
                break;
            }
            let (l0, l1) = (self.level(i, 0), self.level(i, 1));
            if l0 != 0 {
                m.entry(l0).or_insert((kc as u8, false));
            }
            if l1 != 0 && l1 != l0 {
                m.entry(l1).or_insert((kc as u8, true));
            }
            // Single-level letters: lower on level 1, upper via Shift.
            if l1 == 0 && (0x61..=0x7a).contains(&l0) {
                m.entry(l0 - 0x20).or_insert((kc as u8, true));
            }
        }
        m
    }
    fn spare(&self) -> Vec<u8> {
        let mut v = Vec::new();
        for i in (0..self.count()).rev() {
            let kc = self.min as usize + i;
            if kc > 255 || kc < 8 {
                continue;
            }
            if (0..self.per).all(|l| self.level(i, l) == 0) {
                v.push(kc as u8);
            }
        }
        v
    }
}

fn fake_key(conn: &RustConnection, root: u32, kc: u8, press: bool) {
    let ty = if press { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT };
    let _ = conn.xtest_fake_input(ty, kc, x11rb::CURRENT_TIME, root, 0, 0, 0);
}

fn tap(conn: &RustConnection, root: u32, kc: u8, shift: Option<u8>, delay: Duration) {
    if let Some(s) = shift {
        fake_key(conn, root, s, true);
    }
    fake_key(conn, root, kc, true);
    fake_key(conn, root, kc, false);
    if let Some(s) = shift {
        fake_key(conn, root, s, false);
    }
    let _ = conn.flush();
    let _ = conn.sync();
    sleep(delay);
}

fn set_syms(conn: &RustConnection, kc: u8, per: usize, sym: u32) {
    let mut v = vec![0u32; per.max(2)];
    v[0] = sym;
    v[1] = sym;
    let _ = conn.change_keyboard_mapping(1, kc, per.max(2) as u8, &v);
}

pub fn type_text(text: &str, delay_ms: u64) -> bool {
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return false;
    };
    let root = conn.setup().roots[screen].root;
    let Some(map) = Map::load(&conn) else {
        return false;
    };
    if map.per < 2 {
        return false;
    }
    let idx = map.index();
    let Some(&(shift_kc, _)) = idx.get(&SHIFT_L) else {
        return false;
    };
    let spare = map.spare();
    let delay = Duration::from_millis(delay_ms.max(2));
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // Chunk: as many characters as fit in the spare keycodes.
        let mut remap: HashMap<u32, u8> = HashMap::new();
        let mut j = i;
        while j < chars.len() {
            let ks = keysym_for(chars[j]);
            if !idx.contains_key(&ks) && !remap.contains_key(&ks) {
                if remap.len() >= spare.len() {
                    break;
                }
                remap.insert(ks, spare[remap.len()]);
            }
            j += 1;
        }
        if j == i {
            // No spare keycode at all: cannot type this character.
            return false;
        }
        for (ks, kc) in &remap {
            set_syms(&conn, *kc, map.per, *ks);
        }
        if !remap.is_empty() {
            let _ = conn.flush();
            let _ = conn.sync();
            // Clients reload the map on MappingNotify.
            sleep(Duration::from_millis(60));
        }
        for c in &chars[i..j] {
            let ks = keysym_for(*c);
            if let Some(&(kc, sh)) = idx.get(&ks) {
                tap(&conn, root, kc, if sh { Some(shift_kc) } else { None }, delay);
            } else if let Some(&kc) = remap.get(&ks) {
                tap(&conn, root, kc, None, delay);
            }
        }
        if !remap.is_empty() {
            sleep(Duration::from_millis(60));
            for kc in remap.values() {
                set_syms(&conn, *kc, map.per, 0);
            }
            let _ = conn.flush();
            let _ = conn.sync();
        }
        i = j;
    }
    true
}
