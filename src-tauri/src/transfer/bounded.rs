//! Listes d'un fichier importé lues sans dépasser une borne (TAY-48) : la
//! lecture s'arrête au premier élément de trop, avant que la liste ne prenne
//! la place que tout le fichier lui donnerait.

use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, Deserialize, Deserializer, SeqAccess, Visitor};

/// Début du message d'une liste trop longue, pour le reconnaître.
pub const TOO_MANY: &str = "liste trop longue";

/// Message d'une erreur de lecture, sans la position que `serde_json` ajoute.
pub fn message(error: &serde_json::Error) -> String {
    let text = error.to_string();
    text.split(" at line ")
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Liste lue tant que `allow` accepte un élément de plus ; `limit` sert au message.
pub fn seq_with<'de, D, T>(
    deserializer: D,
    limit: usize,
    allow: impl FnMut() -> bool,
) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    deserializer.deserialize_seq(Bounded {
        limit,
        allow,
        items: PhantomData,
    })
}

/// Liste de `MAX` éléments au plus, pour `#[serde(deserialize_with)]`.
pub fn vec<'de, D, T, const MAX: usize>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let mut count = 0;
    seq_with(deserializer, MAX, move || {
        count += 1;
        count <= MAX
    })
}

struct Bounded<T, F> {
    limit: usize,
    allow: F,
    items: PhantomData<T>,
}

impl<'de, T: Deserialize<'de>, F: FnMut() -> bool> Visitor<'de> for Bounded<T, F> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("une liste")
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<Vec<T>, A::Error> {
        // Pas de `size_hint` : la place grandit avec ce qui est vraiment lu.
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            if !(self.allow)() {
                return Err(de::Error::custom(format!(
                    "{TOO_MANY} ({} éléments au plus)",
                    self.limit
                )));
            }
            items.push(item);
        }
        Ok(items)
    }
}
