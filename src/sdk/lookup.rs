//! The vehicle model or weapon a command argument names, by number or by name.

use std::fmt;

/// The most matches a `FindError::Ambiguous` message names; the rest it counts.
const FIND_CANDIDATES: usize = 5;

/// What `find_vehicle_model` or `find_weapon` looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindTarget {
    VehicleModel,
    Weapon,
}

impl FindTarget {
    fn noun(self, many: bool) -> &'static str {
        match (self, many) {
            (Self::VehicleModel, false) => "vehicle model",
            (Self::VehicleModel, true) => "vehicle models",
            (Self::Weapon, false) => "weapon",
            (Self::Weapon, true) => "weapons",
        }
    }
}

/// Why `find_vehicle_model` or `find_weapon` names nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindError {
    /// The text is empty or only spaces.
    Empty(FindTarget),
    /// The text is a number that names nothing the lookup accepts.
    NoSuchNumber(FindTarget, String),
    /// No name is the text, and no name contains it or it has no letter.
    NoMatch(FindTarget, String),
    /// The text is the whole of several names, or part of several names and the whole of none; their numbers and names.
    Ambiguous {
        target: FindTarget,
        text: String,
        matches: Vec<(u32, String)>,
    },
}

impl fmt::Display for FindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty(target) => write!(f, "no {} number or name given", target.noun(false)),
            Self::NoSuchNumber(target, text) => write!(f, "no such {} {text}", target.noun(false)),
            Self::NoMatch(target, text) => write!(f, "no {} name matches '{text}'", target.noun(false)),
            Self::Ambiguous { target, text, matches } => {
                write!(f, "'{text}' matches {} {}: ", matches.len(), target.noun(true))?;
                for (i, (number, name)) in matches.iter().take(FIND_CANDIDATES).enumerate() {
                    let sep = if i == 0 { "" } else { ", " };
                    write!(f, "{sep}{name} ({number})")?;
                }
                match matches.len().checked_sub(FIND_CANDIDATES) {
                    Some(more) if more > 0 => write!(f, " and {more} more"),
                    _ => Ok(()),
                }
            }
        }
    }
}

/// The key a name is compared by: its letters and digits without case, so `nrg500` and `fire_truck` match `NRG-500`
/// and `Fire Truck`.
fn name_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The entry `text` names. Text of digits alone is a number, which `known` must accept. Other text is a name compared
/// by `name_key`: the entry whose whole name it is, then, for text with a letter, the one entry whose name contains it.
/// A mistyped number such as `+500` or `4.` is thus not taken for part of `NRG-500` or `M4`, while a resource model
/// named `500_1` is still found by its whole name.
pub(super) fn find_named(
    target: FindTarget,
    text: &str,
    known: impl Fn(u32) -> bool,
    entries: impl IntoIterator<Item = (u32, String)>,
) -> Result<u32, FindError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(FindError::Empty(target));
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return text
            .parse()
            .ok()
            .filter(|&number| known(number))
            .ok_or_else(|| FindError::NoSuchNumber(target, text.to_string()));
    }
    let key = name_key(text);
    let no_match = || FindError::NoMatch(target, text.to_string());
    if key.is_empty() {
        return Err(no_match());
    }
    let keyed: Vec<(u32, String, String)> = entries
        .into_iter()
        .map(|(number, name)| (number, name_key(&name), name))
        .collect();
    let mut found: Vec<(u32, String)> = keyed
        .iter()
        .filter(|(_, held, _)| *held == key)
        .map(|(number, _, name)| (*number, name.clone()))
        .collect();
    if found.is_empty() && key.chars().any(char::is_alphabetic) {
        found = keyed
            .into_iter()
            .filter(|(_, held, _)| held.contains(&key))
            .map(|(number, _, name)| (number, name))
            .collect();
    }
    match found.as_slice() {
        [] => Err(no_match()),
        [(number, _)] => Ok(*number),
        _ => {
            found.sort_by_key(|&(number, _)| number);
            Err(FindError::Ambiguous {
                target,
                text: text.to_string(),
                matches: found,
            })
        }
    }
}
