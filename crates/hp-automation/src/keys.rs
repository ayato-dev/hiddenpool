//! The keys of a keyboard: what a page is told when a person presses one.

use hp_domain::page::Modifier;

/// One key and what it types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// `KeyboardEvent.key`.
    pub name: String,
    /// `KeyboardEvent.code`: where it lies.
    pub code: String,
    /// `KeyboardEvent.keyCode`, as Chromium counts.
    pub number: u16,
    pub location: u8,
    pub text: Option<char>,
    /// The character lies on the upper half of its key.
    pub needs_shift: bool,
}

/// The number of a key, where it lies, what it types and what it types with `Shift`.
const PRINTED: [(u16, &str, char, char); 22] = [
    (48, "Digit0", '0', ')'),
    (49, "Digit1", '1', '!'),
    (50, "Digit2", '2', '@'),
    (51, "Digit3", '3', '#'),
    (52, "Digit4", '4', '$'),
    (53, "Digit5", '5', '%'),
    (54, "Digit6", '6', '^'),
    (55, "Digit7", '7', '&'),
    (56, "Digit8", '8', '*'),
    (57, "Digit9", '9', '('),
    (32, "Space", ' ', ' '),
    (186, "Semicolon", ';', ':'),
    (187, "Equal", '=', '+'),
    (188, "Comma", ',', '<'),
    (189, "Minus", '-', '_'),
    (190, "Period", '.', '>'),
    (191, "Slash", '/', '?'),
    (192, "Backquote", '`', '~'),
    (219, "BracketLeft", '[', '{'),
    (220, "Backslash", '\\', '|'),
    (221, "BracketRight", ']', '}'),
    (222, "Quote", '\'', '"'),
];

const NAMED: [(u16, &str); 14] = [
    (8, "Backspace"),
    (9, "Tab"),
    (13, "Enter"),
    (27, "Escape"),
    (33, "PageUp"),
    (34, "PageDown"),
    (35, "End"),
    (36, "Home"),
    (37, "ArrowLeft"),
    (38, "ArrowUp"),
    (39, "ArrowRight"),
    (40, "ArrowDown"),
    (45, "Insert"),
    (46, "Delete"),
];

/// Letters of a Russian keyboard and the Latin ones on the same keys.
const RUSSIAN: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";
const SAME_KEYS: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";

impl Key {
    /// The key that types a character.
    pub fn of(character: char) -> Self {
        let typed = |code: String, number, needs_shift| Self {
            name: character.to_string(),
            code,
            number,
            location: 0,
            text: Some(character),
            needs_shift,
        };
        let named = match character {
            '\n' | '\r' => Self::named("Enter"),
            '\t' => Self::named("Tab"),
            '\u{8}' => Self::named("Backspace"),
            _ => None,
        };
        if let Some(key) = named {
            return key;
        }
        let lower = character.to_lowercase().next().unwrap_or(character);
        let is_upper = lower != character;
        if lower.is_ascii_lowercase() {
            let letter = lower.to_ascii_uppercase();
            return typed(format!("Key{letter}"), letter as u16, is_upper);
        }
        let printed = PRINTED
            .iter()
            .find(|key| key.2 == character || key.3 == character);
        if let Some((number, code, plain, _)) = printed {
            return typed((*code).to_owned(), *number, *plain != character);
        }
        let place = RUSSIAN.chars().position(|letter| letter == lower);
        match place.and_then(|place| SAME_KEYS.chars().nth(place)) {
            Some(same) => {
                let same = Self::of(same);
                typed(same.code, same.number, is_upper)
            }
            // Some other keyboard has it, or an input method.
            None => typed(String::new(), 0, false),
        }
    }

    /// `Enter`, `ArrowDown`, `F5`.
    fn named(name: &str) -> Option<Self> {
        let known = NAMED.iter().find(|key| key.1 == name).map(|key| key.0);
        let number = known.or_else(|| {
            let place: u16 = name.strip_prefix('F')?.parse().ok()?;
            (1..=12).contains(&place).then_some(111 + place)
        })?;
        Some(Self {
            name: name.to_owned(),
            code: name.to_owned(),
            number,
            location: 0,
            text: (name == "Enter").then_some('\r'),
            needs_shift: false,
        })
    }

    pub fn modifier(modifier: Modifier) -> Self {
        let (name, code, number) = match modifier {
            Modifier::Alt => ("Alt", "AltLeft", 18),
            Modifier::Control => ("Control", "ControlLeft", 17),
            Modifier::Meta => ("Meta", "MetaLeft", 91),
            Modifier::Shift => ("Shift", "ShiftLeft", 16),
        };
        Self {
            name: name.to_owned(),
            code: code.to_owned(),
            number,
            location: 1,
            text: None,
            needs_shift: false,
        }
    }

    /// `Control+Shift+a`: what to hold and what to press.
    pub fn chord(chord: &str) -> Option<(Vec<Modifier>, Self)> {
        let (held, last) = match chord.strip_suffix('+') {
            // The plus itself is the key.
            Some("") => ("", "+"),
            Some(held) => (held.strip_suffix('+')?, "+"),
            None => chord.rsplit_once('+').unwrap_or(("", chord)),
        };
        let held = held.split('+').filter(|name| !name.is_empty());
        let mut held: Vec<Modifier> = held.map(modifier).collect::<Option<_>>()?;
        if last == "Space" {
            return Some((held, Self::of(' ')));
        }
        let mut characters = last.chars();
        let mut key = match (characters.next(), characters.next()) {
            (Some(only), None) if held.contains(&Modifier::Shift) => Self::of(upper(only)),
            (Some(only), None) => Self::of(only),
            _ => Self::named(last)?,
        };
        if key.needs_shift && held.is_empty() {
            held.push(Modifier::Shift);
        }
        // A shortcut types nothing.
        if held.iter().any(|modifier| *modifier != Modifier::Shift) {
            key.text = None;
        }
        Some((held, key))
    }

    /// Whether a browser pastes when this one is pressed with those held.
    pub fn is_paste(&self, held: &[Modifier]) -> bool {
        let holds = |modifier| held.contains(&modifier);
        match self.code.as_str() {
            "KeyV" => holds(Modifier::Control) || holds(Modifier::Meta),
            "Insert" => holds(Modifier::Shift),
            _ => false,
        }
    }
}

/// What the key of a character types with `Shift`.
fn upper(character: char) -> char {
    if let Some(key) = PRINTED.iter().find(|key| key.2 == character) {
        return key.3;
    }
    let mut upper = character.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(only), None) => only,
        _ => character,
    }
}

fn modifier(name: &str) -> Option<Modifier> {
    Some(match name {
        "Alt" => Modifier::Alt,
        "Control" | "Ctrl" => Modifier::Control,
        "Meta" | "Command" => Modifier::Meta,
        "Shift" => Modifier::Shift,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(key: &Key) -> (&str, &str, u16, bool) {
        (&key.name, &key.code, key.number, key.needs_shift)
    }

    #[test]
    fn characters_lie_where_a_person_finds_them() {
        assert_eq!(told(&Key::of('a')), ("a", "KeyA", 65, false));
        assert_eq!(told(&Key::of('Z')), ("Z", "KeyZ", 90, true));
        assert_eq!(told(&Key::of('@')), ("@", "Digit2", 50, true));
        assert_eq!(told(&Key::of('.')), (".", "Period", 190, false));
        assert_eq!(told(&Key::of('ф')), ("ф", "KeyA", 65, false));
        assert_eq!(told(&Key::of('Ё')), ("Ё", "Backquote", 192, true));
        assert_eq!(told(&Key::of('ü')), ("ü", "", 0, false));
        assert_eq!(told(&Key::of('\n')), ("Enter", "Enter", 13, false));
        assert_eq!(RUSSIAN.chars().count(), SAME_KEYS.chars().count());
    }

    #[test]
    fn whatever_pastes_is_known() {
        let is_paste = |chord| {
            let (held, key) = Key::chord(chord).unwrap();
            key.is_paste(&held)
        };
        for chord in [
            "Control+v",
            "Ctrl+V",
            "Control+Shift+v",
            "Command+v",
            "Meta+Alt+Shift+V",
            "Control+м",
            "Shift+Insert",
        ] {
            assert!(is_paste(chord), "{chord}");
        }
        for chord in [
            "v",
            "Shift+v",
            "Alt+v",
            "Control+c",
            "Insert",
            "Control+Insert",
        ] {
            assert!(!is_paste(chord), "{chord}");
        }
    }

    #[test]
    fn chords_are_read_as_people_write_them() {
        let (held, key) = Key::chord("Control+a").unwrap();
        assert_eq!(
            (held.as_slice(), key.text),
            (&[Modifier::Control][..], None)
        );
        let (held, key) = Key::chord("Shift+Tab").unwrap();
        assert_eq!(
            (held.as_slice(), key.code.as_str()),
            (&[Modifier::Shift][..], "Tab")
        );
        for (chord, typed) in [("Shift+a", 'A'), ("Shift+A", 'A'), ("Shift+1", '!')] {
            let (held, key) = Key::chord(chord).unwrap();
            assert_eq!(held, [Modifier::Shift], "{chord}");
            assert_eq!((key.text, key.name), (Some(typed), typed.to_string()));
        }
        let (_, key) = Key::chord("Control+Shift+z").unwrap();
        assert_eq!((key.text, key.name.as_str()), (None, "Z"));
        assert_eq!(Key::chord("F12").unwrap().1.number, 123);
        assert_eq!(Key::chord("Control++").unwrap().1.code, "Equal");
        assert_eq!(Key::chord("+").unwrap().0, [Modifier::Shift]);
        assert_eq!(Key::chord("Space").unwrap().1.text, Some(' '));
        for nonsense in ["", "Hyper+a", "F13", "Control+", "Enterr"] {
            assert_eq!(
                Key::chord(nonsense).map(|(_, key)| key.name),
                None,
                "{nonsense}"
            );
        }
    }
}
