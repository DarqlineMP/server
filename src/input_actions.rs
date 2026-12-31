//! Keys of the input actions: their Lua names and which ones a server may give out; the key codes the wire accepts
//! live in the protocol. Layers and authority: docs/adr/0037-key-binding-layers.md; wire: docs/protocol/ui.md
//! §ActionDeclare.

use crate::protocol::{
    ACTION_DESCRIPTION_LEN, ACTION_NAME_LEN, KEY_BACKSPACE, KEY_CAPSLOCK, KEY_DOWN, KEY_ENTER, KEY_F1, KEY_F2, KEY_F5,
    KEY_F7, KEY_F8, KEY_F11, KEY_F12, KEY_LEFT, KEY_LEFT_ALT, KEY_LEFT_CTRL, KEY_LEFT_SHIFT, KEY_MOUSE_LEFT,
    KEY_MOUSE_MIDDLE, KEY_MOUSE_RIGHT, KEY_SPACE, KEY_TAB, MOD_ALT, MOD_CTRL, MOD_SHIFT, NAMED_KEYS, PLATFORM_ACTIONS,
    key_is_bindable, mods_fit_key,
};

/// An action of the platform layer: the client owns it, the server moves its default key or turns it off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformAction {
    Engine = 0,
    Lights = 1,
    Passenger = 2,
    ShowHud = 3,
    PlayerList = 4,
    RadarZoomOut = 5,
}

impl PlatformAction {
    const ALL: [Self; PLATFORM_ACTIONS] = [
        Self::Engine,
        Self::Lights,
        Self::Passenger,
        Self::ShowHud,
        Self::PlayerList,
        Self::RadarZoomOut,
    ];

    /// An action by its Lua name.
    pub(crate) fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "engine" => Self::Engine,
            "lights" => Self::Lights,
            "passenger" => Self::Passenger,
            "show_hud" => Self::ShowHud,
            "player_list" => Self::PlayerList,
            "radar_zoom_out" => Self::RadarZoomOut,
            _ => return None,
        })
    }

    /// The action whose stock key `chord` is; a chord with modifiers is nobody's.
    pub(crate) fn with_stock_key(chord: Chord) -> Option<Self> {
        if chord.mods != 0 {
            return None;
        }
        Self::ALL.into_iter().find(|action| action.stock_key() == chord.key)
    }

    pub(crate) fn stock_key(self) -> u8 {
        DEFAULT_PLATFORM_KEYS[self as usize]
    }
}

pub(crate) const DEFAULT_PLATFORM_KEYS: [u8; PLATFORM_ACTIONS] = [b'K', b'L', b'G', KEY_LEFT_ALT, KEY_TAB, b'Z'];

/// Actions a server may declare at once: the list has to fit a screen, and a newcomer gets one reliable event for each.
pub(crate) const MAX_INPUT_ACTIONS: usize = 64;

/// A key and the modifiers held for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Chord {
    pub key: u8,
    pub mods: u8,
}

impl Chord {
    pub const fn plain(key: u8) -> Self {
        Self { key, mods: 0 }
    }
}

/// A chord by its Lua name: a key's name after any of `Ctrl+`, `Shift+`, `Alt+`.
pub(crate) fn chord_by_name(name: &str) -> Option<Chord> {
    let mut rest = name;
    let mut mods = 0;
    loop {
        let (prefix, bit) = if rest.starts_with("Ctrl+") {
            ("Ctrl+", MOD_CTRL)
        } else if rest.starts_with("Shift+") {
            ("Shift+", MOD_SHIFT)
        } else if rest.starts_with("Alt+") {
            ("Alt+", MOD_ALT)
        } else {
            break;
        };
        if mods & bit != 0 {
            return None;
        }
        mods |= bit;
        rest = &rest[prefix.len()..];
    }
    let key = key_by_name(rest)?;
    mods_fit_key(key, mods).then_some(Chord { key, mods })
}

/// A key by its Lua name: `"A"`..`"Z"`, `"0"`..`"9"`, `"F1"`..`"F12"` or one of the named keys and mouse buttons.
pub(crate) fn key_by_name(name: &str) -> Option<u8> {
    if let [c] = name.as_bytes()
        && (c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return Some(*c);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok())
        && (1..=12).contains(&n)
    {
        return Some(KEY_F1 + n - 1);
    }
    NAMED_KEYS.iter().find(|(n, _)| *n == name).map(|&(_, k)| k)
}

// The default keys of the core layer (open chat, the editor's key guide and its Studio, diagnostics, hide
// the interface, screenshot, back in a menu, accept an offer, voice chat, voice into a channel, next voice channel) and
// the keys taken outside the bindings
// (F11 switches the window, F12 is the Steam overlay's screenshot): the server cannot take them. The other keys of the
// core layer are game keys.
fn is_core_key(key: u8) -> bool {
    matches!(
        key,
        b'T' | b'Y'
            | b'B'
            | b'O'
            | KEY_CAPSLOCK
            | KEY_F1
            | KEY_F2
            | KEY_F5
            | KEY_F7
            | KEY_F8
            | KEY_F11
            | KEY_F12
            | KEY_BACKSPACE
    )
}

// The default keys of the game's own controls on a QWERTY layout, the mouse buttons it fires, aims and looks back with
// among them. A player's rebinding of them is the client's to see.
fn is_game_key(key: u8) -> bool {
    matches!(
        key,
        b'Q' | b'W'
            | b'E'
            | b'R'
            | b'A'
            | b'S'
            | b'D'
            | b'F'
            | b'G'
            | b'H'
            | b'Z'
            | b'X'
            | b'C'
            | b'V'
            | b'N'
            | b'M'
            | b'1'
            | b'2'
            | b'3'
            | KEY_ENTER
            | KEY_SPACE
            | KEY_LEFT_SHIFT
            | KEY_LEFT_CTRL
            | KEY_LEFT_ALT
            | KEY_MOUSE_LEFT
            | KEY_MOUSE_RIGHT
            | KEY_MOUSE_MIDDLE
    ) || (KEY_LEFT..=KEY_DOWN).contains(&key)
}

/// Whether any server action may have `key` as its default. A stock platform key is not among these: only a script
/// action may take it, and only while its platform action is moved or off.
pub(crate) fn key_is_free_for_server(key: u8) -> bool {
    key_is_bindable(key) && !is_core_key(key) && !is_game_key(key) && !DEFAULT_PLATFORM_KEYS.contains(&key)
}

/// An action name is its identity in a player's saved keys: short, plain, lower-case.
pub(crate) fn name_is_valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= ACTION_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// A description fits its field (bytes) and shows on one line.
pub(crate) fn description_is_valid(description: &str) -> bool {
    description.len() <= ACTION_DESCRIPTION_LEN && !description.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_resolve_to_bindable_codes() {
        assert_eq!(key_by_name("U"), Some(b'U'));
        assert_eq!(key_by_name("7"), Some(b'7'));
        assert_eq!(key_by_name("F5"), Some(0x74));
        assert_eq!(key_by_name("RightAlt"), Some(0xA5));
        assert_eq!(key_by_name("Numpad7"), Some(0x67));
        assert_eq!(key_by_name("NumpadDivide"), Some(0x6F));
        assert_eq!(key_by_name("Semicolon"), Some(0xBA));
        assert_eq!(key_by_name("Backquote"), Some(0xC0));
        assert_eq!(key_by_name("MouseX2"), Some(0x06));
        assert_eq!(
            chord_by_name("Ctrl+MouseX1"),
            Some(Chord {
                key: 0x05,
                mods: MOD_CTRL
            })
        );
        assert_eq!(chord_by_name("Z"), Some(Chord { key: b'Z', mods: 0 }));
        assert_eq!(
            chord_by_name("Ctrl+Z"),
            Some(Chord {
                key: b'Z',
                mods: MOD_CTRL
            })
        );
        assert_eq!(
            chord_by_name("Shift+Ctrl+F5"),
            Some(Chord {
                key: 0x74,
                mods: MOD_CTRL | MOD_SHIFT
            })
        );
        assert!(mods_fit_key(0, 0));
        assert!(!mods_fit_key(0, MOD_CTRL), "modifiers with no key");
        assert!(!mods_fit_key(0xA2, MOD_ALT), "modifiers with a modifier");
        assert!(!mods_fit_key(b'Z', 8), "an unknown modifier");
        for bad in ["Ctrl+", "Ctrl+Ctrl+Z", "Ctrl+LeftAlt", "ctrl+Z", "Win+Z"] {
            assert_eq!(chord_by_name(bad), None, "{bad}");
        }
        for bad in [
            "",
            "u",
            "F0",
            "F13",
            "Esc",
            "UU",
            "Numpad10",
            "NumpadSeparator",
            "MouseWheelUp",
        ] {
            assert_eq!(key_by_name(bad), None, "{bad}");
        }
        assert!(!key_is_bindable(0x1B), "Esc");
        assert!(!key_is_bindable(0));
        assert!(!key_is_bindable(0x03), "VK_CANCEL is no mouse button");
        assert!(!key_is_bindable(0x6C), "VK_SEPARATOR");
        assert!(!key_is_bindable(0xDF), "VK_OEM_8");
    }

    #[test]
    fn a_stock_key_names_its_platform_action() {
        for (slot, action) in PlatformAction::ALL.into_iter().enumerate() {
            assert_eq!(action as usize, slot, "the wire order");
            assert_eq!(
                PlatformAction::with_stock_key(Chord::plain(action.stock_key())),
                Some(action)
            );
            assert!(key_is_bindable(action.stock_key()));
        }
        assert_eq!(PlatformAction::with_stock_key(Chord::plain(b'U')), None);
        assert_eq!(
            PlatformAction::with_stock_key(Chord {
                key: b'Z',
                mods: MOD_CTRL
            }),
            None
        );
        assert_eq!(
            PlatformAction::by_name("chat"),
            None,
            "a core action is not the server's"
        );
    }

    #[test]
    fn a_server_cannot_offer_core_or_game_keys() {
        for key in [
            b'T',
            b'Y',
            b'B',
            b'O',
            KEY_CAPSLOCK,
            KEY_TAB,
            KEY_F1,
            KEY_F2,
            KEY_F5,
            KEY_F7,
            KEY_F8,
            KEY_F11,
            KEY_F12,
            KEY_BACKSPACE,
            b'F',
            b'W',
            KEY_SPACE,
            KEY_LEFT_SHIFT,
            0x26,
            b'K',
            b'L',
            b'G',
            KEY_MOUSE_LEFT,
            KEY_MOUSE_RIGHT,
            KEY_MOUSE_MIDDLE,
        ] {
            assert!(!key_is_free_for_server(key), "{key:#x}");
        }
        for key in [b'U', b'J', b'9', 0x75, 0x67, 0xBA, 0x05, 0x06] {
            assert!(key_is_free_for_server(key), "{key:#x}");
        }
        assert!(!key_is_free_for_server(0x1B));
    }

    #[test]
    fn action_names_and_descriptions_are_limited() {
        assert!(name_is_valid("buy_menu2"));
        for bad in ["", "Buy", "buy menu", "buy-menu", &"a".repeat(33)] {
            assert!(!name_is_valid(bad), "{bad}");
        }
        assert!(description_is_valid("Open the buy menu"));
        assert!(!description_is_valid("two\nlines"));
        assert!(!description_is_valid(&"d".repeat(65)));
    }
}
