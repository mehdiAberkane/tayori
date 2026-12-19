//! Empreinte courte et stable d'une version à l'autre (FNV-1a sur 64 bits) :
//! sert à reconnaître une demande ou un contenu déjà vus, pas à se protéger
//! d'un contenu fabriqué exprès.

/// Empreinte de plusieurs parties, chacune suivie d'un octet nul pour que
/// `("ab", "c")` et `("a", "bc")` ne se confondent pas ; 16 caractères hexadécimaux.
pub fn fnv1a<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &byte in part.iter().chain(&[0]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::fnv1a;

    #[test]
    fn les_parties_sont_separees() {
        assert_ne!(fnv1a([&b"ab"[..], b"c"]), fnv1a([&b"a"[..], b"bc"]));
        assert_eq!(fnv1a([&b"ab"[..], b"c"]), fnv1a([&b"ab"[..], b"c"]));
        // Valeur figée : une empreinte gardée en base doit rester valable.
        assert_eq!(fnv1a([&b""[..]]), "af63bd4c8601b7df");
    }
}
