//! Which shortcuts may be set: none that takes an ordinary key away from every other
//! app, and none that another action already has.

use std::collections::BTreeMap;

use crate::settings::ShortcutBinding;

/// What the window gets instead of a shortcut. It has the texts for them.
const NEEDS_MODIFIER: &str = "needs-modifier";
const TAKEN: &str = "taken:";

/// A shortcut as both implementations read it: the modifiers, each with the side it
/// must be on if it says one, and the key if there is one.
#[derive(Debug, PartialEq)]
struct Keys {
    modifiers: BTreeMap<&'static str, Option<&'static str>>,
    key: Option<String>,
}

fn read(shortcut: &str) -> Keys {
    let mut keys = Keys {
        modifiers: BTreeMap::new(),
        key: None,
    };
    for part in shortcut.split('+') {
        let part = part.trim().to_lowercase();
        let (name, side) = match (part.strip_suffix("_left"), part.strip_suffix("_right")) {
            (Some(name), _) => (name, Some("left")),
            (_, Some(name)) => (name, Some("right")),
            _ => (part.as_str(), None),
        };
        let modifier = match name {
            "cmd" | "command" | "meta" | "super" | "win" | "windows" => "command",
            "opt" | "option" | "alt" => "option",
            "ctrl" | "control" => "control",
            "shift" => "shift",
            "fn" | "function" => "fn",
            "" => continue,
            _ => {
                keys.key = Some(part);
                continue;
            }
        };
        keys.modifiers.insert(modifier, side);
    }
    keys
}

impl Keys {
    /// A letter, a space or Delete alone would be gone from every other app.
    fn is_free_to_take(&self) -> bool {
        let Some(key) = &self.key else {
            return true;
        };
        let is_function_key = key
            .strip_prefix('f')
            .and_then(|number| number.parse().ok())
            .is_some_and(|number: u8| (1..=20).contains(&number));
        is_function_key
            || ["command", "option", "control"]
                .iter()
                .any(|modifier| self.modifiers.contains_key(modifier))
    }

    /// Whether one press could mean both: a modifier without a side is either of them.
    fn meets(&self, other: &Self) -> bool {
        self.key == other.key
            && self.modifiers.keys().eq(other.modifiers.keys())
            && self
                .modifiers
                .values()
                .zip(other.modifiers.values())
                .all(|(one, two)| one.is_none() || two.is_none() || one == two)
    }
}

/// Whether the action `id` may have this shortcut, next to the others.
pub fn check<'a>(
    id: &str,
    shortcut: &str,
    all: impl IntoIterator<Item = &'a ShortcutBinding>,
) -> Result<(), String> {
    let keys = read(shortcut);
    if !keys.is_free_to_take() {
        return Err(NEEDS_MODIFIER.to_string());
    }
    let taken = all.into_iter().find(|other| {
        other.id != id
            && !other.current_binding.trim().is_empty()
            && read(&other.current_binding).meets(&keys)
    });
    match taken {
        Some(other) => Err(format!("{TAKEN}{}", other.id)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::get_default_settings;

    #[test]
    fn takes_no_ordinary_key_from_other_apps() {
        for shortcut in ["a", "space", "delete", "escape", "shift+a", "fn+1", "f21"] {
            let refused = check("transcribe", shortcut, []);
            assert_eq!(refused, Err("needs-modifier".into()), "{shortcut}");
        }
        for shortcut in [
            "f1",
            "F13",
            "f20",
            "shift+f5",
            "option+a",
            "command_right+space",
            "ctrl+shift+1",
            "fn",
            "option_right",
            "shift+command",
        ] {
            assert_eq!(check("transcribe", shortcut, []), Ok(()), "{shortcut}");
        }
    }

    #[test]
    fn says_which_action_has_the_shortcut() {
        let mut bindings = get_default_settings().bindings;
        bindings.get_mut("transcribe").unwrap().current_binding = "option+space".into();
        bindings.get_mut("cancel").unwrap().current_binding = "command+f5".into();
        let set = |id, shortcut| check(id, shortcut, bindings.values());

        let taken = Err("taken:transcribe".to_string());
        assert_eq!(set(crate::rewrite::CLEAN_BINDING, "option+space"), taken);
        assert_eq!(set("cancel", "Space+alt_left"), taken);
        assert_eq!(set("transcribe", "cmd+f5"), Err("taken:cancel".into()));
        // Its own, or one that differs.
        assert_eq!(set("transcribe", "option+space"), Ok(()));
        assert_eq!(set("cancel", "option+command+space"), Ok(()));
        assert_eq!(set("cancel", "option+b"), Ok(()));
    }

    #[test]
    fn the_two_sides_of_the_keyboard_are_two_shortcuts() {
        let meet = |one, two| read(one).meets(&read(two));
        assert!(!meet("option_left", "option_right"));
        assert!(meet("option_left", "option"));
        assert!(!meet("option_left+space", "option_right+space"));
        assert!(meet("option+space", "option_right+space"));
    }

    #[test]
    fn the_shortcuts_parrot_comes_with_are_allowed() {
        let bindings = get_default_settings().bindings;
        for (id, binding) in &bindings {
            if !binding.default_binding.is_empty() {
                let allowed = check(id, &binding.default_binding, bindings.values());
                assert_eq!(allowed, Ok(()), "{id}");
            }
        }
    }
}
