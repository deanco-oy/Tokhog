//! What the hog can wear. Each trophy unlocks one thing.

/// Where a thing goes. The hog wears one hat, one thing on its face and one on its
/// body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Hat,
    Face,
    /// Behind all of the hog.
    Behind,
    /// On the belly, under the chin.
    Chin,
    /// Round the belly, before everything else.
    Round,
}

impl Place {
    /// Whether the hog can not wear both at once.
    fn meets(self, other: Self) -> bool {
        let on_body = |p| matches!(p, Self::Behind | Self::Chin | Self::Round);
        self == other || on_body(self) && on_body(other)
    }
}

pub struct Thing {
    /// Its name in the settings file.
    pub key: &'static str,
    pub name: &'static str,
    /// The key of the trophy that unlocks it.
    pub trophy: &'static str,
    pub place: Place,
    /// Its large picture.
    pub picture: &'static [u8],
}

macro_rules! things {
    ($(($key:literal, $name:literal, $trophy:literal, $place:ident),)*) => {
        /// In the order of `icons/outfit.png`, made by `icons/living.py`.
        pub const THINGS: &[Thing] = &[$(Thing {
            key: $key,
            name: $name,
            trophy: $trophy,
            place: Place::$place,
            picture: include_bytes!(concat!("../icons/outfit/", $key, ".png")),
        },)*];
    };
}
things![
    // Only for the party after a reset.
    ("party", "Party hat", "", Hat),
    ("cap", "Cap", "million", Hat),
    ("top-hat", "Top hat", "billion", Hat),
    ("space", "Space helmet", "hundred-billion", Hat),
    ("chef", "Chef's hat", "big-lunch", Hat),
    ("nightcap", "Nightcap", "night-owl", Hat),
    ("headphones", "Headphones", "round-the-clock", Hat),
    ("headband", "Headband", "on-a-roll", Hat),
    ("flowers", "Flower crown", "touch-grass", Hat),
    ("crown", "Crown", "cache-king", Hat),
    ("straw", "Straw hat", "whole-farm", Hat),
    ("sunglasses", "Sunglasses", "early-bird", Face),
    ("monocle", "Monocle", "penny-saver", Face),
    ("cape", "Cape", "unstoppable", Behind),
    ("scarf", "Scarf", "full-pen", Chin),
    ("bow-tie", "Bow tie", "taster", Chin),
    ("swim-ring", "Swim ring", "weekend-warrior", Round),
];
pub const PARTY_HAT: usize = 0;

/// What is worn, as places in `THINGS`.
pub type Worn = Vec<usize>;

/// Skips keys that this version does not know.
pub fn worn(keys: &[String]) -> Worn {
    let find = |key: &String| THINGS.iter().position(|t| t.key == key);
    keys.iter().filter_map(find).collect()
}

/// Takes `key` off, or puts it on in place of what is there.
pub fn toggle(keys: &mut Vec<String>, key: &str) {
    if keys.iter().any(|k| k == key) {
        return keys.retain(|k| k != key);
    }
    let place = |key: &str| THINGS.iter().find(|t| t.key == key).map(|t| t.place);
    let Some(new) = place(key) else { return };
    keys.retain(|k| place(k).is_some_and(|old| !old.meets(new)));
    keys.push(key.to_owned());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_trophy_unlocks_one_thing() {
        for trophy in crate::trophies::all(&tokhog_core::Story::default()) {
            let things = THINGS.iter().filter(|t| t.trophy == trophy.key);
            assert_eq!(things.count(), 1, "{}", trophy.key);
        }
        assert_eq!(THINGS.len(), 17);
    }

    #[test]
    fn one_hat_at_a_time() {
        let mut keys = vec![];
        for key in ["cap", "monocle", "scarf", "crown", "cape"] {
            toggle(&mut keys, key);
        }
        assert_eq!(keys, ["monocle", "crown", "cape"]);
        toggle(&mut keys, "crown");
        assert_eq!(keys, ["monocle", "cape"]);
        assert_eq!(worn(&["cape".into(), "from the future".into()]).len(), 1);
    }
}
